//! Recursive-descent trace from an entry point over a static control-flow graph.
//!
//! Follows direct branches, conditional branches, `cbz`/`cbnz`, and direct
//! calls (`bl`, `blx #imm`). Stops at returns, `tbb`/`tbh`, and indirect
//! branches (`bx rN`, `ldr pc`, `pop {pc}`), which are reported and not
//! followed. Literal loads are not followed either. The result is the code the
//! static graph can reach from the entry, not a proof about execution.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use capstone::prelude::*;

use crate::{literal_target, Image};

/// One decoded Thumb instruction.
#[derive(Clone, Debug)]
pub struct Decoded {
    pub addr: u32,
    pub size: u32,
    pub mnemonic: String,
    pub op_str: String,
}

/// Result of a trace.
#[derive(Default)]
pub struct Cfg {
    /// Every reachable instruction, by address.
    pub insns: BTreeMap<u32, Decoded>,
    /// Entry points of reachable functions (the trace entries and direct call targets).
    pub functions: BTreeSet<u32>,
    /// Direct call targets inside the image.
    pub calls: BTreeSet<u32>,
    /// Addresses of indirect branches and table branches that were not followed.
    pub indirect: Vec<u32>,
    /// Direct branch or call targets outside the image.
    pub external: BTreeSet<u32>,
    /// Backward branches `(source, target)`. Each is a loop candidate.
    pub backward: Vec<(u32, u32)>,
    /// Reachable instructions that capstone could not decode (stepped over by width).
    pub undecoded: Vec<u32>,
    /// `bx`/`blx` sites resolved through a literal load on the path: `(site, target)`.
    pub resolved: Vec<(u32, u32)>,
}

/// How an instruction transfers control.
#[derive(Debug, PartialEq, Eq)]
enum Flow {
    /// Falls through to the next instruction.
    Fall,
    /// Unconditional direct branch to `target`.
    Jump(u32),
    /// Conditional direct branch: fall through or go to `target`.
    Cond(u32),
    /// Direct call to `target`, then fall through.
    Call(u32),
    /// Indirect call (`blx rN`), then fall through.
    IndirectCall,
    /// Stops here and cannot be followed: returns, table branches, `ldr pc`, traps.
    Stop,
    /// Indirect branch to a register or memory target.
    Indirect,
}

/// The Thumb mnemonic without a `.w` or `.n` width suffix.
fn base_mnemonic(mnemonic: &str) -> &str {
    mnemonic
        .strip_suffix(".w")
        .or_else(|| mnemonic.strip_suffix(".n"))
        .unwrap_or(mnemonic)
}

/// The last `#imm` operand of `op_str`, as an absolute address.
fn last_immediate(op_str: &str) -> Option<u32> {
    let token = op_str.rsplit('#').next()?.trim();
    match token.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => token.parse::<u32>().ok(),
    }
}

fn is_conditional(base: &str) -> bool {
    matches!(
        base,
        "beq"
            | "bne"
            | "bcs"
            | "bhs"
            | "bcc"
            | "blo"
            | "bmi"
            | "bpl"
            | "bvs"
            | "bvc"
            | "bhi"
            | "bls"
            | "bge"
            | "blt"
            | "bgt"
            | "ble"
    )
}

/// Classifies one decoded instruction.
fn flow(d: &Decoded) -> Option<Flow> {
    let base = base_mnemonic(&d.mnemonic);
    let op = d.op_str.as_str();
    let first = op.split(',').next().unwrap_or("").trim();
    Some(match base {
        "bl" | "blx" if op.starts_with('#') => Flow::Call(last_immediate(op)?),
        "bl" | "blx" => Flow::IndirectCall,
        "bx" if first == "lr" => Flow::Stop,
        "bx" => Flow::Indirect,
        "b" => Flow::Jump(last_immediate(op)?),
        "cbz" | "cbnz" => Flow::Cond(last_immediate(op)?),
        "tbb" | "tbh" => Flow::Indirect,
        "svc" | "udf" | "bkpt" => Flow::Stop,
        b if is_conditional(b) => Flow::Cond(last_immediate(op)?),
        b if b.starts_with("pop") && op.contains("pc") => Flow::Stop,
        b if (b.starts_with("ldr") || b.starts_with("mov")) && first == "pc" => Flow::Indirect,
        _ => Flow::Fall,
    })
}

