use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Zeroize)]
pub struct VaultDocument {
    pub id: String,
    pub title: String,
    pub body: Vec<u8>,
    pub media_type: String,
}

#[must_use]
pub fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
