use std::fs;
use std::sync::{Arc, Barrier};
use std::time::Duration;

use chirograph::{
    CapabilityProfile, IntentResult, PresentationCapability, ProjectionSession, ResumeRequest,
    SaveTextV1, SessionStatus,
};
use graphshell_host::admission::{CONNECT_ACTION, GRAPHSHELL_DOMAIN, PROJECTION_SERVICE, open_session};
use graphshell_host::carrier::{accept_projection_session, projection_policy};
use graphshell_client::{ResolvedContent, RetainedEndpointSession};
use graphshell_host::lifecycle::SessionAuthority;
use graphshell_host::endpoint_catalog::ResidentEndpointCatalog;
use ostiary::route::ResidentEndpointRoute;
use graphshell_host::projection_host::ResidentProjectionHost;
use graphshell_host::network_carrier::{
    CarrierRuntime, NetworkCarrier, dial_projection_session, projection_binding,
};
use graphshell_host::session_notices::serve_admitted_session_notifying;
use graphshell_endpoint::ResumableProjectionSource;
use insigne::delegation::{
    CapabilityScope, DelegationCertificate, DelegationParent, SignedDelegationCertificate,
};
use notochord::{
    LocalNetworkPolicy, NetworkId, ProfileRef, RevocationLedger, TrafficClass, TrustedRoot,
};
use personae::delegation::Issue;
use personae::{IdentityProvider, InMemoryProvider};
use tempfile::tempdir;
use transport::PeerID;
use transport::memory::MemoryTransport;

const NETWORK: NetworkId = NetworkId([3; 32]);
const ROOT_AUTHORITY: [u8; 32] = [7; 32];
const NOW_MS: u64 = 50;
const DOCUMENT: &str = "field.djot";

fn holder() -> InMemoryProvider {
    InMemoryProvider::from_seed([1; 32])
}

fn profile_ref() -> ProfileRef {
    ProfileRef {
        id: "mere.base".into(),
        revision: 1,
    }
}

fn grant(subject: [u8; 32]) -> SignedDelegationCertificate {
    SignedDelegationCertificate::issue(
        &holder(),
        DelegationCertificate::new(
            DelegationParent::Root(ROOT_AUTHORITY),
            holder().master_public_key().to_bytes(),
            subject,
            CapabilityScope {
                domain: GRAPHSHELL_DOMAIN.into(),
                resource: NETWORK.0.to_vec(),
                path_prefix: PROJECTION_SERVICE.into(),
                actions: [CONNECT_ACTION.to_string()].into_iter().collect(),
            },
            5,
            10,
            Some(NOW_MS + 3_600_000),
            1,
            [1; 32],
        ),
    )
    .expect("issue certificate")
}

fn policy() -> LocalNetworkPolicy {
    projection_policy(
        NETWORK,
        vec![TrustedRoot {
            authority: ROOT_AUTHORITY,
            issuer: holder().master_public_key().to_bytes(),
        }],
        vec![profile_ref()],
        None,
    )
}

fn viewing_profile() -> CapabilityProfile {
    CapabilityProfile::new([
        PresentationCapability::EditableText,
        PresentationCapability::PortableCard,
    ])
}

fn pairing(
    visitor: &InMemoryProvider,
    holder_tag: u8,
) -> (MemoryTransport, MemoryTransport, PeerID, PeerID) {
    let subject = visitor.master_public_key().to_bytes();
    let visitor_peer = PeerID::from_bytes(&subject).expect("visitor peer");
    let mut holder_bytes = holder().master_public_key().to_bytes();
    holder_bytes[0] = holder_tag;
    let holder_peer = PeerID::from_bytes(&holder_bytes).expect("holder peer");
    let (server, client) = MemoryTransport::pair(holder_peer, visitor_peer);
    (server, client, holder_peer, visitor_peer)
}

