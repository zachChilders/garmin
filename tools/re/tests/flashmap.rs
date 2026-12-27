//! Consistency checks between `crates/fw/memory.x` and the stock main image.
//! UNVERIFIED ON HARDWARE: these compare files, not a device.
//!
//! The fixture check skips when `GCD_FIXTURES_DIR` is unset, so CI passes
//! without Garmin files. The RAM check reads only the repo.

use std::fs;
use std::path::PathBuf;

const STOCK_SP: u32 = 0x2001_B330;
const MAIN_BLOCK: u16 = 0x02BD;

fn memory_x() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/fw/memory.x");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `ORIGIN` and `LENGTH` of the named region in a `memory.x` file.
fn region(text: &str, name: &str) -> (u32, u32) {
    let line = text
        .lines()
        .find(|l| l.trim_start().starts_with(name) && l.contains("ORIGIN"))
        .unwrap_or_else(|| panic!("no {name} region in memory.x"));
    let field = |key: &str| -> u32 {
        let rest = line.split(key).nth(1).expect("field present");
        let value = rest
            .trim_start_matches([' ', '='])
            .split([',', ')', ' ', '\t', '\n'])
            .next()
            .expect("value present");
        let hex = value.strip_prefix("0x").expect("hex value");
        u32::from_str_radix(hex, 16).expect("hex digits")
    };
    (field("ORIGIN"), field("LENGTH"))
}

#[test]
fn ram_window_ends_at_the_stock_stack_pointer() {
    let (origin, length) = region(&memory_x(), "RAM");
    assert_eq!(
        origin.checked_add(length),
        Some(STOCK_SP),
        "memory.x RAM must end at the stock SP {STOCK_SP:#x}"
    );
}

/// The 0x02bd image is linked at 0x3000 (C1, #43). The ORIGIN must say so.
#[test]
fn flash_origin_is_the_0x02bd_base() {
    let (origin, _) = region(&memory_x(), "FLASH");
    assert_eq!(
        origin, 0x3000,
        "memory.x FLASH ORIGIN must be the 0x02bd base"
    );
}

#[test]
fn flash_length_matches_the_stock_main_region() {
    let Some(dir) = std::env::var_os("GCD_FIXTURES_DIR") else {
        eprintln!("skipped: GCD_FIXTURES_DIR is unset");
        return;
    };
    let path = PathBuf::from(dir).join("Forerunner245_1370.gcd");
    if !path.exists() {
        eprintln!("skipped: {} not found", path.display());
        return;
    }
    let bytes = fs::read(&path).expect("read fixture");
    let gcd = gcd::parse(&bytes).expect("fixture parses");
    let main = gcd::descriptor::binaries(&gcd)
        .expect("descriptors decode")
        .into_iter()
        .find(|b| b.descriptor().block_type() == Some(MAIN_BLOCK))
        .expect("main image region present");
    let stock_len = main.descriptor().binary_len().expect("binary_len present");
    let (_, flash_len) = region(&memory_x(), "FLASH");
    assert_eq!(
        flash_len, stock_len,
        "memory.x FLASH length must match the stock 0x02bd region"
    );
}
