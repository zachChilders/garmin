//! Puts `memory.x` where the linker can find it, and passes the cortex-m-rt
//! linker script, but only when building for the watch (`target_os = "none"`).
//!
//! This replaces a crate-local `.cargo/config.toml`, which is not used here
//! because agents may not write that file. Callers pass `--target` explicitly.

use std::env;
use std::fs;
use std::path::PathBuf;

/// The Kinetis flash configuration field (FCF, `0x400`-`0x40F`), placed between
/// the vector table and `.text` (`memory.x` moves `.text` to `0x410`).
///
/// The bytes are in the linker script, not in a Rust static, so that every
/// binary in this crate gets them. A static has to be repeated in each binary,
/// and one that lacks it leaves FSEC as `0x00` or `0xFF`, which both mean
/// "secured". The assertions fail the build if the field is missing or moves.
///
/// Everything is `0xFF` (backdoor key, FPROT, FOPT, FEPROT, FDPROT) except FSEC
/// at `0x40C`, which is `0xFE`: SEC unsecured, mass erase enabled. UNVERIFIED ON
/// HARDWARE: the layout and bit meanings are a Kinetis hypothesis (see C-S1).
/// `xtask build-update` refuses an image whose FSEC would secure the chip or
/// disable mass erase.
const FCF_LINK_SCRIPT: &str = "SECTIONS
{
  .fcf 0x00000400 :
  {
    LONG(0xFFFFFFFF); /* backdoor key, 0x400-0x407 */
    LONG(0xFFFFFFFF);
    LONG(0xFFFFFFFF); /* FPROT, 0x408-0x40B */
    BYTE(0xFE);       /* FSEC, 0x40C: unsecured, mass erase enabled */
    BYTE(0xFF);       /* FOPT, 0x40D */
    BYTE(0xFF);       /* FEPROT, 0x40E */
    BYTE(0xFF);       /* FDPROT, 0x40F */
  } > FLASH
} INSERT BEFORE .text;

ASSERT(ADDR(.fcf) == 0x400 && SIZEOF(.fcf) == 16, \"the FCF must fill 0x400-0x40F\");
ASSERT(ADDR(.text) >= 0x410, \".text overlaps the FCF\");
";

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
    fs::write(out.join("fcf.x"), FCF_LINK_SCRIPT).expect("write fcf.x");
    println!("cargo:rustc-link-arg-bins=-Tfcf.x");
    println!("cargo:rustc-link-arg-bins=--nmagic");
    if env::var_os("CARGO_FEATURE_LOGGING").is_some() {
        // defmt's linker script places the log sections.
        println!("cargo:rustc-link-arg-bins=-Tdefmt.x");
        // Without DEFMT_LOG, defmt compiles out everything below `error`, so the
        // bring-up banner and heartbeat would never appear. A caller's value wins.
        println!("cargo:rerun-if-env-changed=DEFMT_LOG");
        if env::var_os("DEFMT_LOG").is_none() {
            println!("cargo:rustc-env=DEFMT_LOG=info");
        }
    }
}
