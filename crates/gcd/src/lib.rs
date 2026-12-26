//! Typed records, parser, and writer for Garmin GCD update files.
//!
//! This crate is `no_std` and only needs `alloc`.

#![no_std]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod checksum;
pub mod component;
pub mod descriptor;
pub mod pack;
#[cfg(feature = "std")]
pub mod recipe;
mod record;

pub use checksum::Checksum;
pub use component::ComponentHeader;
pub use record::{parse, Error, Gcd, Record, END_TYPE, MAX_PAYLOAD_LEN, SIGNATURE};
