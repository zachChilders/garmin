//! Host-testable parts of the firmware. UNVERIFIED ON HARDWARE.
//!
//! The binaries in `src/` drive the watch. This library holds pure logic that
//! runs under `cargo test`. Each module sits behind a feature so that a default
//! build does not change.

#![cfg_attr(not(test), no_std)]

#[cfg(feature = "clocks")]
pub mod clocks;
