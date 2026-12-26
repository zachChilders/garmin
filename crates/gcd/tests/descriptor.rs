mod common;

use gcd::descriptor::{binaries, Value};

const FR245_1370: &str = "Forerunner245_1370.gcd";

#[test]
fn fr245_1370_has_two_descriptors_with_the_expected_fields() {
    let Some(bytes) = common::fixture(FR245_1370) else {
        return;
    };
    let file = gcd::parse(&bytes).unwrap();
    let found = binaries(&file).unwrap();

    assert_eq!(found.len(), 2);

    let block_types: Vec<_> = found.iter().map(|b| b.descriptor().block_type()).collect();
    assert_eq!(block_types, [Some(0x0505), Some(0x02bd)]);

    let lengths: Vec<_> = found.iter().map(|b| b.descriptor().binary_len()).collect();
    assert_eq!(lengths, [Some(37120), Some(5_079_040)]);

    for binary in &found {
        let d = binary.descriptor();
        assert_eq!(d.hw_id(), Some(0x0c04));
        assert_eq!(d.version(), Some(0x055a));
        assert_eq!(d.get(0x1014), Some(&Value::U16(0xd2)));
        assert_eq!(d.get(0x1015), Some(&Value::U16(0x320)));
        assert_eq!(binary.payload().len(), d.binary_len().unwrap() as usize);
    }
}

#[test]
fn fr245_1370_binary_records_respect_the_size_limit() {
    let Some(bytes) = common::fixture(FR245_1370) else {
        return;
    };
    let file = gcd::parse(&bytes).unwrap();
    let found = binaries(&file).unwrap();

    assert_eq!(found[0].records().len(), 1);
    assert!(found[1].records().len() > 1);
    for record in found.iter().flat_map(|b| b.records()) {
        assert!(record.payload().len() <= 0xff00);
    }
}

#[test]
fn fr245_1370_descriptor_payloads_re_encode_byte_for_byte() {
    let Some(bytes) = common::fixture(FR245_1370) else {
        return;
    };
    let file = gcd::parse(&bytes).unwrap();
    let found = binaries(&file).unwrap();

    // The stock file lists each field list (type 6) and its values (type 7)
    // in order, one pair per descriptor.
    let stock: Vec<_> = file
        .records()
        .iter()
        .filter(|r| r.kind() == 0x0006 || r.kind() == 0x0007)
        .collect();
    assert_eq!(stock.len(), found.len() * 2);

    for (i, binary) in found.iter().enumerate() {
        let d = binary.descriptor();
        assert_eq!(stock[2 * i].kind(), 0x0006);
        assert_eq!(stock[2 * i].payload(), d.field_list_payload().as_slice());
        assert_eq!(stock[2 * i + 1].kind(), 0x0007);
        assert_eq!(stock[2 * i + 1].payload(), d.values_payload().as_slice());
    }
}
