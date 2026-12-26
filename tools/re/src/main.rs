//! Analysis helper for region 0x0505 (the loader image) of the stock
//! `Forerunner245_1370.gcd`.
//!
//! Reads `$GCD_FIXTURES_DIR/Forerunner245_1370.gcd` and prints structural
//! facts about the image: the vector table, literal-pool targets grouped by
//! memory range, `msr msp` and `bx` sites, peripheral loads followed by a
//! store, and printable strings with their addresses.
//!
//! The output is for analysts and may contain firmware-derived strings. Do not
//! commit it. Write only short excerpts into `docs/re/`.
//!
//! The "flash write" and "jump to application" lists are heuristics that
//! point at code to read by hand. They are not proof of behaviour.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use capstone::prelude::*;
use gcd::descriptor;

/// Stock file that holds the loader region.
const FIXTURE: &str = "Forerunner245_1370.gcd";
/// Block type of the loader image.
const LOADER_BLOCK: u16 = 0x0505;
/// Address the loader image is linked to.
const LOAD_BASE: u32 = 0x1ffc_0000;
/// Number of vector-table words to print.
const VECTOR_WORDS: usize = 16;
/// Shortest printable run reported as a string.
const MIN_STRING: usize = 6;
/// Instructions after a peripheral load that are searched for a store.
const STORE_WINDOW: usize = 12;
/// Instructions after `msr msp` that are searched for a `bx`.
const JUMP_WINDOW: usize = 16;
/// Cap on printed lines per list, so the output stays readable.
const LIST_CAP: usize = 40;

/// The region as loaded at `base`.
pub struct Image {
    pub base: u32,
    pub bytes: Vec<u8>,
}

impl Image {
    /// The little-endian word at `addr`, if it lies fully inside the image.
    pub fn word(&self, addr: u32) -> Option<u32> {
        let off = addr.checked_sub(self.base)? as usize;
        let end = off.checked_add(4)?;
        let raw: [u8; 4] = self.bytes.get(off..end)?.try_into().ok()?;
        Some(u32::from_le_bytes(raw))
    }

    /// One past the last address of the image.
    pub fn end(&self) -> u32 {
        self.base.wrapping_add(self.bytes.len() as u32)
    }
}

/// Memory range of `addr` on a generic ARMv7-M map. The loader itself sits in
/// the code-space range, which this chip uses as RAM.
pub fn range_name(addr: u32) -> &'static str {
    match addr {
        0x0000_0000..=0x1fff_ffff => "code space 0x00000000-0x1fffffff",
        0x2000_0000..=0x3fff_ffff => "SRAM space 0x20000000-0x3fffffff",
        0x4000_0000..=0x5fff_ffff => "peripheral space 0x40000000-0x5fffffff",
        0x6000_0000..=0x9fff_ffff => "external RAM space 0x60000000-0x9fffffff",
        0xa000_0000..=0xdfff_ffff => "external device space 0xa0000000-0xdfffffff",
        0xe000_0000..=0xffff_ffff => "system space 0xe0000000-0xffffffff",
    }
}

/// For `ldr Rt, [pc, #imm]` (literal load) at `addr`, the literal's address.
/// `op_str` is capstone's operand text, for example `r0, [pc, #0x1c]`.
pub fn literal_target(addr: u32, mnemonic: &str, op_str: &str) -> Option<u32> {
    if !mnemonic.starts_with("ldr") {
        return None;
    }
    let start = op_str.find("[pc")?;
    let rest = &op_str[start + 3..];
    let imm_text = rest.split('#').nth(1)?.trim_end_matches(']').trim();
    let (negative, digits) = match imm_text.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, imm_text),
    };
    let disp = match digits.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<i64>().ok()?,
    };
    let disp = if negative { -disp } else { disp };
    // Thumb PC reads as the instruction address plus 4, aligned down to 4.
    let pc = i64::from((addr.wrapping_add(4)) & !3);
    u32::try_from(pc.checked_add(disp)?).ok()
}

/// Length of the longest run of consecutive lowercase ASCII letters in `bytes`.
fn longest_lowercase_run(bytes: &[u8]) -> usize {
    let (mut best, mut current) = (0, 0);
    for b in bytes {
        current = if b.is_ascii_lowercase() {
            current + 1
        } else {
            0
        };
        best = best.max(current);
    }
    best
}

