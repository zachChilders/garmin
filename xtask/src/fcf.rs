//! Flash configuration field (FCF) guard for `build-update`.
//!
//! UNVERIFIED ON HARDWARE. Kinetis hypothesis: the FCF sits at `0x400`-`0x40F`,
//! and its FSEC byte at `0x40C` sets flash security and mass erase. The rules
//! below mirror `check_fcf` in `tools/swd/swd.py`, so the packer and the probe
//! tool agree. The FSEC bit meanings are not checked against a datasheet.
//!
//! SAFETY: writing an FSEC that secures the chip with mass erase disabled
//! locks out SWD permanently. Any write that covers physical `0x40C` must be
//! checked before anything is written.
//!
//! Scope (C2): the 0x02bd app image is linked at `0x3000` and never covers
//! `0x400`, so `build-update` gets `NotCovered` for it and refuses nothing. The
//! FCF belongs to the bootloader, in the first `0x3000` bytes, which the app
//! update does not replace. This check is for a bootloader image that covers it.

/// First byte of the flash configuration field.
pub const FCF_START: u32 = 0x400;
/// One past the last byte of the flash configuration field.
pub const FCF_END: u32 = 0x410;
/// The FSEC byte within the field.
pub const FSEC_ADDR: u32 = 0x40C;
/// The two-bit value that means "unsecured" (or "enabled", for MEEN and KEYEN's
/// refusal rule). `0b10` is the value both fields treat as the unsecured state.
const UNSECURED: u8 = 0b10;

/// What the check found.
#[derive(Debug, PartialEq, Eq)]
pub enum Report {
    /// The image does not cover the flash configuration field, so it cannot
    /// change FSEC. Nothing is checked, and nothing is refused.
    NotCovered,
    /// FSEC leaves the chip unsecured and mass-erasable. `warnings` lists
    /// conditions that do not lock SWD by themselves.
    Unsecured {
        fsec: u8,
        warnings: Vec<&'static str>,
    },
}

/// Checks the bytes `image` that would be written at `base`.
///
/// Returns `Err` when the write would secure the chip, or would disable mass
/// erase. It also returns `Err` for an image that covers part of the field
/// but not FSEC, because then the check cannot be made.
pub fn check_fcf(base: u32, image: &[u8]) -> Result<Report, String> {
    let base = u64::from(base);
    let end = base + image.len() as u64;
    if end <= u64::from(FCF_START) || base >= u64::from(FCF_END) {
        return Ok(Report::NotCovered);
    }
    let fsec_addr = u64::from(FSEC_ADDR);
    if !(base <= fsec_addr && fsec_addr < end) {
        return Err(format!(
            "the image covers part of the flash configuration field but not FSEC (0x{FSEC_ADDR:03X}); cannot verify it"
        ));
    }
    let fsec = image[(fsec_addr - base) as usize];

    let mut hard = Vec::new();
    if fsec & 0b11 != UNSECURED {
        hard.push("SEC would secure the device");
    }
    if (fsec >> 4) & 0b11 == UNSECURED {
        hard.push("MEEN would disable mass erase");
    }
    if !hard.is_empty() {
        return Err(format!(
            "FSEC 0x{fsec:02X}: {}; refusing (permanent SWD lockout risk)",
            hard.join("; ")
        ));
    }

    let mut warnings = Vec::new();
    if (fsec >> 6) & 0b11 != UNSECURED {
        warnings.push("backdoor key is off (warning only; does not lock SWD by itself)");
    }
    Ok(Report::Unsecured { fsec, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic image covering the field, with `fsec` at FSEC and the rest zero.
    fn image_with_fsec(fsec: u8) -> Vec<u8> {
        let mut image = vec![0u8; (FCF_END) as usize];
        image[FSEC_ADDR as usize] = fsec;
        image
    }

    #[test]
    fn the_standard_unsecured_value_is_accepted() {
        // 0xFE: SEC unsecured, mass erase enabled, backdoor key off (a warning).
        match check_fcf(0, &image_with_fsec(0xFE)).unwrap() {
            Report::Unsecured { fsec, warnings } => {
                assert_eq!(fsec, 0xFE);
                assert_eq!(warnings.len(), 1);
            }
            other => panic!("expected unsecured, got {other:?}"),
        }
    }

    #[test]
    fn a_value_that_secures_the_device_is_refused() {
        // SEC = 0b00: secured.
        let err = check_fcf(0, &image_with_fsec(0xFC)).unwrap_err();
        assert!(err.contains("SEC would secure the device"), "{err}");
    }

    #[test]
    fn a_value_that_disables_mass_erase_is_refused() {
        // MEEN = 0b10: mass erase disabled. 0xEE has SEC unsecured.
        let err = check_fcf(0, &image_with_fsec(0xEE)).unwrap_err();
        assert!(err.contains("MEEN would disable mass erase"), "{err}");
    }

    #[test]
    fn an_image_that_misses_the_field_is_not_checked() {
        assert_eq!(
            check_fcf(0, &vec![0u8; FCF_START as usize]),
            Ok(Report::NotCovered)
        );
        assert_eq!(check_fcf(FCF_END, &[0u8; 16]), Ok(Report::NotCovered));
    }

    #[test]
    fn an_image_that_covers_part_of_the_field_but_not_fsec_is_refused() {
        // Ends one byte before FSEC: the field is partly covered, FSEC is not.
        let err = check_fcf(0, &vec![0u8; FSEC_ADDR as usize]).unwrap_err();
        assert!(err.contains("cannot verify"), "{err}");
    }

    #[test]
    fn a_base_inside_the_field_is_checked_from_its_offset() {
        // The image starts at 0x400 and carries FSEC at its offset 0x0C.
        let mut image = vec![0u8; 16];
        image[0x0C] = 0xFC;
        assert!(check_fcf(FCF_START, &image).is_err());
        image[0x0C] = 0xFE;
        assert!(check_fcf(FCF_START, &image).is_ok());
    }
}
