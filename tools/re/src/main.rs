//! Analysis helper for one region of the stock `Forerunner245_1370.gcd`.
//!
//! Reads `$GCD_FIXTURES_DIR/Forerunner245_1370.gcd`, takes the region whose
//! block type is `--region`, and treats it as loaded at `--base`.
//!
//! - `vectors`: the first words of the vector table, and the entry point.
//! - `pools`: literal-pool values grouped by memory range, with the addresses
//!   of the instructions that load each value (cross-references).
//! - `strings`: printable strings with their addresses.
//! - `stores`: stores to VTOR or a flash-controller block (see `flow`).
//! - `branches`: indirect branches and the instruction that set their register.
//! - `isa`: instruction-set and FPU classes, with mnemonic counts and samples.
//!
//! Output is addresses, counts and short text. It never prints raw firmware
//! bytes. Strings can still come from firmware, so do not commit the output.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use capstone::prelude::*;
use clap::{Parser, Subcommand};
use gcd::descriptor;

mod base;
mod cfg;
mod flow;
mod isa;

/// Stock file that holds the regions this tool reads.
const FIXTURE: &str = "Forerunner245_1370.gcd";

#[derive(Parser)]
#[command(name = "fr245-re", version, about)]
struct Cli {
    /// Block type of the region in the stock file, in hex (for example 0x0505).
    #[arg(long, global = true, value_parser = parse_hex)]
    region: Option<u32>,
    /// Address the region is linked at, in hex (for example 0x1ffc0000).
    #[arg(long, global = true, value_parser = parse_hex)]
    base: Option<u32>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the first vector-table words and the entry point.
    Vectors {
        /// How many words to print.
        #[arg(long, default_value_t = 16)]
        count: usize,
    },
    /// Print literal-pool values grouped by memory range, with referencing addresses.
    Pools {
        /// Most values to print per range.
        #[arg(long, default_value_t = 40)]
        cap: usize,
        /// Most referencing addresses to print per value.
        #[arg(long, default_value_t = 8)]
        sites: usize,
    },
    /// Print printable strings with their addresses.
    Strings {
        /// Shortest string to print, in bytes.
        #[arg(long, default_value_t = 6)]
        min: usize,
        /// Keep runs without four lowercase letters in a row. Much noisier.
        #[arg(long)]
        loose: bool,
    },
    /// Print instructions from an address. A literal load shows the literal's
    /// address and the value it loads.
    Disasm {
        /// First address, in hex.
        #[arg(long, value_parser = parse_hex)]
        addr: u32,
        /// How many instructions to print.
        #[arg(long, default_value_t = 64)]
        count: usize,
    },
    /// Print stores whose effective address is VTOR or a flash-controller block.
    /// Register values are tracked along a linear sweep, so hits are candidates.
    Stores,
    /// Print indirect branches (bx/blx on a register), with the instruction
    /// that last set the register.
    Branches,
    /// Trace reachable code from the entries (default: the reset vector), and
    /// print unresolved indirect branches, loop candidates and literal constants.
    Reach {
        /// Extra entry addresses, in hex. The reset vector is used when none are given.
        #[arg(long = "entry", value_parser = parse_hex)]
        entries: Vec<u32>,
    },
    /// Score candidate load bases by string-pointer hits (the base finder). Pass
    /// region 0x02bd; base 0 is used for the scan, and the candidate bases are tried.
    Base,
    /// Group loads and stores by the peripheral base they go through, with
    /// offsets, widths and read-modify-write counts.
    Periph,
    /// Trace reachable code and list SP writes, system-register writes and
    /// interrupt-state changes: the state left for the application.
    Handoff {
        /// Extra entry addresses, in hex. The reset vector is used when none are given.
        #[arg(long = "entry", value_parser = parse_hex)]
        entries: Vec<u32>,
    },
    /// Count instruction-set extensions and FPU precision, to pick the Cortex-M target.
    Isa,
}

/// Parses a hex number, with or without a `0x` prefix.
fn parse_hex(text: &str) -> Result<u32, String> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u32::from_str_radix(digits, 16).map_err(|e| format!("{text}: {e}"))
}

/// A region as loaded at `base`.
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

    /// True when `addr` lies inside the image.
    pub fn contains(&self, addr: u32) -> bool {
        addr >= self.base && addr < self.end()
    }
}

/// Memory range of `addr` on a generic ARMv7-M map. The chip's own map may
/// differ; treat these names as labels.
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

