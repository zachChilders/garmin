//! Runs the built tool against the stock fixture. Skips when
//! `GCD_FIXTURES_DIR` is unset, so CI passes without Garmin files.

use std::path::PathBuf;
use std::process::Command;

fn fixtures() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("GCD_FIXTURES_DIR")?);
    if dir.join("Forerunner245_1370.gcd").exists() {
        Some(dir)
    } else {
        eprintln!("skipped: Forerunner245_1370.gcd not found in GCD_FIXTURES_DIR");
        None
    }
}

fn run(dir: &PathBuf, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fr245-re"))
        .env("GCD_FIXTURES_DIR", dir)
        .args(args)
        .output()
        .expect("run fr245-re");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn vectors_show_the_loader_sp_and_reset() {
    let Some(dir) = fixtures() else { return };
    let (ok, stdout) = run(
        &dir,
        &["--region", "0x0505", "--base", "0x1ffc0000", "vectors"],
    );
    assert!(ok);
    assert!(stdout.contains("0x1ffeb080"), "{stdout}");
    assert!(stdout.contains("0x1ffc01f1"), "{stdout}");
    assert!(stdout.contains("entry (reset & !1) = 0x1ffc01f0, inside the image"));
}

#[test]
fn pools_group_loads_by_range_with_referencing_addresses() {
    let Some(dir) = fixtures() else { return };
    let (ok, stdout) = run(
        &dir,
        &[
            "--region",
            "0x0505",
            "--base",
            "0x1ffc0000",
            "pools",
            "--cap",
            "5",
            "--sites",
            "2",
        ],
    );
    assert!(ok);
    assert!(stdout.contains("== peripheral space"), "{stdout}");
    assert!(stdout.contains(" sites: 0x"), "{stdout}");
}

#[test]
fn strings_print_with_addresses() {
    let Some(dir) = fixtures() else { return };
    let (ok, stdout) = run(
        &dir,
        &["--region", "0x0505", "--base", "0x1ffc0000", "strings"],
    );
    assert!(ok);
    assert!(stdout.contains("0x1ffc907a: Forerunner 245"), "{stdout}");
}

#[test]
fn isa_scan_of_the_loader_is_single_precision_only() {
    // Pins the evidence behind docs/re/cpu-target.md: the loader has FPv4-SP
    // arithmetic, no double precision, no FPv5 additions, no ARMv8-M instructions.
    let Some(dir) = fixtures() else { return };
    let (ok, stdout) = run(&dir, &["--region", "0x0505", "--base", "0x1ffc0000", "isa"]);
    assert!(ok);
    assert!(
        stdout.contains("FPv4-SP single-precision arithmetic (.f32): 31"),
        "{stdout}"
    );
    assert!(
        stdout.contains("FPv5-DP double-precision arithmetic (.f64): 0"),
        "{stdout}"
    );
    assert!(
        stdout.contains("FPv5 additions (VSEL, VMAXNM, VRINT, VCVT rounding): 0"),
        "{stdout}"
    );
    assert!(
        stdout.contains("ARMv8-M only (TrustZone, LDA/STL): 0"),
        "{stdout}"
    );
}

#[test]
fn missing_region_is_an_error() {
    let Some(dir) = fixtures() else { return };
    let (ok, _) = run(
        &dir,
        &["--region", "0x0eee", "--base", "0x1ffc0000", "vectors"],
    );
    assert!(!ok);
}
