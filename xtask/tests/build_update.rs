//! `build-update` end to end, with a synthetic firmware ELF (no Garmin data
//! and no cargo build). Needs `GCD_FIXTURES_DIR` for the template; the
//! refusal check does not.

use std::path::{Path, PathBuf};
use std::process::Command;

use gcd::descriptor::binaries;
use gcd::{parse, Checksum, SIGNATURE};

const GATE: &str = "FR245_I_UNDERSTAND";

/// A little-endian ELF32 with one PT_LOAD of `payload` at physical `0x3000`, the
/// 0x02bd image base (C1).
fn elf32(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0x7f, b'E', b'L', b'F', 1, 1, 1, 0]);
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&2u16.to_le_bytes()); // e_type
    out.extend_from_slice(&40u16.to_le_bytes()); // e_machine: ARM
    out.extend_from_slice(&1u32.to_le_bytes()); // e_version
    out.extend_from_slice(&0u32.to_le_bytes()); // e_entry
    out.extend_from_slice(&52u32.to_le_bytes()); // e_phoff
    out.extend_from_slice(&0u32.to_le_bytes()); // e_shoff
    out.extend_from_slice(&0u32.to_le_bytes()); // e_flags
    out.extend_from_slice(&52u16.to_le_bytes()); // e_ehsize
    out.extend_from_slice(&32u16.to_le_bytes()); // e_phentsize
    out.extend_from_slice(&1u16.to_le_bytes()); // e_phnum
    out.extend_from_slice(&40u16.to_le_bytes()); // e_shentsize
    out.extend_from_slice(&0u16.to_le_bytes()); // e_shnum
    out.extend_from_slice(&0u16.to_le_bytes()); // e_shstrndx
    let len = payload.len() as u32;
    out.extend_from_slice(&1u32.to_le_bytes()); // p_type: PT_LOAD
    out.extend_from_slice(&84u32.to_le_bytes()); // p_offset
    out.extend_from_slice(&0x2000_0000u32.to_le_bytes()); // p_vaddr
    out.extend_from_slice(&0x3000u32.to_le_bytes()); // p_paddr: the image base, 0x3000
    out.extend_from_slice(&len.to_le_bytes()); // p_filesz
    out.extend_from_slice(&len.to_le_bytes()); // p_memsz
    out.extend_from_slice(&5u32.to_le_bytes()); // p_flags
    out.extend_from_slice(&4u32.to_le_bytes()); // p_align
    out.extend_from_slice(payload);
    out
}

/// Every type-1 fixer makes the running sum 0 mod 256.
fn checksums_valid(bytes: &[u8]) -> bool {
    let mut sum = Checksum::new();
    sum.add(&SIGNATURE);
    let mut pos = SIGNATURE.len();
    loop {
        let kind = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
        let len = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        if kind == 0xffff && len == 0 {
            return true;
        }
        let payload = &bytes[pos + 4..pos + 4 + len];
        sum.add(&kind.to_le_bytes());
        sum.add(&(len as u16).to_le_bytes());
        sum.add(payload);
        if kind == 0x0001 && !sum.is_valid() {
            return false;
        }
        pos += 4 + len;
    }
}

/// A scratch directory under the workspace `target/`, the only place
/// `build-update` may write.
fn scratch(name: &str) -> PathBuf {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("target");
    let dir = target
        .join("xtask-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Absolute and without `..`, as the output check requires.
    std::fs::canonicalize(&dir).unwrap()
}

fn run(args: &[&str], gate: Option<&str>, fixtures: Option<&Path>) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
    cmd.arg("build-update").args(args).env_remove(GATE);
    if let Some(value) = gate {
        cmd.env(GATE, value);
    }
    if let Some(dir) = fixtures {
        cmd.env("GCD_FIXTURES_DIR", dir);
    }
    cmd.output().expect("run xtask")
}

