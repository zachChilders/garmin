mod common;

use gcd::descriptor::binaries;
use gcd::pack::pack;
use gcd::{parse, Checksum, SIGNATURE};

const FR245_1370: &str = "Forerunner245_1370.gcd";

/// Every type-1 fixer is correct: the running sum is 0 mod 256 after each one.
fn rectifiers_valid(bytes: &[u8]) -> bool {
    let mut sum = Checksum::new();
    sum.add(&SIGNATURE);
    let mut pos = SIGNATURE.len();
    loop {
        let kind = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
        let len = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        if kind == 0xffff && len == 0 {
            return true;
        }
        let payload = &bytes[pos + 4..pos + 4 + len];
        sum.add(&kind.to_le_bytes());
        sum.add(&(len as u16).to_le_bytes());
        sum.add(payload);
        if kind == 0x0001 && !sum.is_valid() {
            return false;
        }
        pos += 4 + len;
    }
}

#[test]
fn stock_regions_repacked_with_the_stock_template_give_the_stock_file() {
    let Some(bytes) = common::fixture(FR245_1370) else {
        return;
    };
    let stock = parse(&bytes).unwrap();
    let owned: Vec<(u16, Vec<u8>)> = binaries(&stock)
        .unwrap()
        .iter()
        .map(|b| (b.descriptor().block_type().unwrap(), b.payload()))
        .collect();
    let regions: Vec<(u16, &[u8])> = owned.iter().map(|(b, p)| (*b, p.as_slice())).collect();

    let packed = pack(&stock, &regions, None).unwrap();
    assert!(packed.to_bytes() == bytes);
}

#[test]
fn changed_region_validates_and_records_the_new_length() {
    let Some(bytes) = common::fixture(FR245_1370) else {
        return;
    };
    let stock = parse(&bytes).unwrap();
    let found = binaries(&stock).unwrap();
    let main = found
        .iter()
        .find(|b| b.descriptor().block_type() == Some(0x0505))
        .unwrap();
    let mut changed = main.payload();
    changed.truncate(1000);
    changed[0] ^= 0xff;

    let other = found
        .iter()
        .find(|b| b.descriptor().block_type() == Some(0x02bd))
        .unwrap()
        .payload();
    let packed_bytes = pack(&stock, &[(0x0505, &changed)], None)
        .unwrap()
        .to_bytes();

    assert!(rectifiers_valid(&packed_bytes));
    let reread = binaries(&parse(&packed_bytes).unwrap()).unwrap();
    let main_again = reread
        .iter()
        .find(|b| b.descriptor().block_type() == Some(0x0505))
        .unwrap();
    assert_eq!(main_again.descriptor().binary_len(), Some(1000));
    assert_eq!(main_again.payload(), changed);
    let other_again = reread
        .iter()
        .find(|b| b.descriptor().block_type() == Some(0x02bd))
        .unwrap();
    assert_eq!(other_again.payload(), other);
}