fn mount(
    client: &MemoryTransport,
    holder_peer: PeerID,
    visitor_peer: PeerID,
    visitor: &InMemoryProvider,
    nonce: [u8; 32],
    handle: tokio::runtime::Handle,
) -> (RetainedEndpointSession, ProjectionSession) {
    let subject = visitor.master_public_key().to_bytes();
    let hello = open_session(
        visitor,
        NETWORK,
        profile_ref(),
        TrafficClass::Interactive,
        nonce,
        &projection_binding(visitor_peer),
        vec![grant(subject)],
    )
    .expect("hello");
    let stream = handle
        .block_on(dial_projection_session(
            client,
            holder_peer,
            &hello,
            &policy().limits,
        ))
        .expect("dial")
        .expect("the holder admits this visitor");
    let carrier = NetworkCarrier::over(stream, CarrierRuntime::borrowed(handle));
    let mut retained = RetainedEndpointSession::over(Box::new(carrier), viewing_profile())
        .expect("discover the holder's endpoint");
    let session = retained.mount(0).expect("mount the projected vault");
    (retained, session)
}

fn read_document(
    retained: &mut RetainedEndpointSession,
    session: &ProjectionSession,
) -> (
    sceno::InstanceId,
    String,
    Vec<u8>,
    chirograph::AdvertisedAction,
) {
    retained
        .resolve_all(session)
        .expect("resolve the projection")
        .into_iter()
        .find_map(|(target, presentation)| match presentation.content {
            ResolvedContent::EditableText(editable) if editable.address.ends_with(DOCUMENT) => {
                Some((
                    target,
                    editable.source,
                    editable.base_token,
                    presentation.semantics.actions[0].clone(),
                ))
            }
            _ => None,
        })
        .expect("the holder disclosed the document as editable source")
}