/// Decodes one instruction at `addr`, or `None` if it is not in the image or not decodable.
fn decode_at(cs: &Capstone, image: &Image, addr: u32) -> Option<Decoded> {
    if !image.contains(addr) {
        return None;
    }
    let off = (addr - image.base) as usize;
    let end = (off + 4).min(image.bytes.len());
    let decoded = cs
        .disasm_count(&image.bytes[off..end], u64::from(addr), 1)
        .ok()
        .and_then(|list| {
            list.iter().next().map(|insn| Decoded {
                addr,
                size: insn.bytes().len() as u32,
                mnemonic: insn.mnemonic().unwrap_or("").to_string(),
                op_str: insn.op_str().unwrap_or("").to_string(),
            })
        });
    if decoded.is_some() {
        return decoded;
    }
    // Capstone rejected it. Step over it by its width, so the trace continues.
    // The first halfword decides the width: 0b11101, 0b11110 or 0b11111 starts a 32-bit encoding.
    let h0 = u16::from_le_bytes([image.bytes[off], *image.bytes.get(off + 1)?]);
    let h1 = image
        .bytes
        .get(off + 2..off + 4)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .unwrap_or(0);
    let wide = (h0 >> 11) >= 0b11101;
    Some(Decoded {
        addr,
        size: if wide { 4 } else { 2 },
        mnemonic: UNDECODED.to_string(),
        op_str: if wide {
            format!("{h0:04x} {h1:04x}")
        } else {
            format!("{h0:04x}")
        },
    })
}

/// Mnemonic given to instructions capstone could not decode.
const UNDECODED: &str = "<undecoded>";

/// Traces everything reachable from `entries` inside `image`.
pub fn trace(image: &Image, entries: &[u32]) -> Result<Cfg, String> {
    let cs = Capstone::new()
        .arm()
        .mode(capstone::arch::arm::ArchMode::Thumb)
        .build()
        .map_err(|e| format!("capstone: {e}"))?;
    let mut cfg = Cfg::default();
    let mut work: VecDeque<u32> = VecDeque::new();
    for &entry in entries {
        // Thumb entry points carry the Thumb bit; the instruction is at the even address.
        let addr = entry & !1;
        cfg.functions.insert(addr);
        work.push_back(addr);
    }
    while let Some(start) = work.pop_front() {
        let mut addr = start;
        loop {
            if cfg.insns.contains_key(&addr) {
                break;
            }
            let Some(d) = decode_at(&cs, image, addr) else {
                if !image.contains(addr) {
                    cfg.external.insert(addr);
                }
                break;
            };
            let Some(f) = flow(&d) else { break };
            let size = d.size;
            let next = addr + size;
            if d.mnemonic == UNDECODED {
                cfg.undecoded.push(addr);
            }
            // Only `bx rN` and `blx rN` are resolved, and only through a literal load on the path.
            let resolved = match f {
                Flow::Indirect | Flow::IndirectCall
                    if matches!(base_mnemonic(&d.mnemonic), "bx" | "blx") =>
                {
                    resolve_register_target(&cfg, image, addr, &d.op_str)
                        .filter(|t| image.contains(*t))
                }
                _ => None,
            };
            cfg.insns.insert(addr, d);
            match f {
                Flow::Fall => addr = next,
                Flow::Jump(t) => {
                    push_target(&mut cfg, &mut work, addr, t);
                    break;
                }
                Flow::Cond(t) => {
                    push_target(&mut cfg, &mut work, addr, t);
                    addr = next;
                }
                Flow::Call(t) => {
                    cfg.calls.insert(t);
                    cfg.functions.insert(t);
                    push_target(&mut cfg, &mut work, addr, t);
                    addr = next;
                }
                Flow::IndirectCall => {
                    match resolved {
                        Some(t) => {
                            cfg.resolved.push((addr, t));
                            cfg.calls.insert(t);
                            cfg.functions.insert(t);
                            queue(&cfg, &mut work, t);
                        }
                        None => cfg.indirect.push(addr),
                    }
                    addr = next;
                }
                Flow::Stop => break,
                Flow::Indirect => {
                    match resolved {
                        Some(t) => {
                            cfg.resolved.push((addr, t));
                            queue(&cfg, &mut work, t);
                        }
                        None => cfg.indirect.push(addr),
                    }
                    break;
                }
            }
        }
    }
    Ok(cfg)
}

/// Target of `bx rN` / `blx rN` when `rN` was loaded from a literal pool by the
/// instruction just before it on the same straight-line path (up to 8 back).
/// Returns the target with the Thumb bit cleared, or `None`.
fn resolve_register_target(cfg: &Cfg, image: &Image, addr: u32, op: &str) -> Option<u32> {
    let reg = op.trim();
    let mut next = addr;
    for (_, prev) in cfg.insns.range(..addr).rev().take(8) {
        if prev.addr + prev.size != next {
            break;
        }
        next = prev.addr;
        let first = prev.op_str.split(',').next().unwrap_or("").trim();
        if first == reg {
            if !prev.mnemonic.starts_with("ldr") {
                return None;
            }
            let at = literal_target(prev.addr, &prev.mnemonic, &prev.op_str)?;
            return image.word(at).map(|v| v & !1);
        }
    }
    None
}

