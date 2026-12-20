#![cfg_attr(doctest, doc = include_str!("../tests/doctests.md"))]
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod meter;
pub mod phone;
pub mod sonance;
pub mod syllable;
pub mod weight;

#[cfg(feature = "english")]
pub mod english;

pub use phone::{Class, Phone, Stress};
pub use syllable::{Syllable, SyllableRule};
pub use weight::{Weight, WeightRule};
