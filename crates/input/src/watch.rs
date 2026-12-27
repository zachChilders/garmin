//! Target glue for the button GPIO. UNVERIFIED ON HARDWARE.
//!
//! Nothing here reads a pin yet. The GPIO code needs `fr245-pac`, which lands
//! with P3-1. Until then `sample` (behind the `watch` feature) returns `None`, and
//! a caller keeps its last state. Nothing in this crate touches a register.

/// Reads the raw button levels as a bitmask, or `None` if no sample is available.
#[cfg(feature = "watch")]
pub fn sample() -> Option<u8> {
    None
}