/// Queues a jump target that is not a loop candidate, unless it is already traced.
fn queue(cfg: &Cfg, work: &mut VecDeque<u32>, target: u32) {
    if !cfg.insns.contains_key(&target) {
        work.push_back(target);
    }
}

/// Queues a direct target, or records it as external. Backward targets become loop candidates.
fn push_target(cfg: &mut Cfg, work: &mut VecDeque<u32>, source: u32, target: u32) {
    if target < source {
        cfg.backward.push((source, target));
    }
    if cfg.insns.contains_key(&target) {
        return;
    }
    work.push_back(target);
}

/// Literal-pool values referenced by reachable `ldr rN, [pc, #imm]` instructions: `(site, value)`.
pub fn literal_values(cfg: &Cfg, image: &Image) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for d in cfg.insns.values() {
        if !d.mnemonic.starts_with("ldr") {
            continue;
        }
        if let Some(at) = literal_target(d.addr, &d.mnemonic, &d.op_str) {
            if let Some(value) = image.word(at) {
                out.push((d.addr, value));
            }
        }
    }
    out
}

/// Sizes of the main image that a size check would compare against.
const SIZE_CONSTANTS: [u32; 3] = [0x004d_8000, 0x004d_7ffc, 0x004d_7ff8];

/// Mnemonic classes counted inside each loop candidate.
fn loop_stats(cfg: &Cfg, lo: u32, hi: u32) -> (usize, usize, usize, usize) {
    let (mut loads, mut arith, mut cmps, mut total) = (0, 0, 0, 0);
    for d in cfg.insns.range(lo..=hi).map(|(_, d)| d) {
        total += 1;
        let m = base_mnemonic(&d.mnemonic);
        if m.starts_with("ldr") {
            loads += 1;
        }
        if matches!(
            m,
            "eor"
                | "eors"
                | "add"
                | "adds"
                | "ror"
                | "rors"
                | "rev"
                | "lsl"
                | "lsls"
                | "lsr"
                | "lsrs"
        ) {
            arith += 1;
        }
        if m.starts_with("cmp") {
            cmps += 1;
        }
    }
    (total, loads, arith, cmps)
}

