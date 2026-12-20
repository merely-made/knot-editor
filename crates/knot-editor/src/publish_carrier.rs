use std::sync::OnceLock;

use insigne::delegation::path_covers;
use notochord::{
    AdmittedSecureSession, DenyReason, IoHandshakeError, LocalNetworkPolicy, NetworkId, ProfileRef,
    RevocationLedger, SecureIdentityPolicy, ServiceAccess, ServiceRule, TrustedRoot,
    admit_session_secure,
};
use personae::Ed25519Keypair;
use tokio::io::AsyncWriteExt;
use transport::security::{
    PreparedStream, ServiceSecurityPolicy, SetupError, SetupGate, SetupLimits,
};
use transport::{Alpn, Transport, TransportError};

use crate::{
    KNOT_PUBLISH_ALPN, KNOT_PUBLISH_DOMAIN, KNOT_PUBLISH_READ_ACTION, KNOT_PUBLISH_SERVICE,
};

pub fn publish_alpn() -> Alpn {
    Alpn::from_bytes(KNOT_PUBLISH_ALPN)
}

pub fn publish_policy(
    network: NetworkId,
    trusted_roots: Vec<TrustedRoot>,
    accepted_profiles: Vec<ProfileRef>,
    max_sessions: Option<u32>,
) -> LocalNetworkPolicy {
    let mut policy = LocalNetworkPolicy::closed(network);
    policy.trusted_roots = trusted_roots;
    policy.accepted_profiles = accepted_profiles;
    policy.services.insert(
        KNOT_PUBLISH_SERVICE.into(),
        ServiceRule::new(
            ServiceAccess::MemberOnly,
            KNOT_PUBLISH_DOMAIN,
            [KNOT_PUBLISH_READ_ACTION],
            false,
            max_sessions,
        ),
    );
    policy
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublishRefusal {
    NotAdmitted(DenyReason),
    CarrierNoiseMismatch,
    ActionNotServed(String),
    CapacityExhausted,
}

#[derive(Debug, thiserror::Error)]
pub enum PublishCarrierError {
    #[error("Knot publishing carrier accept failed: {0}")]
    Carrier(TransportError),
    #[error("Knot publishing Noise handshake failed: {0}")]
    Noise(TransportError),
    #[error(transparent)]
    Setup(#[from] SetupError),
    #[error(transparent)]
    Handshake(#[from] IoHandshakeError),
}

pub async fn accept_publish_session<T: Transport>(
    transport: &T,
    identity: &Ed25519Keypair,
    policy: &LocalNetworkPolicy,
    ledger: &RevocationLedger,
    now_ms: u64,
    active_sessions: u32,
) -> Result<
    Result<AdmittedSecureSession<PreparedStream<T::Stream>>, PublishRefusal>,
    PublishCarrierError,
> {
    accept_publish_session_with_setup(
        transport,
        identity,
        policy,
        ledger,
        now_ms,
        active_sessions,
        default_publish_setup_gate(),
        SetupLimits::default(),
    )
    .await
}

pub(crate) fn default_publish_setup_gate() -> &'static SetupGate {
    static GATE: OnceLock<SetupGate> = OnceLock::new();
    GATE.get_or_init(|| SetupGate::new(16))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn accept_publish_session_with_setup<T: Transport>(
    transport: &T,
    identity: &Ed25519Keypair,
    policy: &LocalNetworkPolicy,
    ledger: &RevocationLedger,
    now_ms: u64,
    active_sessions: u32,
    gate: &SetupGate,
    limits: SetupLimits,
) -> Result<
    Result<AdmittedSecureSession<PreparedStream<T::Stream>>, PublishRefusal>,
    PublishCarrierError,
> {
    let accepted = transport
        .accept(publish_alpn())
        .await
        .map_err(PublishCarrierError::Carrier)?;
    let (stream, facts) = accepted.into_session();

    let security_policy = ServiceSecurityPolicy::noise(publish_alpn(), None, limits);
    let (mut stream, security, guard) = gate
        .noise_responder(identity, stream, &security_policy)
        .await?;
    if facts
        .authenticated_initiator
        .is_some_and(|peer| Some(peer) != security.peer().map(|p| p.to_bytes()))
    {
        let _ = stream.shutdown().await;
        guard.refused();
        return Ok(Err(PublishRefusal::CarrierNoiseMismatch));
    }

    let channel = security
        .secure_channel_facts()
        .ok_or(SetupError::Security)?;
    let admitted = guard
        .run(admit_session_secure(
            stream,
            policy,
            ledger,
            &facts,
            &channel,
            SecureIdentityPolicy::MatchCarrierWhenPresent,
            now_ms,
            active_sessions,
        ))
        .await??;
    let mut session = match admitted {
        Ok(session) => session,
        Err(reason) => {
            guard.refused();
            return Ok(Err(PublishRefusal::NotAdmitted(reason)));
        },
    };
    if !serves_publish_action(&session.session.principal) {
        let action = session.session.principal.action.action.clone();
        let _ = session.session.stream.shutdown().await;
        guard.refused();
        return Ok(Err(PublishRefusal::ActionNotServed(action)));
    }
    guard.admitted()?;
    Ok(Ok(session))
}

fn serves_publish_action(principal: &notochord::AdmittedPrincipal) -> bool {
    principal.action.domain == KNOT_PUBLISH_DOMAIN
        && principal.action.action == KNOT_PUBLISH_READ_ACTION
        && path_covers(KNOT_PUBLISH_SERVICE, &principal.action.path)
}
