use site_model::clip::{self, ClipError, ClipFrame};

pub use site_model::address::{AddressError, AddressHost, KnotAddress};
pub use site_model::clip::{CLIP_PATH, ClipPayloadV1, clip_address, clip_body};
pub use site_model::editions::{self, EditionId, EditionOperation, EditionWriter, SigningKey};

pub const KNOT_TOOL: &str = "knot";

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    Address(AddressError),
    Clip(ClipError),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Address(e) => e.fmt(f),
            Self::Clip(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for FrameError {}

impl From<ClipError> for FrameError {
    fn from(error: ClipError) -> Self {
        Self::Clip(error)
    }
}

#[derive(Clone, Debug)]
pub struct EditionFrame {
    inner: ClipFrame,
}

pub struct Republished {
    pub operation: EditionOperation,
    pub payload: Vec<u8>,
    pub address: KnotAddress,
}

impl EditionFrame {
    pub fn open(
        address: &str,
        operations: &[EditionOperation],
        payload: &[u8],
    ) -> Result<Self, FrameError> {
        let address = KnotAddress::parse(address).map_err(FrameError::Address)?;
        let inner = clip::open_clip(&address, operations, payload)?;
        Ok(Self { inner })
    }

    pub fn payload(&self) -> &ClipPayloadV1 {
        &self.inner.payload
    }

    pub fn knot_body(&self) -> &str {
        &self.inner.payload.knot_body
    }

    pub fn source_url(&self) -> &str {
        &self.inner.payload.source_url
    }

    pub fn edition_id(&self) -> EditionId {
        self.inner.edition.id
    }

    pub fn address(&self) -> KnotAddress {
        clip::clip_address(self.inner.key, self.inner.edition.id)
    }

    pub fn republish(
        &self,
        writer: &mut EditionWriter,
        author_key: [u8; 32],
        edited_body: Option<&str>,
        created_ms: u64,
    ) -> Result<Republished, FrameError> {
        let edited = edited_body.map(|body| ClipPayloadV1 {
            knot_body: body.into(),
            ..self.inner.payload.clone()
        });
        let (operation, payload) =
            clip::republish(&self.inner, writer, edited.as_ref(), KNOT_TOOL, created_ms)?;
        let address = clip::clip_address(author_key, EditionId(*operation.hash.as_bytes()));
        Ok(Republished {
            operation,
            payload,
            address,
        })
    }
}
