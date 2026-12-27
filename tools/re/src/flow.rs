//! Register tracking over the linear Thumb sweep, for two questions:
//!
//! - `stores`: which instructions store to VTOR or to a flash-controller block.
//! - `branches`: which indirect branches (`bx`/`blx` on a register) exist, and
//!   what set that register before them.
//!
//! A linear sweep does not follow control flow. A register value counts only
//! if it was set within `WINDOW` instructions, and a value written in one
//! branch can leak into another. Every hit is a candidate with its address,
//! not a data-flow result. Output is addresses, counts and register names.

use crate::{disassemble, literal_target, Image, Insn};

/// SCB Vector Table Offset Register.
pub const VTOR: u32 = 0xe000_ed08;

/// Flash-controller peripheral bases named in the plan. Which one is the real
/// flash controller on this chip is not known yet.
pub const FLASH_BASES: [u32; 4] = [0x4006_4000, 0x400a_1000, 0x4004_7000, 0x400d_a000];

/// Size of each peripheral block when matching a base plus an offset.
const BLOCK_LEN: u32 = 0x1000;

/// How many instructions a register value stays valid after it is set.
const WINDOW: usize = 64;

/// How many instructions after an SP write a branch still counts as "recent".
const SP_WINDOW: usize = 64;

/// A register value produced from a literal pool or an immediate.
#[derive(Clone, Copy)]
struct Known {
    value: u32,
    at: usize,
    /// True after `movw`, before the matching `movt`.
    partial: bool,
}

/// Per-register state along the sweep.
#[derive(Default)]
struct Regs {
    known: [Option<Known>; 16],
    /// Last instruction that wrote each register: its address and text.
    writer: [Option<(u32, String)>; 16],
    /// Index of the last instruction that wrote SP (directly or via `msr msp`).
    last_sp: Option<usize>,
}

impl Regs {
    /// The value of `reg` if it is still within `WINDOW` of instruction `now`.
    fn get(&self, reg: usize, now: usize) -> Option<Known> {
        self.known[reg].filter(|k| now.saturating_sub(k.at) <= WINDOW)
    }
}

/// Core register name to index: `r0`-`r12`, `ip`, `sp`, `lr`, `pc`.
fn reg_index(name: &str) -> Option<usize> {
    match name {
        "ip" => Some(12),
        "sp" => Some(13),
        "lr" => Some(14),
        "pc" => Some(15),
        other => other
            .strip_prefix('r')?
            .parse::<usize>()
            .ok()
            .filter(|&i| i <= 12),
    }
}

/// Splits capstone operand text on commas outside `[...]`.
fn operands(op_str: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut current = String::new();
    for c in op_str.chars() {
        match c {
            '[' => {
                depth += 1;
                current.push(c);
            }
            ']' => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            ',' if depth == 0 => {
                out.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_string());
    }
    out
}

/// `#imm`, decimal or `0x` hex, optionally negative.
fn signed_imm(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('#')?;
    let (negative, digits) = match digits.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, digits),
    };
    let value = match digits.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<i64>().ok()?,
    };
    Some(if negative { -value } else { value })
}

/// `[rN]` or `[rN, #imm]` (writeback `!` ignored): base register and offset.
fn mem_operand(op: &str) -> Option<(usize, i64)> {
    let inner = op
        .trim_end_matches('!')
        .strip_prefix('[')?
        .strip_suffix(']')?;
    let mut parts = inner.split(',').map(str::trim);
    let base = reg_index(parts.next()?)?;
    let offset = match parts.next() {
        None => 0,
        Some(text) => signed_imm(text)?,
    };
    Some((base, offset))
}

/// True when the instruction's first operand is a destination register.
fn has_dest(mnemonic: &str) -> bool {
    if mnemonic.starts_with("bic") || mnemonic.starts_with("bfi") || mnemonic.starts_with("bfc") {
        return true;
    }
    const NO_DEST: [&str; 19] = [
        "str", "cmp", "cmn", "tst", "teq", "push", "msr", "it", "cbz", "cbnz", "nop", "svc", "dmb",
        "dsb", "isb", "stm", "bkpt", "bl", "bx",
    ];
    if mnemonic == "b" || mnemonic.starts_with("b.") {
        return false;
    }
    !NO_DEST.iter().any(|p| mnemonic.starts_with(p))
}

