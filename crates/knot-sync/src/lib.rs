pub mod generic;
pub mod knot;
#[cfg(feature = "reservoir")]
mod reservoir;
#[cfg(test)]
mod test_support;

pub(crate) use knot::document;
pub use knot::{
    composition, did_key, predicates, recipe, relations,
};
pub use knot::composition::{
    AnchorError, ByteSpan, CollectionError, CollectionItem, CollectionOrganization, DocumentAnchor,
    ItemKind, MAX_ID_BYTES, MAX_ITEMS, MAX_LABEL_BYTES, MAX_PACK_SOURCES, MAX_STORE_BYTES,
    MAX_TAG_BYTES, MAX_TAGS, MAX_TEXT_BYTES, OrganizeComposition, PackSource, bounded_nonempty,
};
pub use knot::did_key::{did_key, did_key_verifying_key};
pub use knot::document::{VaultDocument, hex32};
pub use knot_file_catalog::KnotFileRevisionV1;
pub use knot::predicates::{
    KNOT_PREDICATE_IRI_PREFIX, KnotPredicateCatalogV1, KnotPredicateDefinitionV1,
    KnotPredicateReplacementV1, KnotRejectedPredicateV1, mint_predicate_iri,
};
pub use knot::recipe::{RecipeJson, RecipeValidator};
pub use knot::relations::{
    KNOT_REL_VOCAB, KNOT_RELATION_CONTEXT_CHARS, KnotCorePredicateV1, KnotPredicateRefV1,
    KnotRejectedRelationV1, KnotRelationAssertionV1, KnotRelationEndpointV1,
    KnotRelationPositionV1, KnotRelationRetractionV1, KnotUnverifiedRelationV1,
    capture_endpoint_context,
};
#[cfg(feature = "reservoir")]
pub use reservoir::{NOTES_DOMAIN, ReservoirOpenError, open_through_reservoir};
pub use generic::{AsSigner, HeldSigner, Signer, SyncSealer, Writer};
pub use generic::{
    AssertedTime as KnotAssertedTime, EncryptionProfile as KnotEncryptionProfile,
    SyncCipher as KnotSyncCipher, SyncExt as KnotSyncExt,
};
pub use knot::{
    KNOT_COMMONS_ENCRYPTION_PROFILE, KnotAutomaticTextMerge, KnotCheckpointRepairReceipt,
    KnotCheckpointSnapshot, KnotDocumentConflict, KnotDocumentProjection, KnotDocumentVersion,
    KnotDomain, KnotEpochExecutionReceipt, KnotOfflineMemberEpochHold, KnotOfflineMemberRecovery,
    KnotProjectionCheckpoint, KnotProjectionStrictness, KnotSyncError, KnotSyncEvent,
    KnotSyncFileStore, KnotSyncStore, KnotTailReceipt,
};
