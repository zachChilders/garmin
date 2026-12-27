//! USB mass-storage skeleton for the GUPDATE.GCD drop path. Compile-only.
//!
//! UNVERIFIED ON HARDWARE. This module drives no hardware. There is no USB controller
//! driver, no flash driver and no storage implementation yet. `NoStorage` fails every
//! operation, and the policy is read-only, so nothing here can write a block even if it
//! were called. The design is in `docs/design/usb-msc.md`.
//!
//! Do not flash an image built with this feature until the owner has run checkpoint C-P3-6.

// Skeleton: nothing calls these items until the USB glue lands. Remove this allow with it.
#![allow(dead_code)]

use usb_msc::{Error, Msc, Policy, Range, Storage};

/// Storage with no backing device. Every operation fails.
pub struct NoStorage;

/// Error for [`NoStorage`]: there is no device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoDevice;

impl Storage for NoStorage {
    type Error = NoDevice;

    fn block_count(&self) -> u32 {
        0
    }

    fn read(&mut self, _lba: u32, _buf: &mut [u8]) -> Result<(), NoDevice> {
        Err(NoDevice)
    }

    fn write(&mut self, _lba: u32, _buf: &[u8]) -> Result<(), NoDevice> {
        Err(NoDevice)
    }
}

/// Blocks that must never be written. Addresses are unknown or unconfirmed; this list is
/// the policy from `docs/re/flash-map.md`, expressed as a block range. Empty until the
/// layout is mapped, and the read-only policy below makes it moot in this skeleton.
pub const PROTECTED: &[Range] = &[];

/// Writable ranges. Empty: nothing is writable until the layout is mapped and checked.
pub const ALLOWED: &[Range] = &[];

/// The mass-storage layer as this skeleton builds it: no device, read-only policy.
pub fn skeleton() -> Msc<'static, NoStorage> {
    Msc::new(NoStorage, Policy::new(ALLOWED, PROTECTED), 512)
}

/// The error type for the skeleton's routed operations.
pub type SkeletonError = Error<NoDevice>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_refuses_every_write() {
        let mut msc = skeleton();
        let block = [0u8; 512];
        assert!(matches!(msc.write(0, &block), Err(Error::Denied(_))));
    }

    #[test]
    fn skeleton_has_no_blocks() {
        assert_eq!(skeleton().block_count(), 0);
    }
}