/// Range label for a loaded value: this image, or a generic range.
fn value_range(image: &Image, value: u32) -> &'static str {
    if image.contains(value) {
        "this image"
    } else {
        range_name(value)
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

/// Printable ASCII runs of at least `min` bytes: `(address, text)`. Unless
/// `loose`, a run must also contain four lowercase letters in a row, which
/// drops most runs that are really Thumb code.
pub fn strings(image: &Image, min: usize, loose: bool) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, &b) in image.bytes.iter().chain(std::iter::once(&0u8)).enumerate() {
        let printable = (0x20..0x7f).contains(&b);
        match (printable, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let run = &image.bytes[s..i];
                let keep = run.len() >= min && (loose || longest_lowercase_run(run) >= 4);
                if keep {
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
pub(crate) struct Insn {
    pub(crate) addr: u32,
    /// Size in bytes: 2 for a 16-bit encoding, 4 for a 32-bit one.
    pub(crate) size: usize,
    pub(crate) mnemonic: String,
    pub(crate) op_str: String,
}

/// Prints `count` instructions from `addr`. A literal load shows the literal's
/// address and the value it loads.
fn cmd_disasm(image: &Image, addr: u32, count: usize) -> Result<(), String> {
    let insns = disassemble(image)?;
    let Some(start) = insns.iter().position(|i| i.addr >= addr) else {
        return Err(format!("0x{addr:08x} is not inside the image"));
    };
    for insn in insns.iter().skip(start).take(count) {
        let note = literal_target(insn.addr, &insn.mnemonic, &insn.op_str)
            .and_then(|at| image.word(at).map(|v| (at, v)))
            .map(|(at, v)| format!("  ; literal 0x{at:08x} = 0x{v:08x}"))
            .unwrap_or_default();
        println!(
            "0x{:08x}: {:<8} {}{}",
            insn.addr, insn.mnemonic, insn.op_str, note
        );
    }
    Ok(())
}

/// Disassembles the image in Thumb mode, linearly. Undecodable halfwords are skipped.
pub(crate) fn disassemble(image: &Image) -> Result<Vec<Insn>, String> {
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
                    size,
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

/// Loads region `region` from the stock file in `fixtures`, linked at `base`.
pub fn load_region(fixtures: &Path, region: u16, base: u32) -> Result<Image, String> {
    let path = fixtures.join(FIXTURE);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let gcd = gcd::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let binaries = descriptor::binaries(&gcd).map_err(|e| format!("{}: {e}", path.display()))?;
    let found = binaries
        .iter()
        .find(|b| b.descriptor().block_type() == Some(region))
        .ok_or_else(|| format!("{}: no region 0x{region:04x}", path.display()))?;
    let payload = found.payload();
    if let Some(len) = found.descriptor().binary_len() {
        if len as usize != payload.len() {
            return Err(format!(
                "region length {} does not match descriptor {len}",
                payload.len()
            ));
        }
    }
    Ok(Image {
        base,
        bytes: payload,
    })
}

fn cmd_vectors(image: &Image, count: usize) {
    println!("== Vector table (first {count} words) ==");
    let mut reset = None;
    for i in 0..count {
        let addr = image.base.wrapping_add(4 * i as u32);
        let Some(w) = image.word(addr) else {
            println!("  [{i:02}] past the end of the image");
            break;
        };
        let note = match i {
            0 => "initial SP",
            1 => "reset handler",
            _ => "",
        };
        let thumb = if i > 0 && w & 1 == 1 { " (Thumb)" } else { "" };
        println!(
            "  [{i:02}] 0x{w:08x} {}{thumb} {note}",
            value_range(image, w)
        );
        if i == 1 {
            reset = Some(w & !1);
        }
    }
    match reset {
        Some(entry) if image.contains(entry) => {
            println!("entry (reset & !1) = 0x{entry:08x}, inside the image");
        }
        Some(entry) => println!("entry (reset & !1) = 0x{entry:08x}, outside the image"),
        None => println!("no reset vector in the image"),
    }
}

fn cmd_pools(image: &Image, cap: usize, sites: usize) -> Result<(), String> {
    let insns = disassemble(image)?;
    println!(
        "{} instructions disassembled (Thumb, linear sweep)",
        insns.len()
    );

    // Range label -> loaded value -> instruction addresses that load it.
    let mut by_range: BTreeMap<&'static str, BTreeMap<u32, Vec<u32>>> = BTreeMap::new();
    let mut resolved = 0usize;
    for insn in &insns {
        let Some(at) = literal_target(insn.addr, &insn.mnemonic, &insn.op_str) else {
            continue;
        };
        let Some(value) = image.word(at) else {
            continue;
        };
        resolved += 1;
        by_range
            .entry(value_range(image, value))
            .or_default()
            .entry(value)
            .or_default()
            .push(insn.addr);
    }
    println!("{resolved} literal loads resolved inside the image");

    for (range, values) in &by_range {
        let load_sites: usize = values.values().map(Vec::len).sum();
        println!(
            "== {range}: {} values, {load_sites} load sites ==",
            values.len()
        );
        for (value, refs) in values.iter().take(cap) {
            let shown: Vec<String> = refs
                .iter()
                .take(sites)
                .map(|a| format!("0x{a:08x}"))
                .collect();
            let more = refs.len().saturating_sub(sites);
            let tail = if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            };
            println!(
                "  0x{value:08x}: {} sites: {}{tail}",
                refs.len(),
                shown.join(", ")
            );
        }
        if values.len() > cap {
            println!("  ... {} more values", values.len() - cap);
        }
    }
    Ok(())
}

fn cmd_strings(image: &Image, min: usize, loose: bool) {
    let found = strings(image, min, loose);
    println!("== Strings of {min}+ bytes ({} total) ==", found.len());
    for (addr, text) in &found {
        println!("  0x{addr:08x}: {text}");
    }
}

/// The given entries, or the region's reset vector when none are given.
fn reset_or(image: &Image, entries: &[u32]) -> Result<Vec<u32>, String> {
    if !entries.is_empty() {
        return Ok(entries.to_vec());
    }
    let reset = image
        .word(image.base.wrapping_add(4))
        .ok_or("no reset vector in the region")?;
    Ok(vec![reset])
}

fn run(cli: &Cli, fixtures: &Path) -> Result<(), String> {
    let raw_region = cli.region.ok_or("--region is required")?;
    let base = cli.base.ok_or("--base is required")?;
    let region = u16::try_from(raw_region)
        .map_err(|_| format!("region 0x{raw_region:x} is not a block type"))?;
    let image = load_region(fixtures, region, base)?;
    println!(
        "region 0x{region:04x}: {} bytes at 0x{:08x}..0x{:08x}",
        image.bytes.len(),
        image.base,
        image.end()
    );
    match &cli.command {
        Command::Vectors { count } => cmd_vectors(&image, *count),
        Command::Pools { cap, sites } => cmd_pools(&image, *cap, *sites)?,
        Command::Strings { min, loose } => cmd_strings(&image, *min, *loose),
        Command::Disasm { addr, count } => cmd_disasm(&image, *addr, *count)?,
        Command::Stores => flow::cmd_stores(&image)?,
        Command::Branches => flow::cmd_branches(&image)?,
        Command::Reach { entries } => cfg::cmd_reach(&image, &reset_or(&image, entries)?)?,
        Command::Periph => flow::cmd_periph(&image)?,
        Command::Base => base::cmd_base(&image)?,
        Command::Handoff { entries } => cfg::cmd_handoff(&image, &reset_or(&image, entries)?)?,
        Command::Isa => {
            let insns = disassemble(&image)?;
            let undecoded = (image.bytes.len() - insns.iter().map(|i| i.size).sum::<usize>()) / 2;
            isa::print(&isa::scan(&insns, undecoded));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Some(dir) = std::env::var_os("GCD_FIXTURES_DIR") else {
        eprintln!("fr245-re: GCD_FIXTURES_DIR is not set");
        return ExitCode::from(2);
    };
    match run(&cli, Path::new(&dir)) {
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
    fn parses_hex_with_and_without_prefix() {
        assert_eq!(parse_hex("0x0505"), Ok(0x0505));
        assert_eq!(parse_hex("1ffc0000"), Ok(0x1ffc_0000));
        assert!(parse_hex("0xzz").is_err());
    }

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
    fn strings_respect_the_minimum_length_and_case_rule() {
        let image = Image {
            base: 0x1000,
            bytes: b"\x00abcdef\x00xy\x00hello!\x00SCACIC\x00".to_vec(),
        };
        let found = strings(&image, 6, false);
        assert_eq!(
            found,
            vec![
                (0x1001, "abcdef".to_string()),
                (0x100b, "hello!".to_string())
            ]
        );
        // Loose mode keeps the all-caps run as well.
        assert_eq!(strings(&image, 6, true).len(), 3);
    }

    #[test]
    fn fixture_region_has_the_expected_vector_table() {
        let Some(dir) = std::env::var_os("GCD_FIXTURES_DIR") else {
            return;
        };
        let image = load_region(Path::new(&dir), 0x0505, 0x1ffc_0000).unwrap();
        assert_eq!(image.word(0x1ffc_0000), Some(0x1ffe_b080));
        assert_eq!(image.word(0x1ffc_0004), Some(0x1ffc_01f1));
        assert_eq!(image.bytes.len(), 37_120);
    }
}
