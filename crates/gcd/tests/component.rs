mod common;

use gcd::{parse, ComponentHeader};

/// Finds the first `0x0401` record in a stock file and decodes its header.
fn header_of(name: &str) -> Option<ComponentHeader> {
    let file = common::fixture(name)?;
    let gcd = parse(&file).expect("stock file parses");
    gcd.records().iter().find_map(ComponentHeader::of)
}

#[test]
fn antble_615_header() {
    let Some(header) = header_of("Forerunner245_ANTBLE_615.gcd") else {
        return;
    };
    assert_eq!(
        header,
        ComponentHeader::Firmware {
            version: 615,
            sku: "006-B3204-00".into(),
            hw_id: 3204,
        }
    );
}

#[test]
fn sensorhub_1804_header() {
    let Some(header) = header_of("Forerunner245_SensorHub_1804.gcd") else {
        return;
    };
    assert_eq!(
        header,
        ComponentHeader::Firmware {
            version: 1804,
            sku: "006-B3078-00".into(),
            hw_id: 3078,
        }
    );
}