/// `reach`: trace from the entries and print what the static graph reaches.
pub fn cmd_reach(image: &Image, entries: &[u32]) -> Result<(), String> {
    let cfg = trace(image, entries)?;
    println!(
        "entries: {}",
        entries
            .iter()
            .map(|e| format!("0x{e:08x}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "reachable instructions: {}, function entries: {}, direct calls into image: {}",
        cfg.insns.len(),
        cfg.functions.len(),
        cfg.calls.len()
    );
    println!(
        "bx/blx resolved through a literal load on the path: {}",
        cfg.resolved.len()
    );
    for (site, target) in &cfg.resolved {
        println!("  0x{site:08x} -> 0x{target:08x}");
    }
    println!("undecoded (stepped over by width): {}", cfg.undecoded.len());
    for addr in cfg.undecoded.iter().take(20) {
        if let Some(d) = cfg.insns.get(addr) {
            println!("  0x{addr:08x}  {}", d.op_str);
        }
    }
    println!(
        "external direct targets (outside the image): {}",
        cfg.external.len()
    );
    for addr in cfg.external.iter().take(20) {
        println!("  0x{addr:08x}");
    }

    println!(
        "\n== Unresolved indirect branches: {} ==",
        cfg.indirect.len()
    );
    for addr in cfg.indirect.iter().take(60) {
        if let Some(d) = cfg.insns.get(addr) {
            println!("  0x{addr:08x}  {} {}", d.mnemonic, d.op_str);
        }
    }

    println!(
        "\n== Backward branches (loop candidates): {} ==",
        cfg.backward.len()
    );
    let mut backward = cfg.backward.clone();
    backward.sort_unstable();
    for (src, tgt) in backward.iter().take(200) {
        let (total, loads, arith, cmps) = loop_stats(&cfg, *tgt, *src);
        println!(
            "  0x{tgt:08x}..0x{src:08x}: {total} insns, {loads} loads, {arith} eor/add/ror/rev/shift, {cmps} cmp"
        );
    }

    println!("\n== Literal-pool values in reachable code ==");
    let literals = literal_values(&cfg, image);
    println!("{} literal loads resolved", literals.len());
    for value in SIZE_CONSTANTS {
        let sites: Vec<String> = literals
            .iter()
            .filter(|(_, v)| *v == value)
            .map(|(site, _)| format!("0x{site:08x}"))
            .collect();
        println!(
            "  size constant 0x{value:08x}: {}",
            if sites.is_empty() {
                "none".to_string()
            } else {
                sites.join(", ")
            }
        );
    }
    let app_code: Vec<&(u32, u32)> = literals
        .iter()
        .filter(|(_, v)| v & 1 == 1 && *v >= 0x100 && *v < SIZE_CONSTANTS[0])
        .collect();
    println!(
        "  Thumb values pointing into the app range 0x00000100-0x004d8000: {}",
        app_code.len()
    );
    for (site, value) in app_code.iter().take(40) {
        println!("    site 0x{site:08x} -> 0x{value:08x}");
    }
    Ok(())
}

/// Name of a system register by its `SYSm` number (ARMv7-M `MSR`/`MRS`).
fn sysm_name(sysm: u16) -> Option<&'static str> {
    Some(match sysm {
        0x08 => "MSP",
        0x09 => "PSP",
        0x10 => "PRIMASK",
        0x11 => "BASEPRI",
        0x12 => "BASEPRI_MAX",
        0x13 => "FAULTMASK",
        0x14 => "CONTROL",
        _ => return None,
    })
}

/// For an undecoded `MSR` (`f38x 88xx`), the register name and source register.
fn undecoded_msr(op: &str) -> Option<(&'static str, u16)> {
    let mut halves = op.split_whitespace();
    let h0 = u16::from_str_radix(halves.next()?, 16).ok()?;
    let h1 = u16::from_str_radix(halves.next()?, 16).ok()?;
    if h0 & 0xfff0 != 0xf380 || h1 & 0xff00 != 0x8800 {
        return None;
    }
    Some((sysm_name(h1 & 0xff)?, h0 & 0xf))
}

/// `handoff`: reachable writes that define the state the loader leaves for the app:
/// SP sources, system-register writes, and interrupt-mask changes.
pub fn cmd_handoff(image: &Image, entries: &[u32]) -> Result<(), String> {
    let cfg = trace(image, entries)?;
    println!("reachable instructions: {}", cfg.insns.len());

    let mut sp_writes = Vec::new();
    let mut sysregs = Vec::new();
    let mut irq = Vec::new();
    for d in cfg.insns.values() {
        let m = base_mnemonic(&d.mnemonic);
        let op = d.op_str.as_str();
        let first = op.split(',').next().unwrap_or("").trim();
        if (m.starts_with("mov") || m.starts_with("ldr")) && first == "sp"
            || (m == "msr" && op.contains("msp"))
        {
            sp_writes.push((d.addr, format!("{} {}", d.mnemonic, op)));
        }
        if m == "msr" {
            sysregs.push((d.addr, format!("{} {}", d.mnemonic, op)));
        } else if d.mnemonic == UNDECODED {
            if let Some((name, rn)) = undecoded_msr(op) {
                sysregs.push((d.addr, format!("msr {name}, r{rn} (undecoded by capstone)")));
            }
        }
        if m.starts_with("cps") {
            irq.push((d.addr, format!("{} {}", d.mnemonic, op)));
        }
    }

    println!("\n== SP writes: {} ==", sp_writes.len());
    for (addr, text) in sp_writes.iter().take(60) {
        println!("  0x{addr:08x}  {text}");
    }
    println!("\n== System-register writes (msr): {} ==", sysregs.len());
    for (addr, text) in sysregs.iter().take(60) {
        println!("  0x{addr:08x}  {text}");
    }
    println!("\n== Interrupt-state changes (cps*): {} ==", irq.len());
    for (addr, text) in irq.iter().take(60) {
        println!("  0x{addr:08x}  {text}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Image at base 0 from little-endian halfwords.
    fn image(halfwords: &[u16]) -> Image {
        Image {
            base: 0,
            bytes: halfwords.iter().flat_map(|h| h.to_le_bytes()).collect(),
        }
    }

    #[test]
    fn straight_line_stops_at_return() {
        // nop; nop; bx lr
        let img = image(&[0xbf00, 0xbf00, 0x4770, 0xbf00]);
        let cfg = trace(&img, &[0]).unwrap();
        let addrs: Vec<u32> = cfg.insns.keys().copied().collect();
        assert_eq!(addrs, vec![0, 2, 4]);
        assert!(cfg.indirect.is_empty());
    }

    #[test]
    fn unconditional_branch_skips_code() {
        // b.n +4 (skips the nop at 2); bx lr at 4 is reached; nop at 2 is not.
        let img = image(&[0xe000, 0xbf00, 0x4770]);
        let cfg = trace(&img, &[0]).unwrap();
        let addrs: Vec<u32> = cfg.insns.keys().copied().collect();
        assert_eq!(addrs, vec![0, 4]);
    }

    #[test]
    fn conditional_branch_follows_both_paths() {
        // beq.n to 4 (ret path), fallthrough nop at 2 then bx lr at 4? Use: beq to 6.
        // 0: beq 6 (imm8 = 1 -> target 0+4+2 = 6); 2: nop; 4: nop; 6: bx lr
        let img = image(&[0xd001, 0xbf00, 0xbf00, 0x4770]);
        let cfg = trace(&img, &[0]).unwrap();
        let addrs: Vec<u32> = cfg.insns.keys().copied().collect();
        assert_eq!(addrs, vec![0, 2, 4, 6]);
    }

    #[test]
    fn backward_branch_is_a_loop_candidate() {
        // 0: nop; 2: nop; 4: beq back to 0 (imm8 = -4 -> target 4+4-8 = 0)
        let img = image(&[0xbf00, 0xbf00, 0xd0fc, 0x4770]);
        let cfg = trace(&img, &[0]).unwrap();
        assert_eq!(cfg.backward, vec![(4, 0)]);
    }

    #[test]
    fn register_branch_is_reported_not_followed() {
        // 0: bx r3; 2: nop (never reached)
        let img = image(&[0x4718, 0xbf00]);
        let cfg = trace(&img, &[0]).unwrap();
        assert_eq!(cfg.indirect, vec![0]);
        assert!(!cfg.insns.contains_key(&2));
    }

    #[test]
    fn entry_with_thumb_bit_is_normalised() {
        let img = image(&[0x4770]);
        let cfg = trace(&img, &[1]).unwrap();
        assert!(cfg.insns.contains_key(&0));
        assert!(cfg.functions.contains(&0));
    }

    #[test]
    fn literal_loaded_bx_target_is_followed() {
        // 0: ldr r0, [pc, #0] (literal at 4 = 0x9); 2: bx r0 -> 8; 4: data; 8: bx lr
        let img = image(&[0x4800, 0x4700, 0x0009, 0x0000, 0x4770]);
        let cfg = trace(&img, &[0]).unwrap();
        let addrs: Vec<u32> = cfg.insns.keys().copied().collect();
        assert_eq!(addrs, vec![0, 2, 8]);
        assert_eq!(cfg.resolved, vec![(2, 8)]);
        assert!(cfg.indirect.is_empty());
    }

    #[test]
    fn undecodable_wide_instruction_is_stepped_over() {
        // 0: f380 8814 (32-bit, msr to a system register, not decoded by capstone); 4: bx lr
        let img = image(&[0xf380, 0x8814, 0x4770]);
        let cfg = trace(&img, &[0]).unwrap();
        let addrs: Vec<u32> = cfg.insns.keys().copied().collect();
        assert_eq!(addrs, vec![0, 4]);
        assert_eq!(cfg.undecoded, vec![0]);
    }

    #[test]
    fn undecoded_msr_names_the_system_register() {
        // f380 8814: msr CONTROL, r0. f383 8810: msr PRIMASK, r3.
        assert_eq!(undecoded_msr("f380 8814"), Some(("CONTROL", 0)));
        assert_eq!(undecoded_msr("f383 8810"), Some(("PRIMASK", 3)));
        assert_eq!(undecoded_msr("f3ef 8510"), None);
    }

    #[test]
    fn handoff_finds_mov_sp_in_reachable_code() {
        // mov sp, r0 (0x4685); bx lr. The sp write must be in the reachable set.
        let img = image(&[0x4685, 0x4770]);
        let cfg = trace(&img, &[0]).unwrap();
        let sp: Vec<u32> = cfg
            .insns
            .values()
            .filter(|d| {
                base_mnemonic(&d.mnemonic).starts_with("mov") && d.op_str.starts_with("sp,")
            })
            .map(|d| d.addr)
            .collect();
        assert_eq!(sp, vec![0]);
    }

    #[test]
    fn last_immediate_parses_absolute_targets() {
        assert_eq!(last_immediate("#0x1ffc0b44"), Some(0x1ffc_0b44));
        assert_eq!(last_immediate("r0, #0x10"), Some(0x10));
        assert_eq!(last_immediate("r0"), None);
    }
}
