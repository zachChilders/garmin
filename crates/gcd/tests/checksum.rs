mod common;

use gcd::Checksum;

/// Walks the record headers of the stock 1370 file and checks every type-1 fixer.
///
/// The fixer rule: the byte sum of the file from offset 0 through the fixer
/// byte, inclusive, is 0 mod 256. Skips when `GCD_FIXTURES_DIR` is unset.
#[test]
fn stock_1370_fixers_validate() {
    let Some(file) = common::fixture("Forerunner245_1370.gcd") else {
        return;
    };
    assert_eq!(&file[..8], b"GARMINd\0");

    let mut sum = Checksum::new();
    let mut summed = 0; // bytes of `file` already added to `sum`
    let mut fixers = 0;
    let mut pos = 8;

    while pos + 4 <= file.len() {
        let kind = u16::from_le_bytes([file[pos], file[pos + 1]]);
        let len = u16::from_le_bytes([file[pos + 2], file[pos + 3]]) as usize;
        let body = pos + 4;
        if kind == 0xffff {
            break;
        }
        assert!(
            body + len <= file.len(),
            "record at {pos} overruns the file"
        );

        if kind == 0x0001 {
            assert_eq!(len, 1, "type-1 record at {pos} must hold one byte");
            let fixer_at = body;
            sum.add(&file[summed..=fixer_at]);
            summed = fixer_at + 1;
            assert!(sum.is_valid(), "fixer at offset {fixer_at} fails the sum");
            fixers += 1;
        }
        pos = body + len;
    }

    assert!(fixers > 0, "expected at least one type-1 fixer");
}
