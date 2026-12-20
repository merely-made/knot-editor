use knot_file_catalog::KnotFileRevisionV1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotPersonaDisplayV1 {
    pub stable_id: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnotRetainEncryptionV1 {
    PersonalVaultV1,
    CommonsDataV1,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotRetainTargetV1 {
    pub persona: KnotPersonaDisplayV1,
    pub space_id: [u8; 32],
    pub writer: [u8; 32],
    pub encryption: KnotRetainEncryptionV1,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotRetainReceiptV1 {
    pub target: KnotRetainTargetV1,
    pub document_id: String,
    pub operation: [u8; 32],
    pub already_retained: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotRetainError(pub String);

impl std::fmt::Display for KnotRetainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KnotRetainError {}

pub trait KnotRetainPort: Send + Sync {
    fn target(&self) -> &KnotRetainTargetV1;

    fn retain_reviewed(
        &self,
        expected_target: &KnotRetainTargetV1,
        revision: KnotFileRevisionV1,
    ) -> Result<KnotRetainReceiptV1, KnotRetainError>;
}