fn vault_host(root: std::path::PathBuf) -> ResidentProjectionHost {
    let mut catalog = ResidentEndpointCatalog::new();
    catalog
        .register_resumable_notifying("knot", "Knot", move |_| {
            knot_editor::KnotEndpoint::open_writable(&root, knot_editor::KnotWriteGrant::new(4096))
                .map_err(|error| error.to_string())
        })
        .expect("register the vault route");
    ResidentProjectionHost::new(
        policy(),
        ResidentEndpointRoute::new("knot", Duration::from_millis(10)).expect("route"),
        catalog,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn two_place_members_edit_one_held_document_through_projection() {
    let vault = tempdir().unwrap();
    let path = vault.path().join(DOCUMENT);
    fs::write(&path, "# Field\n").unwrap();

    let ada = InMemoryProvider::from_seed([4; 32]);
    let bo = InMemoryProvider::from_seed([9; 32]);
    let (ada_server, ada_client, ada_holder_peer, ada_peer) = pairing(&ada, 0xa1);
    let (bo_server, bo_client, bo_holder_peer, bo_peer) = pairing(&bo, 0xb2);
    let mut host = vault_host(vault.path().to_path_buf());

    let mounted = Arc::new(Barrier::new(2));
    let handle = tokio::runtime::Handle::current();

    let ada_barrier = Arc::clone(&mounted);
    let ada_handle = handle.clone();
    let ada_thread = tokio::task::spawn_blocking(move || {
        let (mut retained, session) = mount(
            &ada_client,
            ada_holder_peer,
            ada_peer,
            &ada,
            [21; 32],
            ada_handle,
        );
        let (target, source, token, action) = read_document(&mut retained, &session);
        ada_barrier.wait();

        let result = retained
            .invoke(
                &session,
                target,
                &action,
                &SaveTextV1 {
                    base_token: token,
                    source: "# Field\n\nAda was here.\n".into(),
                },
            )
            .expect("submit the save");
        retained.close().expect("close Ada's session");
        (source, result)
    });

    let bo_barrier = Arc::clone(&mounted);
    let bo_handle = handle.clone();
    let bo_thread = tokio::task::spawn_blocking(move || {
        let (mut retained, session) = mount(
            &bo_client,
            bo_holder_peer,
            bo_peer,
            &bo,
            [22; 32],
            bo_handle,
        );
        let (_, before, _, _) = read_document(&mut retained, &session);
        bo_barrier.wait();

        let heard = retained.wait_for_change().expect("Bo hears the bell");
        let (_, after, _, _) = read_document(&mut retained, &session);
        retained.close().expect("close Bo's session");
        (before, heard, after)
    });

    let ada_served = host
        .accept_one(&ada_server, || NOW_MS)
        .await
        .expect("accept Ada")
        .expect("Ada is admitted");
    let bo_served = host
        .accept_one(&bo_server, || NOW_MS)
        .await
        .expect("accept Bo")
        .expect("Bo is admitted");
    assert_ne!(
        ada_served.subject(),
        bo_served.subject(),
        "two peers, not one peer twice"
    );

    let (ada_saw, saved) = ada_thread.await.unwrap();
    let (bo_before, bo_heard, bo_after) = bo_thread.await.unwrap();
    ada_served.finished().await.expect("join").expect("served");
    bo_served.finished().await.expect("join").expect("served");

    assert_eq!(ada_saw, "# Field\n", "Ada opened the holder's document");
    assert_eq!(bo_before, "# Field\n", "so did Bo");
    assert_eq!(saved, IntentResult::Accepted, "the holder took Ada's edit");
    assert!(bo_heard, "the bell carried a revision Bo had not seen");
    assert_eq!(
        bo_after, "# Field\n\nAda was here.\n",
        "Bo sees what the holder holds"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "# Field\n\nAda was here.\n",
        "and the holder's own file is the truth both were reading"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_visitor_whose_holder_goes_away_is_told_rather_than_shown_a_stale_copy() {
    let vault = tempdir().unwrap();
    let path = vault.path().join(DOCUMENT);
    fs::write(&path, "# Field\n").unwrap();

    let ada = InMemoryProvider::from_seed([4; 32]);
    let (ada_server, ada_client, ada_holder_peer, ada_peer) = pairing(&ada, 0xa1);

    let (mounted_tx, mounted_rx) = std::sync::mpsc::channel();
    let (gone_tx, gone_rx) = std::sync::mpsc::channel();
    let handle = tokio::runtime::Handle::current();

    let visitor = tokio::task::spawn_blocking(move || {
        let (mut retained, session) = mount(
            &ada_client,
            ada_holder_peer,
            ada_peer,
            &ada,
            [21; 32],
            handle,
        );
        let (_, source, _, _) = read_document(&mut retained, &session);
        let live = retained.client().mounted(&session).unwrap().status;
        mounted_tx.send(()).unwrap();

        gone_rx.recv().unwrap();
        let refused = retained.resnapshot(&session).unwrap_err();
        let after = retained.client().mounted(&session).unwrap().status;
        let still_there = retained
            .client()
            .mounted(&session)
            .map(|scene| scene.scene.active_item_count())
            .unwrap_or_default();
        (source, live, refused, after, still_there)
    });

    let mut admitted = accept_projection_session(
        &ada_server,
        &policy(),
        &RevocationLedger::default(),
        NOW_MS,
        0,
    )
    .await
    .expect("accept")
    .expect("admitted");
    let authority = SessionAuthority::retain_admitted(&admitted);
    let revocations = std::sync::RwLock::new(RevocationLedger::new());
    let mut endpoint = knot_editor::KnotEndpoint::open_writable(
        vault.path(),
        knot_editor::KnotWriteGrant::new(4096),
    )
    .expect("open the vault");
    let mut resume = |endpoint: &mut knot_editor::KnotEndpoint, request: ResumeRequest| {
        ResumableProjectionSource::resume(endpoint, request).map_err(|error| error.to_string())
    };
    let waiting = tokio::task::spawn_blocking(move || mounted_rx.recv().unwrap());
    tokio::select! {
        _ = serve_admitted_session_notifying(
            &mut admitted,
            &authority,
            &revocations,
            &mut endpoint,
            &mut resume,
            || NOW_MS,
            Duration::from_millis(10),
        ) => panic!("the visitor did not close this session"),
        _ = waiting => {}
    }
    drop(admitted);
    drop(endpoint);
    drop(ada_server);
    gone_tx.send(()).unwrap();

    let (source, live, refused, after, still_there) = visitor.await.unwrap();
    assert_eq!(source, "# Field\n", "the visitor saw the holder's document");
    assert_eq!(live, SessionStatus::Live, "and it was live while served");
    assert!(
        refused.contains("no longer reachable"),
        "the refusal names the cause: {refused}"
    );
    assert_eq!(
        after,
        SessionStatus::Disconnected,
        "the visitor is told, rather than left holding a Live scene it cannot save"
    );
    assert!(
        still_there > 0,
        "the scene is kept so a host can show what was there, just not offer to save it"
    );
}
