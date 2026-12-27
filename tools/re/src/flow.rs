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

/// Clock, oscillator and power-mode blocks. These are the Kinetis K-series
/// bases as recalled from the family memory map (`docs/re/cpu-target.md` names
/// K8x). Not checked against the reference manual, so the names are labels only.
pub const CLOCK_POWER_BLOCKS: [(u32, &str); 5] = [
    (0x4004_8000, "SIM (system integration, clock gates)"),
    (0x4006_4000, "MCG (clock generator)"),
    (0x4006_5000, "OSC (crystal oscillator)"),
    (0x4007_D000, "PMC (power management)"),
    (0x4007_E000, "SMC (power mode control)"),
];

/// Name of the target block for an effective address, if it is one we track.
fn label(effective: u32) -> Option<String> {
    if effective == VTOR {
        return Some("VTOR (0xe000ed08)".to_string());
    }
    if let Some((base, name)) = CLOCK_POWER_BLOCKS
        .iter()
        .find(|(base, _)| (*base..*base + BLOCK_LEN).contains(&effective))
    {
        return Some(format!("{name} block 0x{base:08x}"));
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

/// Accesses through one peripheral base address, as seen by the linear sweep.
#[derive(Debug, Default, Clone)]
pub struct PeriphAgg {
    /// Loads and stores through a register known to hold this base.
    pub accesses: usize,
    pub loads: usize,
    pub stores: usize,
    /// Stores whose value came from an ALU op shortly after a load of the same address:
    /// read-modify-write candidates.
    pub rmw: usize,
    /// Distinct offsets used with this base.
    pub offsets: std::collections::BTreeSet<i64>,
    /// Access counts by width: 8, 16, 32 bits.
    pub widths: [usize; 3],
}

/// True for a value a peripheral base could be: the peripheral region and its bit-band alias.
fn is_peripheral(value: u32) -> bool {
    (0x4000_0000..0x6000_0000).contains(&value) || (0x4200_0000..0x4400_0000).contains(&value)
}

/// Access width in bits from the mnemonic, for `ldr`/`str` and their byte and halfword forms.
fn access_width(mnemonic: &str) -> usize {
    let base = mnemonic.trim_start_matches("ldr").trim_start_matches("str");
    if mnemonic.starts_with("ldrsb") || base.starts_with('b') {
        8
    } else if mnemonic.starts_with("ldrsh") || base.starts_with('h') {
        16
    } else {
        32
    }
}

/// Integer ALU mnemonics whose result can feed a store in a read-modify-write.
fn is_alu(mnemonic: &str) -> bool {
    let base = mnemonic
        .strip_suffix(".w")
        .or_else(|| mnemonic.strip_suffix(".n"))
        .unwrap_or(mnemonic);
    matches!(
        base,
        "orr"
            | "orrs"
            | "bic"
            | "bics"
            | "and"
            | "ands"
            | "eor"
            | "eors"
            | "orn"
            | "orns"
            | "bfi"
            | "bfc"
            | "add"
            | "adds"
            | "sub"
            | "subs"
    )
}

/// Groups loads and stores by the peripheral base they go through, over the linear sweep.
pub fn periph_table(image: &Image) -> Result<std::collections::BTreeMap<u32, PeriphAgg>, String> {
    let insns = disassemble(image)?;
    let mut regs = Regs::default();
    let mut table: std::collections::BTreeMap<u32, PeriphAgg> = std::collections::BTreeMap::new();
    // Recent ALU results (index, destination register) and loads (index, effective address).
    let mut alu_recent: Vec<(usize, usize)> = Vec::new();
    let mut load_recent: Vec<(usize, u32)> = Vec::new();
    for (idx, insn) in insns.iter().enumerate() {
        let m = insn.mnemonic.as_str();
        let ops = operands(&insn.op_str);
        if (m.starts_with("ldr") || m.starts_with("str")) && ops.len() >= 2 {
            if let Some((base, offset)) = ops.last().and_then(|o| mem_operand(o)) {
                if let Some(known) = regs.get(base, idx) {
                    if is_peripheral(known.value) {
                        let effective = known.value.wrapping_add(offset as u32);
                        let is_store = m.starts_with("str");
                        let width = access_width(m);
                        let mut rmw = false;
                        if is_store {
                            if let Some(src) = reg_index(&ops[0]) {
                                let fed = alu_recent
                                    .iter()
                                    .any(|&(i, dst)| dst == src && idx - i <= 4);
                                let read_first = load_recent
                                    .iter()
                                    .any(|&(i, addr)| addr == effective && idx - i <= 8);
                                rmw = fed && read_first;
                            }
                        }
                        let agg = table.entry(known.value).or_default();
                        agg.accesses += 1;
                        if is_store {
                            agg.stores += 1;
                        } else {
                            agg.loads += 1;
                            load_recent.push((idx, effective));
                        }
                        if rmw {
                            agg.rmw += 1;
                        }
                        agg.offsets.insert(offset);
                        agg.widths[match width {
                            8 => 0,
                            16 => 1,
                            _ => 2,
                        }] += 1;
                    }
                }
            }
        }
        if is_alu(m) {
            if let Some(dst) = ops.first().map(String::as_str).and_then(reg_index) {
                alu_recent.push((idx, dst));
            }
        }
        alu_recent.retain(|&(i, _)| idx - i <= 8);
        load_recent.retain(|&(i, _)| idx - i <= 16);
        update(&mut regs, image, insn, idx);
    }
    Ok(table)
}

/// `periph`: print peripheral bases with their access patterns.
pub fn cmd_periph(image: &Image) -> Result<(), String> {
    let table = periph_table(image)?;
    let mut rows: Vec<(u32, PeriphAgg)> = table.into_iter().collect();
    rows.sort_by_key(|(_, agg)| std::cmp::Reverse(agg.accesses));
    println!(
        "== Peripheral bases (linear sweep): {} bases, {} accesses ==",
        rows.len(),
        rows.iter().map(|(_, a)| a.accesses).sum::<usize>()
    );
    for (base, agg) in rows.iter().take(80) {
        let offsets: Vec<String> = agg
            .offsets
            .iter()
            .take(12)
            .map(|o| format!("{o:#x}"))
            .collect();
        println!(
            "  0x{base:08x}  accesses {}  loads {}  stores {}  rmw {}  widths 8/16/32 = {}/{}/{}  offsets ({} distinct): {}",
            agg.accesses,
            agg.loads,
            agg.stores,
            agg.rmw,
            agg.widths[0],
            agg.widths[1],
            agg.widths[2],
            agg.offsets.len(),
            offsets.join(" ")
        );
    }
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
    fn read_modify_write_through_a_peripheral_base_is_counted() {
        // 0: ldr r0, [pc, #4] (literal at 8 = 0x40064000)
        // 2: ldr r1, [r0, #4]   4: orrs r1, r2   6: str r1, [r0, #4]
        // 8: literal 0x40064000 (low half, then high half)
        let img = Image {
            base: 0,
            bytes: [0x4801u16, 0x6841, 0x4311, 0x6041, 0x4000, 0x4006, 0x4770]
                .iter()
                .flat_map(|h| h.to_le_bytes())
                .collect(),
        };
        let table = periph_table(&img).unwrap();
        let agg = table.get(&0x4006_4000).expect("base found");
        assert_eq!(agg.accesses, 2);
        assert_eq!(agg.loads, 1);
        assert_eq!(agg.stores, 1);
        assert_eq!(agg.rmw, 1);
        assert_eq!(agg.widths[2], 2, "both are 32-bit");
        assert!(agg.offsets.contains(&4));
    }

    #[test]
    fn access_width_from_mnemonic() {
        assert_eq!(access_width("ldr"), 32);
        assert_eq!(access_width("ldr.w"), 32);
        assert_eq!(access_width("ldrb"), 8);
        assert_eq!(access_width("strb.w"), 8);
        assert_eq!(access_width("ldrh"), 16);
        assert_eq!(access_width("ldrsh"), 16);
    }

    #[test]
    fn labels_flash_blocks_and_vtor() {
        assert_eq!(label(VTOR), Some("VTOR (0xe000ed08)".to_string()));
        // 0x40064000 is named as the clock generator, not a flash candidate.
        assert_eq!(
            label(0x4006_4010),
            Some("MCG (clock generator) block 0x40064000".to_string())
        );
        assert_eq!(
            label(0x4004_7010),
            Some("flash-controller block 0x40047000".to_string())
        );
        assert_eq!(
            label(0x4006_5000),
            Some("OSC (crystal oscillator) block 0x40065000".to_string())
        );
        assert_eq!(label(0x1ffc_0000), None);
    }
}