/// Printable ASCII runs of at least `min` bytes that contain a run of four or
/// more lowercase letters: `(address, text)`. The test drops most runs that
/// are really Thumb code, but it is still noisy; read hits by hand.
pub fn strings(image: &Image, min: usize) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, &b) in image.bytes.iter().chain(std::iter::once(&0u8)).enumerate() {
        let printable = (0x20..0x7f).contains(&b);
        match (printable, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let run = &image.bytes[s..i];
                if run.len() >= min && longest_lowercase_run(run) >= 4 {
                    let text = String::from_utf8_lossy(run).into_owned();
                    out.push((image.base + s as u32, text));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// One disassembled instruction, reduced to what the analysis needs.
struct Insn {
    addr: u32,
    mnemonic: String,
    op_str: String,
}

/// Disassembles the image in Thumb mode. Undecodable halfwords are skipped.
fn disassemble(image: &Image) -> Result<Vec<Insn>, String> {
    let cs = Capstone::new()
        .arm()
        .mode(capstone::arch::arm::ArchMode::Thumb)
        .build()
        .map_err(|e| format!("capstone: {e}"))?;
    let mut out = Vec::new();
    let mut off = 0usize;
    while off < image.bytes.len() {
        let addr = image.base + off as u32;
        let decoded = cs
            .disasm_count(&image.bytes[off..], u64::from(addr), 1)
            .ok()
            .and_then(|list| {
                list.iter().next().map(|i| {
                    (
                        i.bytes().len(),
                        i.mnemonic().unwrap_or("").to_string(),
                        i.op_str().unwrap_or("").to_string(),
                    )
                })
            });
        match decoded {
            Some((size, mnemonic, op_str)) => {
                out.push(Insn {
                    addr,
                    mnemonic,
                    op_str,
                });
                off += size;
            }
            None => off += 2,
        }
    }
    Ok(out)
}

/// Loads the loader region from the stock fixture directory.
pub fn load_region(fixtures_dir: &std::path::Path) -> Result<Image, String> {
    let path = fixtures_dir.join(FIXTURE);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let gcd = gcd::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let binaries = descriptor::binaries(&gcd).map_err(|e| format!("{}: {e}", path.display()))?;
    let region = binaries
        .iter()
        .find(|b| b.descriptor().block_type() == Some(LOADER_BLOCK))
        .ok_or_else(|| format!("{}: no 0x{LOADER_BLOCK:04x} region", path.display()))?;
    let payload = region.payload();
    if let Some(len) = region.descriptor().binary_len() {
        if len as usize != payload.len() {
            return Err(format!(
                "region length {} does not match descriptor {len}",
                payload.len()
            ));
        }
    }
    Ok(Image {
        base: LOAD_BASE,
        bytes: payload,
    })
}

fn print_vectors(image: &Image) -> Option<u32> {
    println!("== Vector table (first {VECTOR_WORDS} words) ==");
    let mut reset = None;
    for i in 0..VECTOR_WORDS {
        let addr = image.base + 4 * i as u32;
        let Some(w) = image.word(addr) else { break };
        let note = match i {
            0 => "initial SP".to_string(),
            1 => "reset handler".to_string(),
            _ => String::new(),
        };
        let thumb = if i > 0 && w & 1 == 1 { " (Thumb)" } else { "" };
        println!("  [{i:02}] 0x{w:08x} {}{thumb} {note}", range_name(w));
        if i == 1 {
            reset = Some(w & !1);
        }
    }
    reset
}

/// Each literal load as `(site, literal address, loaded value)`. The value is
/// the address the code uses, which is what matters for peripherals and
/// jumps. Loads whose literal lies outside the image are dropped.
fn literal_loads(image: &Image, insns: &[Insn]) -> Vec<(u32, u32, u32)> {
    insns
        .iter()
        .filter_map(|insn| {
            let at = literal_target(insn.addr, &insn.mnemonic, &insn.op_str)?;
            let value = image.word(at)?;
            Some((insn.addr, at, value))
        })
        .collect()
}

/// Where a loaded value points: into this image, or a memory range.
fn value_range(image: &Image, value: u32) -> String {
    if value >= image.base && value < image.end() {
        "this image".to_string()
    } else {
        range_name(value).to_string()
    }
}

fn print_literals(image: &Image, loads: &[(u32, u32, u32)]) {
    println!("== Literal loads by loaded-value range ==");
    let mut by_range: BTreeMap<String, (usize, BTreeSet<u32>)> = BTreeMap::new();
    for &(_, _, value) in loads {
        let entry = by_range.entry(value_range(image, value)).or_default();
        entry.0 += 1;
        entry.1.insert(value);
    }
    for (range, (sites, values)) in &by_range {
        println!(
            "  {range}: {sites} load sites, {} distinct values",
            values.len()
        );
    }
}

fn print_peripherals(loads: &[(u32, u32, u32)]) {
    println!("== Peripheral addresses loaded (distinct, capped at {LIST_CAP}) ==");
    let mut seen: BTreeMap<u32, (u32, usize)> = BTreeMap::new();
    for &(site, _, value) in loads {
        if (0x4000_0000..=0x5fff_ffff).contains(&value) {
            let entry = seen.entry(value).or_insert((site, 0));
            entry.1 += 1;
        }
    }
    if seen.is_empty() {
        println!("  none");
    }
    for (value, (first_site, count)) in seen.iter().take(LIST_CAP) {
        println!("  0x{value:08x}: {count} sites, first loaded at 0x{first_site:08x}");
    }
    if seen.len() > LIST_CAP {
        println!("  ... {} more", seen.len() - LIST_CAP);
    }
}

fn print_jump_candidates(insns: &[Insn]) {
    println!("== Stack-pointer resets and jumps (msr msp / bx / blx) ==");
    let msr_total = insns.iter().filter(|i| i.mnemonic == "msr").count();
    let bx_total = insns
        .iter()
        .filter(|i| i.mnemonic == "bx" || i.mnemonic == "blx")
        .count();
    let bx_non_lr = insns
        .iter()
        .filter(|i| (i.mnemonic == "bx" || i.mnemonic == "blx") && i.op_str != "lr")
        .count();
    println!("  msr instructions: {msr_total}; bx/blx: {bx_total} ({bx_non_lr} not via lr)");
    let mut shown = 0;
    for (i, insn) in insns.iter().enumerate() {
        if insn.mnemonic == "msr" && insn.op_str.starts_with("msp") {
            println!("  msr at 0x{:08x}: {}", insn.addr, insn.op_str);
            let window = &insns[i + 1..insns.len().min(i + 1 + JUMP_WINDOW)];
            for next in window {
                if next.mnemonic == "bx" || next.mnemonic == "blx" {
                    println!(
                        "    then {} at 0x{:08x}: {}",
                        next.mnemonic, next.addr, next.op_str
                    );
                    break;
                }
            }
            shown += 1;
        }
    }
    if shown == 0 {
        println!("  none found");
    }
}

/// `bx`/`blx` through a register whose nearest writer is a literal load of a
/// code-space address outside this image. These are candidate jumps out of
/// the loader, for example into the main application (heuristic).
fn print_app_jumps(image: &Image, insns: &[Insn]) {
    println!(
        "== bx/blx via a register loaded from a literal, target outside this image (heuristic) =="
    );
    let mut shown = 0;
    let mut total = 0;
    let (mut branches, mut with_writer, mut with_literal) = (0, 0, 0);
    for (i, insn) in insns.iter().enumerate() {
        if !(insn.mnemonic == "bx" || insn.mnemonic == "blx") || insn.op_str == "lr" {
            continue;
        }
        branches += 1;
        let reg = insn.op_str.trim();
        let back = i.saturating_sub(JUMP_WINDOW);
        let writer = insns[back..i]
            .iter()
            .rev()
            .find(|p| p.op_str.split(',').next().map(str::trim) == Some(reg));
        let Some(writer) = writer else { continue };
        with_writer += 1;
        let Some(at) = literal_target(writer.addr, &writer.mnemonic, &writer.op_str) else {
            continue;
        };
        with_literal += 1;
        let Some(value) = image.word(at) else {
            continue;
        };
        let outside = !(value >= image.base && value < image.end());
        if outside && value <= 0x1fff_ffff {
            total += 1;
            if shown < LIST_CAP {
                println!(
                    "  {} at 0x{:08x} ({reg}) <- literal at 0x{:08x} = 0x{value:08x}",
                    insn.mnemonic, insn.addr, writer.addr
                );
            }
            shown += 1;
        }
    }
    println!(
        "  {branches} bx/blx via non-lr registers; {with_writer} with a writer in {JUMP_WINDOW} insns; {with_literal} of those a literal load"
    );
    println!("  {total} candidates");
}

fn print_flash_candidates(image: &Image, insns: &[Insn]) {
    println!("== Peripheral load followed by a store within {STORE_WINDOW} insns (heuristic) ==");
    let mut shown = 0;
    for (i, insn) in insns.iter().enumerate() {
        let Some(at) = literal_target(insn.addr, &insn.mnemonic, &insn.op_str) else {
            continue;
        };
        let Some(t) = image.word(at) else { continue };
        if !(0x4000_0000..=0x5fff_ffff).contains(&t) {
            continue;
        }
        let window = &insns[i + 1..insns.len().min(i + 1 + STORE_WINDOW)];
        if let Some(store) = window.iter().find(|n| n.mnemonic.starts_with("str")) {
            if shown < LIST_CAP {
                println!(
                    "  load 0x{:08x} -> 0x{t:08x}; store at 0x{:08x}: {} {}",
                    insn.addr, store.addr, store.mnemonic, store.op_str
                );
            }
            shown += 1;
        }
    }
    println!("  {shown} candidates");
}

fn print_strings(image: &Image) {
    let all = strings(image, MIN_STRING);
    println!(
        "== Strings of {MIN_STRING}+ printable bytes ({} total, first {LIST_CAP}) ==",
        all.len()
    );
    for (addr, text) in all.iter().take(LIST_CAP) {
        println!("  0x{addr:08x}: {text}");
    }
}

fn run(fixtures: &std::path::Path) -> Result<(), String> {
    let image = load_region(fixtures)?;
    println!(
        "region 0x{LOADER_BLOCK:04x}: {} bytes, 0x{:08x}..0x{:08x}",
        image.bytes.len(),
        image.base,
        image.end()
    );
    let reset = print_vectors(&image);
    match reset {
        Some(entry) if entry >= image.base && entry < image.end() => {
            println!("  entry (reset & !1) = 0x{entry:08x}, inside the image");
        }
        Some(entry) => println!("  entry (reset & !1) = 0x{entry:08x}, outside the image"),
        None => println!("  no reset vector in the image"),
    }
    let insns = disassemble(&image)?;
    println!(
        "disassembled {} instructions (Thumb, linear sweep)",
        insns.len()
    );
    let loads = literal_loads(&image, &insns);
    println!("{} literal loads resolved inside the image", loads.len());
    print_literals(&image, &loads);
    print_peripherals(&loads);
    print_jump_candidates(&insns);
    print_app_jumps(&image, &insns);
    print_flash_candidates(&image, &insns);
    print_strings(&image);
    Ok(())
}

fn main() -> ExitCode {
    let Some(dir) = std::env::var_os("GCD_FIXTURES_DIR") else {
        eprintln!("fr245-re: GCD_FIXTURES_DIR is not set");
        return ExitCode::from(2);
    };
    match run(std::path::Path::new(&dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("fr245-re: {message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_cover_the_map() {
        assert!(range_name(0x1ffc_0000).starts_with("code"));
        assert!(range_name(0x2000_0000).starts_with("SRAM"));
        assert!(range_name(0x4000_1000).starts_with("peripheral"));
        assert!(range_name(0xe000_e000).starts_with("system"));
    }

    #[test]
    fn literal_target_uses_aligned_pc() {
        // At 0x1ffc0010 the PC reads as 0x1ffc0014; plus 0x1c gives 0x1ffc0030.
        assert_eq!(
            literal_target(0x1ffc_0010, "ldr", "r0, [pc, #0x1c]"),
            Some(0x1ffc_0030)
        );
        // Unaligned address: PC is aligned down. 0x1ffc0012 + 4 = 0x1ffc0016 -> 0x1ffc0014.
        assert_eq!(
            literal_target(0x1ffc_0012, "ldr", "r1, [pc, #8]"),
            Some(0x1ffc_001c)
        );
        assert_eq!(
            literal_target(0x1ffc_0040, "ldr.w", "r2, [pc, #-0x10]"),
            Some(0x1ffc_0034)
        );
    }

    #[test]
    fn literal_target_ignores_other_instructions() {
        assert_eq!(literal_target(0x1000, "mov", "r0, #1"), None);
        assert_eq!(literal_target(0x1000, "ldr", "r0, [r1, #4]"), None);
    }

    #[test]
    fn word_reads_little_endian_inside_the_image() {
        let image = Image {
            base: 0x100,
            bytes: vec![1, 0, 0, 0x20, 0xaa],
        };
        assert_eq!(image.word(0x100), Some(0x2000_0001));
        // Bytes 1..5 are [0, 0, 0x20, 0xaa]: a full word, read little-endian.
        assert_eq!(image.word(0x101), Some(0xaa20_0000));
        // Bytes 2..6 run past the end of a 5-byte image.
        assert_eq!(image.word(0x102), None);
        assert_eq!(image.word(0x0ff), None);
    }

    #[test]
    fn strings_respect_the_minimum_length() {
        let image = Image {
            base: 0x1000,
            bytes: b"\x00abcdef\x00xy\x00hello!".to_vec(),
        };
        let found = strings(&image, 6);
        assert_eq!(
            found,
            vec![
                (0x1001, "abcdef".to_string()),
                (0x100b, "hello!".to_string())
            ]
        );
    }

    #[test]
    fn fixture_region_has_the_expected_vector_table() {
        let Some(dir) = std::env::var_os("GCD_FIXTURES_DIR") else {
            return;
        };
        let image = load_region(std::path::Path::new(&dir)).unwrap();
        assert_eq!(image.word(LOAD_BASE), Some(0x1ffe_b080));
        assert_eq!(image.word(LOAD_BASE + 4), Some(0x1ffc_01f1));
        assert_eq!(image.bytes.len(), 37_120);
    }
}
