use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use muniment::Backend;
use quinn::crypto::rustls::QuicServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::{
    DocumentFormat, KnotPublishCatalog, KnotPublishError, KnotPublishedDocument, KnotSyncStore,
    KnotVault, PublicationId,
};

pub const MARK_ALPN: &[u8] = b"mark";
pub const MARK_DEFAULT_PORT: u16 = 6309;
pub const MARK_MAX_REQUEST_BYTES: usize = 4096;
pub const MARK_MAX_METADATA_BYTES: usize = 64 * 1024;
pub const MARK_MAX_DOCUMENT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkReadAdapterLimits {
    pub max_document_bytes: usize,
}

impl Default for MarkReadAdapterLimits {
    fn default() -> Self {
        Self {
            max_document_bytes: MARK_MAX_DOCUMENT_BYTES,
        }
    }
}

impl MarkReadAdapterLimits {
    fn clamped(self) -> Self {
        Self {
            max_document_bytes: self.max_document_bytes.min(MARK_MAX_DOCUMENT_BYTES),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MarkTimestamp(String);

impl MarkTimestamp {
    pub fn parse(value: impl Into<String>) -> Result<Self, MarkAdapterError> {
        let value = value.into();
        if !is_utc_rfc3339_seconds(&value) {
            return Err(MarkAdapterError::InvalidTimestamp);
        }
        Ok(Self(value))
    }

    pub fn now() -> Result<Self, MarkAdapterError> {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| MarkAdapterError::Clock)?
            .as_secs();
        let days = (seconds / 86_400) as i64;
        let seconds_of_day = seconds % 86_400;
        let (year, month, day) = civil_from_days(days);
        let hour = seconds_of_day / 3_600;
        let minute = (seconds_of_day % 3_600) / 60;
        let second = seconds_of_day % 60;
        Self::parse(format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
        ))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MarkVersionId(u64);

impl MarkVersionId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkSnapshotOutcome {
    Created(MarkVersionId),
    Unchanged(MarkVersionId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkReadAccess {
    Public,
    TokenHash([u8; 32]),
}

impl MarkReadAccess {
    pub fn protected(token: impl AsRef<[u8]>) -> Self {
        Self::TokenHash(sha256(token.as_ref()))
    }

    fn allows(&self, candidate: Option<&str>) -> bool {
        match self {
            Self::Public => true,
            Self::TokenHash(expected) => candidate
                .is_some_and(|candidate| constant_time_eq(expected, &sha256(candidate.as_bytes()))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkVersion {
    pub id: MarkVersionId,
    pub modified: MarkTimestamp,
    pub source_operation: [u8; 32],
    pub source_media_type: String,
    pub body: Vec<u8>,
    stored: Vec<u8>,
    etag: [u8; 32],
    content_hash: [u8; 32],
}

impl MarkVersion {
    pub fn etag(&self) -> String {
        hex(&self.etag)
    }

    pub fn content_hash(&self) -> String {
        format!("sha256-{}", hex(&self.content_hash))
    }

    #[cfg(test)]
    fn stored(&self) -> &[u8] {
        &self.stored
    }
}

#[derive(Clone, Debug)]
struct MarkDocument {
    access: MarkReadAccess,
    publication: PublicationId,
    versions: Vec<MarkVersion>,
}

#[derive(Clone, Debug)]
pub struct MarkReadAdapter {
    limits: MarkReadAdapterLimits,
    documents: BTreeMap<String, MarkDocument>,
    current_content: BTreeMap<[u8; 32], String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkRequest {
    Fetch {
        path: String,
        auth: Option<String>,
        if_none_match: Option<String>,
        if_modified_since: Option<MarkTimestamp>,
    },
    Versions {
        path: String,
        auth: Option<String>,
    },
    Other {
        verb: String,
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkResponse {
    status: &'static str,
    metadata: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl MarkResponse {
    fn ok(metadata: impl IntoIterator<Item = (&'static str, String)>, body: Vec<u8>) -> Self {
        Self {
            status: "ok",
            metadata: metadata.into_iter().collect(),
            body,
        }
    }

    fn not_modified() -> Self {
        Self {
            status: "not-modified",
            metadata: Vec::new(),
            body: Vec::new(),
        }
    }

    fn not_found() -> Self {
        Self {
            status: "not-found",
            metadata: Vec::new(),
            body: b"# Not found\n\nThis document is not available.\n".to_vec(),
        }
    }

    fn bad_request() -> Self {
        Self {
            status: "bad-request",
            metadata: Vec::new(),
            body: b"# Bad request\n\nThe Mark request is malformed.\n".to_vec(),
        }
    }

    fn not_permitted() -> Self {
        Self {
            status: "not-permitted",
            metadata: Vec::new(),
            body: b"# Not permitted\n\nThis Mark adapter is read-only.\n".to_vec(),
        }
    }

    pub fn status(&self) -> &str {
        self.status
    }

    pub fn to_wire(&self) -> Vec<u8> {
        let mut output = format!("---\nstatus: {}\n", self.status).into_bytes();
        for (key, value) in &self.metadata {
            output.extend_from_slice(format!("{key}: {value}\n").as_bytes());
        }
        output.extend_from_slice(b"---\n");
        output.extend_from_slice(&self.body);
        output
    }
}

pub struct MarkQuicHost {
    endpoint: quinn::Endpoint,
    adapter: Arc<RwLock<MarkReadAdapter>>,
}

impl MarkQuicHost {
    pub fn bind(
        address: SocketAddr,
        server_config: quinn::ServerConfig,
        adapter: Arc<RwLock<MarkReadAdapter>>,
    ) -> Result<Self, MarkServerError> {
        let endpoint = quinn::Endpoint::server(server_config, address)
            .map_err(|error| MarkServerError::Bind(error.to_string()))?;
        Ok(Self { endpoint, adapter })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, MarkServerError> {
        self.endpoint
            .local_addr()
            .map_err(|error| MarkServerError::Bind(error.to_string()))
    }

    pub async fn serve_once(&self) -> Result<(), MarkServerError> {
        let incoming = self
            .endpoint
            .accept()
            .await
            .ok_or(MarkServerError::Closed)?;
        let connection = incoming
            .await
            .map_err(|error| MarkServerError::Connection(error.to_string()))?;
        while let Ok((mut send, mut receive)) = connection.accept_bi().await {
            let request = receive
                .read_to_end(MARK_MAX_REQUEST_BYTES + MARK_MAX_METADATA_BYTES)
                .await
                .map_err(|error| MarkServerError::Stream(error.to_string()))?;
            let response = self.adapter.read().await.respond(&request).to_wire();
            send.write_all(&response)
                .await
                .map_err(|error| MarkServerError::Stream(error.to_string()))?;
            send.finish()
                .map_err(|error| MarkServerError::Stream(error.to_string()))?;
        }
        Ok(())
    }
}

pub fn mark_server_config(
    certificates: Vec<CertificateDer<'static>>,
    private_key: PrivateKeyDer<'static>,
) -> Result<quinn::ServerConfig, MarkServerError> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut tls = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certificates, private_key)
        .map_err(|error| MarkServerError::Config(error.to_string()))?;
    tls.alpn_protocols = vec![MARK_ALPN.to_vec()];
    let crypto = QuicServerConfig::try_from(tls)
        .map_err(|error| MarkServerError::Config(error.to_string()))?;
    Ok(quinn::ServerConfig::with_crypto(Arc::new(crypto)))
}

#[derive(Debug, thiserror::Error)]
pub enum MarkAdapterError {
    #[error("Mark export paths must be absolute .md paths without traversal")]
    InvalidPath,
    #[error("the Mark request is malformed")]
    MalformedRequest,
    #[error("the Mark request exceeds its fixed limit")]
    RequestTooLarge,
    #[error("the Mark timestamp must be RFC 3339 UTC at second precision")]
    InvalidTimestamp,
    #[error("the system clock is before the Unix epoch")]
    Clock,
    #[error("the Mark export does not exist")]
    UnknownExport,
    #[error("a Mark path cannot be rebound to a different native publication")]
    RebindPath,
    #[error("the native source does not match this export selection")]
    PublicationMismatch,
    #[error("the native source digest does not match its bytes")]
    InvalidSourceDigest,
    #[error("the native media type cannot be converted to CommonMark: {0}")]
    UnsupportedSource(String),
    #[error("the Knot-to-CommonMark projection failed: {0}")]
    CommonMarkConversion(String),
    #[error("the projected CommonMark document exceeds the configured Mark limit")]
    DocumentTooLarge,
    #[error("the Mark numeric version sequence is exhausted")]
    VersionOverflow,
    #[error("the selected native publication is not available for export")]
    NativeNotAvailable,
    #[error(transparent)]
    NativeSource(KnotPublishError),
}

#[derive(Debug, thiserror::Error)]
pub enum MarkServerError {
    #[error("could not configure Mark TLS: {0}")]
    Config(String),
    #[error("could not bind Mark QUIC listener: {0}")]
    Bind(String),
    #[error("Mark listener closed")]
    Closed,
    #[error("Mark QUIC connection failed: {0}")]
    Connection(String),
    #[error("Mark QUIC stream failed: {0}")]
    Stream(String),
}

const HEALTH_BODY: &[u8] = b"# Knot Mark read adapter\n\nReady.\n";

#[cfg(test)]
mod tests;

mod adapter;

mod validation;

pub use validation::decode_mark_request;

use validation::{
    civil_from_days, constant_time_eq, hex, is_utc_rfc3339_seconds, mark_chain_is_valid,
    mark_stored_version, parse_content_hash, resolve_mark_path, sha256, validate_document_path,
};