/// The value an instruction produces, if it is a literal load or an immediate.
fn produced(regs: &Regs, image: &Image, insn: &Insn, idx: usize, ops: &[String]) -> Option<Known> {
    let m = insn.mnemonic.as_str();
    if m.starts_with("ldr") {
        let at = literal_target(insn.addr, m, &insn.op_str)?;
        let value = image.word(at)?;
        return Some(Known {
            value,
            at: idx,
            partial: false,
        });
    }
    let imm = u32::try_from(signed_imm(ops.get(1)?)?).ok();
    if m == "movt" {
        let dst = reg_index(ops.first()?)?;
        let high = imm?;
        let low = regs.get(dst, idx)?;
        if low.partial && idx.saturating_sub(low.at) <= 3 {
            return Some(Known {
                value: (high << 16) | (low.value & 0xffff),
                at: idx,
                partial: false,
            });
        }
        return None;
    }
    if m == "movw" {
        return Some(Known {
            value: imm? & 0xffff,
            at: idx,
            partial: true,
        });
    }
    if m.starts_with("mov") {
        return Some(Known {
            value: imm?,
            at: idx,
            partial: false,
        });
    }
    None
}

/// Applies one instruction to the register state.
fn update(regs: &mut Regs, image: &Image, insn: &Insn, idx: usize) {
    let m = insn.mnemonic.as_str();
    if m == "msr" && insn.op_str.contains("msp") {
        regs.last_sp = Some(idx);
    }
    if !has_dest(m) {
        return;
    }
    let ops = operands(&insn.op_str);
    let Some(dst) = ops.first().map(String::as_str).and_then(reg_index) else {
        return;
    };
    let known = produced(regs, image, insn, idx, &ops);
    if dst == 13 {
        regs.last_sp = Some(idx);
    }
    regs.known[dst] = known;
    regs.writer[dst] = Some((insn.addr, format!("{m} {}", insn.op_str)));
}

/// Name of the target block for an effective address, if it is one we track.
fn label(effective: u32) -> Option<String> {
    if effective == VTOR {
        return Some("VTOR (0xe000ed08)".to_string());
    }
    FLASH_BASES
        .iter()
        .find(|&&base| (base..base + BLOCK_LEN).contains(&effective))
        .map(|base| format!("flash-controller block 0x{base:08x}"))
}

/// `stores`: stores whose effective address is VTOR or a flash-controller block.
pub fn cmd_stores(image: &Image) -> Result<(), String> {
    let insns = disassemble(image)?;
    let mut regs = Regs::default();
    let mut hits = 0usize;
    println!("== Stores to VTOR or flash-controller blocks ==");
    for (idx, insn) in insns.iter().enumerate() {
        let ops = operands(&insn.op_str);
        if insn.mnemonic.starts_with("str") && ops.len() >= 2 {
            if let Some((base, offset)) = ops.last().and_then(|o| mem_operand(o)) {
                if let Some(known) = regs.get(base, idx) {
                    let effective = known.value.wrapping_add(offset as u32);
                    if let Some(name) = label(effective) {
                        hits += 1;
                        let source = reg_index(&ops[0])
                            .and_then(|r| regs.get(r, idx))
                            .map_or_else(
                                || "not a literal".to_string(),
                                |k| format!("0x{:08x}", k.value),
                            );
                        println!(
                            "  0x{:08x}  {} {}  -> {name}, effective 0x{effective:08x}, source {source}",
                            insn.addr, insn.mnemonic, insn.op_str
                        );
                    }
                }
            }
        }
        update(&mut regs, image, insn, idx);
    }
    println!("{hits} candidate store sites");
    Ok(())
}