#[test]
fn refuses_to_run_without_the_gate() {
    let dir = scratch("refuse");
    let elf = dir.join("fw.elf");
    std::fs::write(&elf, elf32(&[1, 2, 3, 4])).unwrap();
    let out = dir.join("GUPDATE.GCD");

    let result = run(
        &[
            "--elf",
            elf.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
        None,
        None,
    );
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains(GATE), "{stderr}");
    assert!(
        stderr.contains("WARNING"),
        "warning must print before the refusal: {stderr}"
    );
    assert!(!out.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn packs_the_firmware_into_a_valid_update() {
    let Some(fixtures) = std::env::var_os("GCD_FIXTURES_DIR").map(PathBuf::from) else {
        eprintln!("skipped: GCD_FIXTURES_DIR is unset");
        return;
    };
    let dir = scratch("pack");
    let payload: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
    let elf = dir.join("fw.elf");
    std::fs::write(&elf, elf32(&payload)).unwrap();
    let out = dir.join("GUPDATE.GCD");

    let result = run(
        &[
            "--elf",
            elf.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
        Some("1"),
        Some(&fixtures),
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert!(stderr.contains("WARNING"), "{stderr}");
    assert!(stderr.contains("must NOT be flashed"), "{stderr}");
    assert!(
        !stderr.contains("FCF:"),
        "the app image is not FCF-checked: {stderr}"
    );

    let bytes = std::fs::read(&out).unwrap();
    assert!(checksums_valid(&bytes));
    let file = parse(&bytes).unwrap();
    let main = binaries(&file)
        .unwrap()
        .into_iter()
        .find(|b| b.descriptor().block_type() == Some(0x02bd))
        .expect("0x02bd region");
    assert_eq!(main.descriptor().hw_id(), Some(0x0c04));
    assert_eq!(main.descriptor().binary_len(), Some(payload.len() as u32));
    assert_eq!(main.payload(), payload);

    let _ = std::fs::remove_dir_all(&dir);
}

/// The app image starts at 0x3000, so its byte at image offset 0x40C is physical
/// 0x340C, which is code. It must not be treated as FSEC. An FSEC-looking value
/// there (0xFC would secure the chip) must still pack, because the FCF is not in
/// this image.
#[test]
fn an_app_image_is_not_fcf_checked() {
    let Some(fixtures) = std::env::var_os("GCD_FIXTURES_DIR").map(PathBuf::from) else {
        eprintln!("skipped: GCD_FIXTURES_DIR is unset");
        return;
    };
    let dir = scratch("app-not-fcf");
    let mut payload: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
    payload[0x40C] = 0xFC;
    let elf = dir.join("fw.elf");
    std::fs::write(&elf, elf32(&payload)).unwrap();
    let out = dir.join("GUPDATE.GCD");

    let result = run(
        &[
            "--elf",
            elf.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
        Some("1"),
        Some(&fixtures),
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert!(!stderr.contains("refusing"), "{stderr}");
    assert!(out.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

/// The real `fw` ELF must be accepted. It carries no FCF, so the guard prints
/// nothing about FSEC. Uses the `fw` ELF that `cargo build -p fw --release --target
/// thumbv7em-none-eabihf` leaves in `target/`. Skips if that file is absent.
#[test]
fn the_fw_image_is_accepted_without_an_fcf() {
    let Some(fixtures) = std::env::var_os("GCD_FIXTURES_DIR").map(PathBuf::from) else {
        eprintln!("skipped: GCD_FIXTURES_DIR is unset");
        return;
    };
    let elf = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/thumbv7em-none-eabihf/release/fw");
    if !elf.exists() {
        eprintln!("skipped: {} is not built", elf.display());
        return;
    }
    let dir = scratch("fw-fcf");
    let out = dir.join("GUPDATE.GCD");

    let result = run(
        &[
            "--elf",
            elf.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
        Some("1"),
        Some(&fixtures),
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert!(!stderr.contains("FCF:"), "{stderr}");

    let _ = std::fs::remove_dir_all(&dir);
}
