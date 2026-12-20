use std::collections::{BTreeMap, BTreeSet};

use insigne::delegation::{
    CapabilityScope, DelegationCertificate, DelegationParent, DelegationRevocation,
    SignedDelegationCertificate, SignedDelegationRevocation,
};
use muniment::Backend;
use notochord::{NetworkId, RetainedAuthority, RevocationLedger};
use personae::IdentityProvider;
use personae::delegation::{DelegationError, Issue};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{KnotSyncError, KnotSyncStore, KnotVault, VaultDocument};

pub const KNOT_PUBLISH_ALPN: &[u8] = b"mere/knot-publish/v1";
pub const KNOT_PUBLISH_DOMAIN: &str = "mere.knot";
pub const KNOT_PUBLISH_SERVICE: &str = "/services/knot-publish";
pub const KNOT_PUBLISH_READ_ACTION: &str = "read";
pub const KNOT_SHARE_TICKET_VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PublicationId(Uuid);

impl PublicationId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }

    pub fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for PublicationId {
    fn default() -> Self {
        Self::new()
    }
}

pub fn publication_path(publication: PublicationId) -> String {
    format!("{KNOT_PUBLISH_SERVICE}/{}", publication.as_uuid())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnotPublication {
    pub id: PublicationId,
    pub source_document: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnotPublishEligibility {
    Eligible,
    PendingHistory,
    Conflicted,
    AutomaticMerge,
    NoCurrentHead,
    UnsupportedMediaType,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotPublishCandidate {
    pub source_document: String,
    pub title: String,
    pub media_type: String,
    pub head: Option<[u8; 32]>,
    pub eligibility: KnotPublishEligibility,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnotPublishCatalog {
    publications: BTreeMap<PublicationId, KnotPublication>,
}

impl KnotPublishCatalog {
    pub fn publish(&mut self, source_document: impl Into<String>) -> PublicationId {
        let id = PublicationId::new();
        self.publish_as(id, source_document);
        id
    }

    pub fn publish_as(&mut self, id: PublicationId, source_document: impl Into<String>) {
        self.publications.insert(
            id,
            KnotPublication {
                id,
                source_document: source_document.into(),
            },
        );
    }

    pub fn unpublish(&mut self, id: PublicationId) -> Option<KnotPublication> {
        self.publications.remove(&id)
    }

    pub fn contains(&self, id: PublicationId) -> bool {
        self.publications.contains_key(&id)
    }

    pub async fn candidates<B>(
        &self,
        store: &KnotSyncStore<B>,
        vault: &KnotVault,
    ) -> Result<Vec<KnotPublishCandidate>, KnotPublishError>
    where
        B: Backend + Clone,
    {
        let projection = store.projection(vault).await?;
        let has_pending = !projection.pending.is_empty();
        let conflicts = projection
            .conflicts
            .iter()
            .map(|conflict| conflict.id.clone())
            .collect::<BTreeSet<_>>();
        let automatic_merges = projection
            .automatic_merges
            .iter()
            .map(|merge| merge.id.clone())
            .collect::<BTreeSet<_>>();
        let heads = projection.document_heads;
        Ok(projection
            .documents
            .into_iter()
            .map(|document| {
                let head = heads.get(&document.id).copied();
                let eligibility = if has_pending {
                    KnotPublishEligibility::PendingHistory
                } else if conflicts.contains(&document.id) {
                    KnotPublishEligibility::Conflicted
                } else if automatic_merges.contains(&document.id) {
                    KnotPublishEligibility::AutomaticMerge
                } else if head.is_none() {
                    KnotPublishEligibility::NoCurrentHead
                } else if !is_publishable_media_type(&document.media_type) {
                    KnotPublishEligibility::UnsupportedMediaType
                } else {
                    KnotPublishEligibility::Eligible
                };
                KnotPublishCandidate {
                    source_document: document.id,
                    title: document.title,
                    media_type: document.media_type,
                    head,
                    eligibility,
                }
            })
            .collect())
    }

    #[cfg(feature = "peers")]
    pub(crate) fn selection(&self, id: PublicationId) -> Option<&KnotPublication> {
        self.publications.get(&id)
    }

    pub fn list(
        &self,
        authority: &RetainedAuthority,
        ledger: &RevocationLedger,
        now_ms: u64,
    ) -> Vec<PublicationId> {
        if authority.lapse(ledger, now_ms).is_some() {
            return Vec::new();
        }
        self.publications
            .keys()
            .copied()
            .filter(|id| authority.covers(&publication_path(*id), KNOT_PUBLISH_READ_ACTION, now_ms))
            .collect()
    }

    pub async fn get_current<B>(
        &self,
        store: &KnotSyncStore<B>,
        vault: &KnotVault,
        authority: &RetainedAuthority,
        ledger: &RevocationLedger,
        now_ms: u64,
        id: PublicationId,
    ) -> Result<KnotPublishRead, KnotPublishError>
    where
        B: Backend + Clone,
    {
        let Some(publication) = self.authorized_publication(authority, ledger, now_ms, id) else {
            return Ok(KnotPublishRead::NotAvailable);
        };
        let Some((document, head)) = self.current_eligible(store, vault, publication).await? else {
            return Ok(KnotPublishRead::NotAvailable);
        };
        Ok(KnotPublishRead::Document(KnotPublishedDocument::new(
            id, document, head,
        )))
    }

    pub async fn get_version<B>(
        &self,
        store: &KnotSyncStore<B>,
        vault: &KnotVault,
        authority: &RetainedAuthority,
        ledger: &RevocationLedger,
        now_ms: u64,
        id: PublicationId,
        operation: [u8; 32],
    ) -> Result<KnotPublishRead, KnotPublishError>
    where
        B: Backend + Clone,
    {
        let Some(publication) = self.authorized_publication(authority, ledger, now_ms, id) else {
            return Ok(KnotPublishRead::NotAvailable);
        };
        if self
            .current_eligible(store, vault, publication)
            .await?
            .is_none()
        {
            return Ok(KnotPublishRead::NotAvailable);
        }
        let Some(document) = store
            .document_version(vault, &publication.source_document, operation)
            .await?
        else {
            return Ok(KnotPublishRead::NotAvailable);
        };
        if !is_publishable_media_type(&document.media_type) {
            return Ok(KnotPublishRead::NotAvailable);
        }
        Ok(KnotPublishRead::Document(KnotPublishedDocument::new(
            id, document, operation,
        )))
    }

    #[cfg(feature = "peers")]
    pub(crate) async fn current_for_mark_export<B>(
        &self,
        store: &KnotSyncStore<B>,
        vault: &KnotVault,
        id: PublicationId,
    ) -> Result<Option<KnotPublishedDocument>, KnotPublishError>
    where
        B: Backend + Clone,
    {
        let Some(publication) = self.publications.get(&id) else {
            return Ok(None);
        };
        let Some((document, head)) = self.current_eligible(store, vault, publication).await? else {
            return Ok(None);
        };
        Ok(Some(KnotPublishedDocument::new(id, document, head)))
    }

    pub fn issue_share<P: IdentityProvider>(
        &self,
        issuer: &P,
        request: KnotShareRecipient,
    ) -> Result<KnotShareTicket, KnotShareControlError> {
        if !self.contains(request.publication) {
            return Err(KnotShareControlError::UnknownPublication);
        }
        let certificate = SignedDelegationCertificate::issue(
            issuer,
            DelegationCertificate::new(
                DelegationParent::Root(request.root_authority),
                issuer.master_public_key().to_bytes(),
                request.reader,
                CapabilityScope {
                    domain: KNOT_PUBLISH_DOMAIN.into(),
                    resource: request.network.0.to_vec(),
                    path_prefix: publication_path(request.publication),
                    actions: [KNOT_PUBLISH_READ_ACTION.into()].into_iter().collect(),
                },
                request.issued_at_ms,
                request.issued_at_ms,
                request.expires_at_ms,
                0,
                share_nonce(),
            ),
        )?;
        Ok(KnotShareTicket::new(
            request.publisher,
            request.endpoint_ticket,
            request.network,
            request.publication,
            vec![certificate],
            request.pinned_head,
        ))
    }

    fn authorized_publication<'a>(
        &'a self,
        authority: &RetainedAuthority,
        ledger: &RevocationLedger,
        now_ms: u64,
        id: PublicationId,
    ) -> Option<&'a KnotPublication> {
        authority
            .lapse(ledger, now_ms)
            .is_none()
            .then(|| self.publications.get(&id))
            .flatten()
            .filter(|_| authority.covers(&publication_path(id), KNOT_PUBLISH_READ_ACTION, now_ms))
    }

    async fn current_eligible<B>(
        &self,
        store: &KnotSyncStore<B>,
        vault: &KnotVault,
        publication: &KnotPublication,
    ) -> Result<Option<(VaultDocument, [u8; 32])>, KnotPublishError>
    where
        B: Backend + Clone,
    {
        let projection = store.projection(vault).await?;
        if !projection.pending.is_empty()
            || projection
                .conflicts
                .iter()
                .any(|conflict| conflict.id == publication.source_document)
            || projection
                .automatic_merges
                .iter()
                .any(|merge| merge.id == publication.source_document)
        {
            return Ok(None);
        }
        let Some(head) = projection
            .document_heads
            .get(&publication.source_document)
            .copied()
        else {
            return Ok(None);
        };
        let Some(document) = projection
            .documents
            .into_iter()
            .find(|document| document.id == publication.source_document)
        else {
            return Ok(None);
        };
        if !is_publishable_media_type(&document.media_type) {
            return Ok(None);
        }
        Ok(Some((document, head)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnotPublishRead {
    Document(KnotPublishedDocument),
    NotAvailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotPublishedDocument {
    pub publication: PublicationId,
    pub media_type: String,
    pub body: Vec<u8>,
    pub operation: [u8; 32],
    pub body_digest: [u8; 32],
}

impl KnotPublishedDocument {
    fn new(publication: PublicationId, document: VaultDocument, operation: [u8; 32]) -> Self {
        let body_digest = *blake3::hash(&document.body).as_bytes();
        Self {
            publication,
            media_type: document.media_type,
            body: document.body,
            operation,
            body_digest,
        }
    }

    pub fn body_digest_matches(&self) -> bool {
        *blake3::hash(&self.body).as_bytes() == self.body_digest
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnotShareTicket {
    pub version: u16,
    pub publisher: [u8; 32],
    pub endpoint_ticket: String,
    pub network: NetworkId,
    pub service_path: String,
    pub publication: PublicationId,
    pub delegations: Vec<SignedDelegationCertificate>,
    pub pinned_head: Option<[u8; 32]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotShareRecipient {
    pub publication: PublicationId,
    pub publisher: [u8; 32],
    pub reader: [u8; 32],
    pub network: NetworkId,
    pub endpoint_ticket: String,
    pub root_authority: [u8; 32],
    pub issued_at_ms: u64,
    pub expires_at_ms: Option<u64>,
    pub pinned_head: Option<[u8; 32]>,
}

pub fn revoke_share<P: IdentityProvider>(
    issuer: &P,
    ticket: &KnotShareTicket,
    at_ms: u64,
) -> Result<SignedDelegationRevocation, KnotShareControlError> {
    let certificate = ticket
        .delegations
        .last()
        .ok_or(KnotShareControlError::MissingDelegation)?;
    Ok(SignedDelegationRevocation::issue(
        issuer,
        DelegationRevocation::new(
            certificate.certificate.id(),
            issuer.master_public_key().to_bytes(),
            certificate.certificate.scope.clone(),
            at_ms,
            share_nonce(),
        ),
    )?)
}

impl KnotShareTicket {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        publisher: [u8; 32],
        endpoint_ticket: impl Into<String>,
        network: NetworkId,
        publication: PublicationId,
        delegations: Vec<SignedDelegationCertificate>,
        pinned_head: Option<[u8; 32]>,
    ) -> Self {
        Self {
            version: KNOT_SHARE_TICKET_VERSION,
            publisher,
            endpoint_ticket: endpoint_ticket.into(),
            network,
            service_path: KNOT_PUBLISH_SERVICE.into(),
            publication,
            delegations,
            pinned_head,
        }
    }

    pub fn accepts(&self, document: &KnotPublishedDocument) -> bool {
        self.version == KNOT_SHARE_TICKET_VERSION
            && self.service_path == KNOT_PUBLISH_SERVICE
            && self.publication == document.publication
            && self
                .pinned_head
                .is_none_or(|expected| expected == document.operation)
            && document.body_digest_matches()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum KnotPublishError {
    #[error(transparent)]
    Sync(#[from] KnotSyncError),
}

#[derive(Debug, thiserror::Error)]
pub enum KnotShareControlError {
    #[error("the document is not selected for publication")]
    UnknownPublication,
    #[error("the share ticket has no delegation to revoke")]
    MissingDelegation,
    #[error(transparent)]
    Delegation(#[from] DelegationError),
}

fn is_publishable_media_type(media_type: &str) -> bool {
    matches!(media_type, "text/djot" | "text/markdown")
}

fn share_nonce() -> [u8; 32] {
    let left = Uuid::new_v4();
    let right = Uuid::new_v4();
    let mut nonce = [0u8; 32];
    nonce[..16].copy_from_slice(left.as_bytes());
    nonce[16..].copy_from_slice(right.as_bytes());
    nonce
}

#[cfg(test)]
mod tests;
