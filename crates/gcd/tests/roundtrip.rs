mod common;

use gcd::{parse, Error};

/// Each stock file must parse and serialize back to the same bytes.
fn assert_round_trip(name: &str) {
    let Some(bytes) = common::fixture(name) else {
        return;
    };
    let gcd = parse(&bytes).unwrap_or_else(|e| panic!("{name}: parse failed: {e}"));
    assert!(
        gcd.trailing().is_empty(),
        "{name}: unexpected trailing bytes"
    );
    assert!(!gcd.records().is_empty(), "{name}: no records");
    assert!(gcd.to_bytes() == bytes, "{name}: round trip differs");
}

#[test]
fn fr245_main_loader_round_trips() {
    assert_round_trip("Forerunner245_1370.gcd");
}

#[test]
fn fr245_sensor_hub_round_trips() {
    assert_round_trip("Forerunner245_SensorHub_1804.gcd");
}

#[test]
fn fr245_antble_round_trips() {
    assert_round_trip("Forerunner245_ANTBLE_615.gcd");
}

#[test]
fn stock_file_with_bad_signature_is_rejected() {
    let Some(mut bytes) = common::fixture("Forerunner245_1370.gcd") else {
        return;
    };
    bytes[0] = b'X';
    assert_eq!(parse(&bytes), Err(Error::BadSignature));
}
