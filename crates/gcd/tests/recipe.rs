#![cfg(feature = "std")]

mod common;

use std::fs;
use std::path::PathBuf;

use gcd::recipe;

/// A fresh scratch directory under the system temp dir, removed by the caller.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gcd-recipe-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Dumps a stock file, writes the recipe and binaries to disk, compiles the
/// recipe from disk, and checks the result is the original file.
fn dump_and_compile_gives_original(file_name: &str) {
    let Some(bytes) = common::fixture(file_name) else {
        return;
    };
    let source = gcd::parse(&bytes).unwrap();

    let dir = scratch(file_name);
    let base = dir.join("stock");
    let dumped = recipe::dump(&source, base.to_str().unwrap(), file_name).unwrap();
    for (path, data) in &dumped.files {
        fs::write(path, data).unwrap();
    }
    let rcp = dir.join("stock.rcp");
    fs::write(&rcp, &dumped.recipe).unwrap();

    let rebuilt = recipe::compile_file(&rcp).unwrap();
    assert!(
        rebuilt.to_bytes() == bytes,
        "{file_name} did not round-trip"
    );

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn fr245_1370_dump_and_compile_gives_the_original_bytes() {
    dump_and_compile_gives_original("Forerunner245_1370.gcd");
}

/// The SensorHub and ANT/BLE files have 0x0401 regions whose first record is
/// 0xff40 bytes, not 0xff00 as the spec's compile splits them. So they do not
/// rebuild byte for byte. This checks the part that does survive: every
/// descriptor and every region payload.
fn dump_and_compile_keeps_descriptors_and_payloads(file_name: &str) {
    let Some(bytes) = common::fixture(file_name) else {
        return;
    };
    let source = gcd::parse(&bytes).unwrap();
    let dumped = recipe::dump(&source, "/base/stock", file_name).unwrap();
    let rebuilt = recipe::compile(&dumped.recipe, |p| {
        dumped
            .files
            .iter()
            .find(|(name, _)| name == p)
            .map(|(_, data)| data.clone())
            .ok_or_else(|| std::io::Error::other("missing"))
    })
    .unwrap();

    let before = gcd::descriptor::binaries(&source).unwrap();
    let after = gcd::descriptor::binaries(&rebuilt).unwrap();
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(a.descriptor(), b.descriptor());
        assert_eq!(a.payload(), b.payload());
    }
}

#[test]
fn fr245_sensor_hub_dump_and_compile_keeps_descriptors_and_payloads() {
    dump_and_compile_keeps_descriptors_and_payloads("Forerunner245_SensorHub_1804.gcd");
}

#[test]
fn fr245_antble_dump_and_compile_keeps_descriptors_and_payloads() {
    dump_and_compile_keeps_descriptors_and_payloads("Forerunner245_ANTBLE_615.gcd");
}

#[test]
fn fr245_1370_recipe_has_one_header_and_two_binary_groups() {
    let Some(bytes) = common::fixture("Forerunner245_1370.gcd") else {
        return;
    };
    let source = gcd::parse(&bytes).unwrap();
    let dumped = recipe::dump(&source, "/base/stock", "Forerunner245_1370.gcd").unwrap();

    assert!(dumped
        .recipe
        .starts_with("[GCD_DUMP]\ndump_by = grmn-gcd\ndump_ver = 1\n"));
    assert_eq!(dumped.recipe.matches("from_file = ").count(), 2);
    let sizes: Vec<usize> = dumped.files.iter().map(|(_, d)| d.len()).collect();
    assert_eq!(sizes, [37120, 5_079_040]);
}
