use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::str::contains;
use tempfile::TempDir;

/// A recipe with one copyright-free generic record and one checksum fixer.
const RECIPE: &str = "[GCD_DUMP]\ndump_by = grmn-gcd\ndump_ver = 1\noriginal_filename = test\n\n\
    [BLOCK_0]\ntype = 0x0003\nvalue = 41 42\n\
    [BLOCK_1]\ntype = 0x0001\n";

fn gcd() -> Command {
    Command::cargo_bin("gcd").unwrap()
}

/// Writes `RECIPE` into `dir`, compiles it to `good.gcd`, and returns that path.
fn compiled_good(dir: &Path) -> PathBuf {
    let rcp = dir.join("test.rcp");
    fs::write(&rcp, RECIPE).unwrap();
    let out = dir.join("good.gcd");
    gcd().arg("compile").arg(&rcp).arg(&out).assert().success();
    out
}

/// Fixture path, or `None` when `GCD_FIXTURES_DIR` is unset or the file is missing.
fn fixture(name: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("GCD_FIXTURES_DIR")?;
    let path = PathBuf::from(dir).join(name);
    if path.exists() {
        Some(path)
    } else {
        eprintln!("skipped: {} not found", path.display());
        None
    }
}

#[test]
fn help_lists_every_subcommand() {
    gcd()
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("struct"))
        .stdout(contains("validate"))
        .stdout(contains("dump"))
        .stdout(contains("compile"));
}

#[test]
fn compile_builds_a_file_with_a_valid_fixer() {
    let dir = TempDir::new().unwrap();
    let out = compiled_good(dir.path());
    let bytes = fs::read(&out).unwrap();
    assert_eq!(&bytes[..8], b"GARMINd\0");
    gcd().arg("validate").arg(&out).assert().success();
}

#[test]
fn validate_fails_on_a_one_byte_modified_copy() {
    let dir = TempDir::new().unwrap();
    let good = compiled_good(dir.path());
    let mut bytes = fs::read(&good).unwrap();
    // Layout: 8-byte signature, type 3 (6 bytes), type 1 (4-byte header + fixer),
    // end record (4 bytes). The fixer is 5 bytes from the end.
    let fixer = bytes.len() - 5;
    bytes[fixer] = bytes[fixer].wrapping_add(1);
    let bad = dir.path().join("bad.gcd");
    fs::write(&bad, &bytes).unwrap();
    gcd()
        .arg("validate")
        .arg(&bad)
        .assert()
        .code(1)
        .stdout(contains("INVALID"));
}

#[test]
fn validate_rejects_a_file_that_is_not_gcd() {
    let dir = TempDir::new().unwrap();
    let junk = dir.path().join("junk.gcd");
    fs::write(&junk, b"not a gcd file").unwrap();
    gcd()
        .arg("validate")
        .arg(&junk)
        .assert()
        .code(2)
        .stderr(contains("gcd:"));
}

#[test]
fn struct_prints_records_and_collapses_runs() {
    let dir = TempDir::new().unwrap();
    let good = compiled_good(dir.path());
    gcd()
        .arg("struct")
        .arg(&good)
        .assert()
        .success()
        .stdout(contains("#000: type 0x0003 at 0x8, 2 bytes"))
        .stdout(contains("type 0x0001"));
}

#[test]
fn missing_input_is_an_error_on_stderr() {
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("nope.gcd");
    for args in [
        vec!["struct", missing.to_str().unwrap()],
        vec!["validate", missing.to_str().unwrap()],
    ] {
        gcd()
            .args(&args)
            .assert()
            .code(2)
            .stderr(contains("nope.gcd"));
    }
}

#[test]
fn compile_reports_a_bad_recipe() {
    let dir = TempDir::new().unwrap();
    let rcp = dir.path().join("bad.rcp");
    fs::write(&rcp, "not a recipe\n").unwrap();
    gcd()
        .arg("compile")
        .arg(&rcp)
        .arg(dir.path().join("out.gcd"))
        .assert()
        .code(2)
        .stderr(contains("bad.rcp"));
}

#[test]
fn fixture_1370_dump_then_compile_gives_the_original_bytes() {
    let Some(stock) = fixture("Forerunner245_1370.gcd") else {
        return;
    };
    let dir = TempDir::new().unwrap();
    gcd().arg("validate").arg(&stock).assert().success();

    let base = dir.path().join("stock");
    gcd().arg("dump").arg(&stock).arg(&base).assert().success();
    let rcp = dir.path().join("stock.rcp");
    let rebuilt = dir.path().join("rebuilt.gcd");
    gcd()
        .arg("compile")
        .arg(&rcp)
        .arg(&rebuilt)
        .assert()
        .success();

    assert_eq!(fs::read(&rebuilt).unwrap(), fs::read(&stock).unwrap());
    gcd().arg("validate").arg(&rebuilt).assert().success();
}

#[test]
fn fixture_antble_struct_shows_the_component_sku() {
    let Some(antble) = fixture("Forerunner245_ANTBLE_615.gcd") else {
        return;
    };
    gcd()
        .arg("struct")
        .arg(&antble)
        .assert()
        .success()
        .stdout(contains("SKU 006-B3204-00"))
        .stdout(contains("version 615"));
}
