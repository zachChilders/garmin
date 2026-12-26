//! Running GCD checksum, ported from `grmn/chksum.py`.
//!
//! A type-1 record holds a one-byte fixer. The file is valid when the byte sum
//! of everything up to and including that fixer is 0 mod 256.

use alloc::vec::Vec;

use crate::record::{Error as RecordError, Record, SIGNATURE};

/// Record type of a type-1 checksum fixer.
const TYPE_RECTIFIER: u16 = 0x0001;

/// Running wrapping `u8` sum over the bytes of a GCD file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checksum {
    sum: u8,
    last_byte: u8,
}

impl Default for Checksum {
    fn default() -> Self {
        Self::new()
    }
}

impl Checksum {
    /// Starts an empty sum. The last byte starts at `0xff`, as in the Python reference.
    pub const fn new() -> Self {
        Self {
            sum: 0,
            last_byte: 0xff,
        }
    }

    /// Adds `data` to the running sum. An empty slice changes nothing.
    pub fn add(&mut self, data: &[u8]) {
        self.sum = data.iter().fold(self.sum, |s, &b| s.wrapping_add(b));
        if let Some(&last) = data.last() {
            self.last_byte = last;
        }
    }

    /// The running sum mod 256.
    pub const fn sum(&self) -> u8 {
        self.sum
    }

    /// The last byte added, or `0xff` if none has been added.
    pub const fn last_byte(&self) -> u8 {
        self.last_byte
    }

    /// The fixer byte that makes the sum so far 0 mod 256: `(0x100 - sum) & 0xff`.
    pub const fn fixer(&self) -> u8 {
        0u8.wrapping_sub(self.sum)
    }

    /// True when the sum so far is 0 mod 256.
    pub const fn is_valid(&self) -> bool {
        self.sum == 0
    }

    /// The fixer that would be correct if the last byte added were a placeholder.
    ///
    /// Equal to `fixer()` computed over all bytes except the last one.
    pub const fn expected(&self) -> u8 {
        let without_last = self.sum.wrapping_sub(self.last_byte);
        0u8.wrapping_sub(without_last)
    }
}

/// Sets each type-1 record to the fixer that makes the running sum 0 mod 256
/// after it. The sum covers the signature, then each record's header and
/// payload in order. A fixer's own header is `01 00 01 00`.
pub(crate) fn fix_rectifiers(records: Vec<Record>) -> Result<Vec<Record>, RecordError> {
    let mut sum = Checksum::new();
    sum.add(&SIGNATURE);
    let mut out = Vec::with_capacity(records.len());
    for record in records {
        if record.kind() == TYPE_RECTIFIER {
            sum.add(&[0x01, 0x00, 0x01, 0x00]);
            let fixer = sum.fixer();
            sum.add(&[fixer]);
            out.push(Record::new(TYPE_RECTIFIER, alloc::vec![fixer])?);
        } else {
            // Every payload is at most 0xffff bytes, so the length fits in a u16.
            let len = record.payload().len() as u16;
            sum.add(&record.kind().to_le_bytes());
            sum.add(&len.to_le_bytes());
            sum.add(record.payload());
            out.push(record);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::Checksum;

    #[test]
    fn new_is_empty_and_valid() {
        let c = Checksum::new();
        assert_eq!(c.sum(), 0);
        assert_eq!(c.last_byte(), 0xff);
        assert_eq!(c.fixer(), 0);
        assert!(c.is_valid());
    }

    #[test]
    fn small_sum_fixer() {
        // 1 + 2 + 3 = 6, so the fixer is 0x100 - 6 = 0xfa.
        let mut c = Checksum::new();
        c.add(&[1, 2, 3]);
        assert_eq!(c.sum(), 6);
        assert_eq!(c.fixer(), 0xfa);
        assert!(!c.is_valid());

        c.add(&[c.fixer()]);
        assert!(c.is_valid());
    }

    #[test]
    fn sum_that_wraps_to_zero_is_valid() {
        let mut c = Checksum::new();
        c.add(&[0xff, 0x01]);
        assert_eq!(c.sum(), 0);
        assert!(c.is_valid());
        assert_eq!(c.fixer(), 0);
    }

    #[test]
    fn sum_wraps_mod_256() {
        // 0xff + 0xff = 0x1fe, which is 0xfe mod 256; the fixer is 0x02.
        let mut c = Checksum::new();
        c.add(&[0xff, 0xff]);
        assert_eq!(c.sum(), 0xfe);
        assert_eq!(c.fixer(), 0x02);
    }

    #[test]
    fn expected_matches_fixer_over_bytes_before_last() {
        // Bytes before the last: 0x10 + 0x20 = 0x30, so the fixer is 0xd0.
        let mut c = Checksum::new();
        c.add(&[0x10, 0x20, 0x30]);
        assert_eq!(c.sum(), 0x60);
        assert_eq!(c.last_byte(), 0x30);
        assert_eq!(c.expected(), 0xd0);

        // Replacing the placeholder with the expected value makes the file valid.
        let mut fixed = Checksum::new();
        fixed.add(&[0x10, 0x20, c.expected()]);
        assert!(fixed.is_valid());
    }

    #[test]
    fn expected_is_stable_when_last_byte_is_already_the_fixer() {
        // Sum over [0x10, 0x20, 0xd0] is 0x100 = 0, and the bytes before the
        // last sum to 0x30, so the expected fixer is 0xd0 again.
        let mut c = Checksum::new();
        c.add(&[0x10, 0x20, 0xd0]);
        assert!(c.is_valid());
        assert_eq!(c.expected(), 0xd0);
    }

    #[test]
    fn split_adds_match_one_shot() {
        let mut one = Checksum::new();
        one.add(&[1, 2, 3, 4, 5]);

        let mut split = Checksum::new();
        split.add(&[1, 2]);
        split.add(&[3, 4, 5]);

        assert_eq!(one, split);
    }

    #[test]
    fn empty_add_keeps_last_byte() {
        let mut c = Checksum::new();
        c.add(&[0x30]);
        c.add(&[]);
        assert_eq!(c.last_byte(), 0x30);
        assert_eq!(c.sum(), 0x30);
    }

    #[test]
    fn flipping_one_byte_breaks_validity() {
        let mut good = Checksum::new();
        good.add(&[1, 2, 3, 0xfa]);
        assert!(good.is_valid());

        let mut bad = Checksum::new();
        bad.add(&[1, 2, 3, 0xfb]);
        assert!(!bad.is_valid());
    }
}
