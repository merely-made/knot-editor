use p2panda_core::SigningKey;
pub use stickleback::Writer;
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
pub enum Signer<'a> {
    Seed(&'a [u8; 32]),
    Writer(&'a Writer),
}

impl Signer<'_> {
    pub fn public_key(self) -> [u8; 32] {
        match self {
            Self::Seed(seed) => *SigningKey::from_bytes(seed).verifying_key().as_bytes(),
            Self::Writer(writer) => writer.public_key(),
        }
    }
}

pub trait AsSigner {
    fn signer(&self) -> Signer<'_>;
}

impl AsSigner for [u8; 32] {
    fn signer(&self) -> Signer<'_> {
        Signer::Seed(self)
    }
}

impl AsSigner for Zeroizing<[u8; 32]> {
    fn signer(&self) -> Signer<'_> {
        Signer::Seed(self)
    }
}

impl AsSigner for Writer {
    fn signer(&self) -> Signer<'_> {
        Signer::Writer(self)
    }
}

pub enum HeldSigner {
    Seed(Zeroizing<[u8; 32]>),
    Writer(Writer),
}

impl HeldSigner {
    pub fn of(signer: &impl AsSigner) -> Self {
        match signer.signer() {
            Signer::Seed(seed) => Self::Seed(Zeroizing::new(*seed)),
            Signer::Writer(writer) => Self::Writer(writer.clone()),
        }
    }
}

impl AsSigner for HeldSigner {
    fn signer(&self) -> Signer<'_> {
        match self {
            Self::Seed(seed) => Signer::Seed(seed),
            Self::Writer(writer) => Signer::Writer(writer),
        }
    }
}