/// `branches`: indirect branches on a register, with the register's last writer.
pub fn cmd_branches(image: &Image) -> Result<(), String> {
    let insns = disassemble(image)?;
    let mut regs = Regs::default();
    let mut sites = 0usize;
    let mut returns = 0usize;
    println!("== Indirect branches (bx/blx on a register) ==");
    for (idx, insn) in insns.iter().enumerate() {
        let m = insn.mnemonic.as_str();
        if m.starts_with("bx") || m.starts_with("blx") {
            let ops = operands(&insn.op_str);
            match ops.first().map(String::as_str).and_then(reg_index) {
                Some(14) => returns += 1,
                Some(reg) => {
                    sites += 1;
                    let value = regs.get(reg, idx).map_or_else(
                        || "not a literal".to_string(),
                        |k| format!("literal 0x{:08x}", k.value),
                    );
                    let writer = match &regs.writer[reg] {
                        Some((addr, text)) => format!("set at 0x{addr:08x} by `{text}`"),
                        None => "not set earlier in the sweep".to_string(),
                    };
                    let sp = match regs.last_sp {
                        Some(s) if idx.saturating_sub(s) <= SP_WINDOW => {
                            format!("SP written {} insns earlier", idx - s)
                        }
                        _ => "no recent SP write".to_string(),
                    };
                    println!(
                        "  0x{:08x}  {m} {}  value: {value}; {writer}; {sp}",
                        insn.addr, insn.op_str
                    );
                }
                None => {}
            }
        }
        update(&mut regs, image, insn, idx);
    }
    println!("{sites} register branches, {returns} returns through lr");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insn(addr: u32, mnemonic: &str, op_str: &str) -> Insn {
        Insn {
            addr,
            size: 2,
            mnemonic: mnemonic.to_string(),
            op_str: op_str.to_string(),
        }
    }

    #[test]
    fn register_names() {
        assert_eq!(reg_index("r0"), Some(0));
        assert_eq!(reg_index("r12"), Some(12));
        assert_eq!(reg_index("sp"), Some(13));
        assert_eq!(reg_index("lr"), Some(14));
        assert_eq!(reg_index("r13"), None);
        assert_eq!(reg_index("msp"), None);
    }

    #[test]
    fn operands_keep_brackets_together() {
        assert_eq!(operands("r1, [r0, #4]"), vec!["r1", "[r0, #4]"]);
        assert_eq!(operands("lr"), vec!["lr"]);
        assert_eq!(operands(""), Vec::<String>::new());
    }

    #[test]
    fn memory_operands() {
        assert_eq!(mem_operand("[r0]"), Some((0, 0)));
        assert_eq!(mem_operand("[r3, #0x10]"), Some((3, 16)));
        assert_eq!(mem_operand("[r3, #-8]"), Some((3, -8)));
        assert_eq!(mem_operand("[r3, #8]!"), Some((3, 8)));
        assert_eq!(mem_operand("r3"), None);
    }

    #[test]
    fn dest_detection() {
        assert!(has_dest("ldr"));
        assert!(has_dest("movw"));
        assert!(has_dest("bics"));
        assert!(!has_dest("str"));
        assert!(!has_dest("bx"));
        assert!(!has_dest("b.w"));
        assert!(!has_dest("msr"));
    }

    #[test]
    fn movw_and_movt_build_vtor() {
        let image = Image {
            base: 0x1000,
            bytes: vec![0; 16],
        };
        let mut regs = Regs::default();
        update(&mut regs, &image, &insn(0x1000, "movw", "r1, #0xed08"), 0);
        update(&mut regs, &image, &insn(0x1004, "movt", "r1, #0xe000"), 1);
        let known = regs.get(1, 1).expect("r1 is known");
        assert_eq!(known.value, VTOR);
        assert!(!known.partial);
    }

    #[test]
    fn movt_without_movw_is_unknown() {
        let image = Image {
            base: 0x1000,
            bytes: vec![0; 16],
        };
        let mut regs = Regs::default();
        update(&mut regs, &image, &insn(0x1000, "movt", "r1, #0xe000"), 0);
        assert!(regs.get(1, 0).is_none());
    }

    #[test]
    fn literal_load_sets_value_and_writer() {
        // `ldr r0, [pc, #0]` at 0x1000 reads the word at 0x1004.
        let image = Image {
            base: 0x1000,
            bytes: [0, 0, 0, 0, 0x08, 0xed, 0x00, 0xe0].to_vec(),
        };
        let mut regs = Regs::default();
        update(&mut regs, &image, &insn(0x1000, "ldr", "r0, [pc, #0]"), 0);
        assert_eq!(regs.get(0, 0).map(|k| k.value), Some(VTOR));
        assert!(matches!(&regs.writer[0], Some((0x1000, _))));
    }

    #[test]
    fn values_expire_after_the_window() {
        let image = Image {
            base: 0x1000,
            bytes: vec![0; 8],
        };
        let mut regs = Regs::default();
        update(&mut regs, &image, &insn(0x1000, "mov", "r2, #5"), 0);
        assert!(regs.get(2, WINDOW).is_some());
        assert!(regs.get(2, WINDOW + 1).is_none());
    }

    #[test]
    fn labels_flash_blocks_and_vtor() {
        assert_eq!(label(VTOR), Some("VTOR (0xe000ed08)".to_string()));
        assert_eq!(
            label(0x4006_4010),
            Some("flash-controller block 0x40064000".to_string())
        );
        assert_eq!(label(0x4006_5000), None);
        assert_eq!(label(0x1ffc_0000), None);
    }
}
