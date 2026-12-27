//! Clock and power bring-up for the main image (P3-2).
//!
//! UNVERIFIED ON HARDWARE. Nothing here has run on a watch.
//!
//! SAFETY: a wrong clock or power write can hang the watch or leave it
//! unbootable. This module does not write any clock or power register.
//! The ordered init sequence is UNRESOLVED (docs/re/clock-init.md, section 3):
//! there is no order and no value for any write. So `bring_up` refuses with
//! `ClockError::SequenceUnresolved` and performs no writes. The owner's
//! checkpoint C-P2-5 has to settle the order and the values first.
//!
//! What is here instead:
//! - `STORE_SITES`: the 72 candidate byte stores from the note, as data.
//! - `Block` and `Bus`: the register map (recalled Kinetis names, SVD style)
//!   and a write seam, so a real bus or a test recorder can be plugged in.
//! - `divider_for`: divider arithmetic, which the sequence will need.

mod sites;

pub use sites::{StoreSite, STORE_SITES};

/// Blocks of the memory map, named as in the Kinetis K-series reference
/// (recalled, not checked against the manual; see docs/re/clock-init.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    /// MCG, clock generator.
    Mcg,
    /// SIM, system integration and clock gates.
    Sim,
    /// SMC, power mode control.
    Smc,
    /// OSC, crystal oscillator.
    Osc,
    /// PMC, power management.
    Pmc,
    /// VTOR in the System Control Block.
    Vtor,
}

impl Block {
    /// The base address of the block's register window.
    pub const fn base(self) -> u32 {
        match self {
            Block::Mcg => 0x4006_4000,
            Block::Sim => 0x4004_8000,
            Block::Smc => 0x4007_E000,
            Block::Osc => 0x4006_5000,
            Block::Pmc => 0x4007_D000,
            Block::Vtor => 0xE000_ED08,
        }
    }
}

/// Byte-wide register access. The owner's bring-up supplies a volatile
/// implementation for the watch; tests use a recorder.
pub trait Bus {
    /// Writes one byte to `address`.
    fn write8(&mut self, address: u32, value: u8);
}

/// Why clock bring-up did not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockError {
    /// The ordered init sequence is not known (docs/re/clock-init.md, section 3).
    SequenceUnresolved,
}

/// Clock and power bring-up. Refuses until the sequence is resolved, and
/// writes nothing to `bus` in the meantime.
pub fn bring_up<B: Bus>(_bus: &mut B) -> Result<(), ClockError> {
    Err(ClockError::SequenceUnresolved)
}

/// The smallest divider `n` in `1..=max` with `source_hz / n <= target_hz`.
///
/// Returns `None` when `target_hz` is zero, `max` is zero, or no divider in
/// range reaches the target. Integer division rounds down, so the result is
/// never faster than the target.
pub fn divider_for(source_hz: u32, target_hz: u32, max: u32) -> Option<u32> {
    if target_hz == 0 || max == 0 {
        return None;
    }
    (1..=max).find(|&n| source_hz / n <= target_hz)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records every write, so a test can check that none were made.
    #[derive(Default)]
    struct Recorder {
        writes: Vec<(u32, u8)>,
    }

    impl Bus for Recorder {
        fn write8(&mut self, address: u32, value: u8) {
            self.writes.push((address, value));
        }
    }

    #[test]
    fn there_are_72_candidate_sites() {
        assert_eq!(STORE_SITES.len(), 72);
    }

    #[test]
    fn every_site_address_is_inside_its_block() {
        for s in STORE_SITES {
            let base = s.block.base();
            match s.block {
                // VTOR is one word, so only its exact address matches.
                Block::Vtor => assert_eq!(s.address, base, "site {:#x}", s.site),
                _ => assert!(
                    (base..base + 0x1000).contains(&s.address),
                    "site {:#x} address {:#x} outside {:?}",
                    s.site,
                    s.address,
                    s.block
                ),
            }
        }
    }

    #[test]
    fn sites_are_addresses_inside_the_image_and_in_order() {
        let mut last = 0;
        for s in STORE_SITES {
            assert!(s.site < 0x004D_8000, "site {:#x} outside the image", s.site);
            assert!(s.site >= last, "sites are listed in address order");
            last = s.site;
        }
    }

    #[test]
    fn bring_up_refuses_and_writes_nothing() {
        let mut bus = Recorder::default();
        assert_eq!(bring_up(&mut bus), Err(ClockError::SequenceUnresolved));
        assert!(bus.writes.is_empty());
    }

    #[test]
    fn divider_is_the_smallest_that_reaches_the_target() {
        assert_eq!(divider_for(48_000_000, 24_000_000, 16), Some(2));
        assert_eq!(divider_for(48_000_000, 48_000_000, 16), Some(1));
        // 10 / 2 = 5 is too fast for 4, but 10 / 3 = 3 is not.
        assert_eq!(divider_for(10, 4, 16), Some(3));
    }

    #[test]
    fn divider_refuses_impossible_requests() {
        assert_eq!(divider_for(48_000_000, 1, 16), None);
        assert_eq!(divider_for(48_000_000, 0, 16), None);
        assert_eq!(divider_for(48_000_000, 24_000_000, 0), None);
    }
}
