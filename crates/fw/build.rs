//! Puts `memory.x` where the linker can find it, and passes the cortex-m-rt
//! linker script, but only when building for the watch (`target_os = "none"`).
//!
//! This replaces a crate-local `.cargo/config.toml`, which is not used here
//! because agents may not write that file. Callers pass `--target` explicitly.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("none") {
        return;
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    fs::copy("memory.x", out.join("memory.x")).expect("copy memory.x");
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rustc-link-arg-bins=--nmagic");
    if env::var_os("CARGO_FEATURE_LOGGING").is_some() {
        // defmt's linker script places the log sections.
        println!("cargo:rustc-link-arg-bins=-Tdefmt.x");
    }
}
