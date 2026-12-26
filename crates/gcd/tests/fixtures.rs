mod common;

#[test]
fn missing_fixture_is_none() {
    assert!(common::fixture("definitely-not-a-real-gcd-file.gcd").is_none());
}

#[test]
fn fixture_when_present_is_nonempty() {
    let Some(bytes) = common::fixture("Forerunner245_1370.gcd") else {
        return;
    };
    assert!(!bytes.is_empty());
}
