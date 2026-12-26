//! Typed records, parser, and writer for Garmin GCD update files.
//!
//! This crate is `no_std` and only needs `alloc`.

#![no_std]

extern crate alloc;

pub mod checksum;

pub use checksum::Checksum;
