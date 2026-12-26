//! Shared helpers for integration tests.

use std::path::PathBuf;

/// Reads a stock Garmin file named `name` from `$GCD_FIXTURES_DIR`.
///
/// Returns `None` when the variable is unset or the file is missing. In that
/// case the calling test should return early; the helper prints "skipped" so
/// the skip shows up in test output. Stock files are never committed.
pub fn fixture(name: &str) -> Option<Vec<u8>> {
    let Some(dir) = std::env::var_os("GCD_FIXTURES_DIR") else {
        eprintln!("skipped: GCD_FIXTURES_DIR is unset");
        return None;
    };
    let path = PathBuf::from(dir).join(name);
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(err) => {
            eprintln!("skipped: cannot read {}: {err}", path.display());
            None
        }
    }
}
