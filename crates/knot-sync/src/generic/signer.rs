// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Who signs a space's operations (dramatis persona document D54, D88): a
//! seed in this process, signed with p2panda's key as before, or a
//! stickleback [`Writer`] whose key sits in custody.

use p2panda_core::SigningKey;
pub use stickleback::Writer;
use zeroize::Zeroizing;

/// A signer, borrowed.
#[derive(Clone, Copy)]
pub enum Signer<'a> {
    Seed(&'a [u8; 32]),
    Writer(&'a Writer),
}

impl Signer<'_> {
    /// The writer key.
    pub fn public_key(self) -> [u8; 32] {
        match self {
            Self::Seed(seed) => *SigningKey::from_bytes(seed).verifying_key().as_bytes(),
            Self::Writer(writer) => writer.public_key(),
        }
    }
}

/// What an authoring call signs with.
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

/// A signer kept: a seed, cleared on drop, or a writer.
pub enum HeldSigner {
    Seed(Zeroizing<[u8; 32]>),
    Writer(Writer),
}

impl HeldSigner {
    /// Keep `signer`; a seed is copied once, into a cleared slot.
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
