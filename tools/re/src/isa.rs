//! Instruction-set scan: which Cortex-M extensions and FPU features a region uses.
//!
//! The scan is a linear sweep in Thumb mode. Data mixed into the code adds
//! noise, so the report gives counts, mnemonic breakdowns and example
//! instructions spread across the region. Read it as evidence for the target
//! choice, not as proof.
//!
//! What each class tells us:
//! - `.f32` arithmetic is FPv4-SP, which Cortex-M4F has.
//! - FPv5 instructions (VSEL, VMAXNM, VMINNM, VRINT, the VCVT rounding forms)
//!   are in the FPU of Cortex-M7 and M33 but not in M4F, so they separate
//!   FPv4 from FPv5.
//! - `.f64` arithmetic needs double-precision FPv5-DP, which is Cortex-M7 or M33 with DP.
//! - D-register loads, stores and moves with no type suffix do not decide
//!   anything: FPv4-SP also has the D registers.
//! - Advanced SIMD (NEON) is not on any Cortex-M core, so NEON decodes are data.
//! - DSP mnemonics need the ARMv7E-M extension, which M4, M7 and M33 have, but M3 does not.
//! - TrustZone and acquire/release mnemonics exist only in ARMv8-M, so they
//!   separate M33 from M7.

use std::collections::BTreeMap;

use crate::Insn;

/// Example instructions shown per category, spread across the region.
const SAMPLES: usize = 5;
/// Most mnemonics listed in each summary line.
const LISTED: usize = 12;

/// DSP extension mnemonics (ARMv7E-M). Cortex-M3 has none of them.
const DSP: &[&str] = &[
    "qadd", "qsub", "qdadd", "qdsub", "qadd16", "qadd8", "qsub16", "qsub8", "sadd16", "sadd8",
    "ssub16", "ssub8", "uadd16", "uadd8", "usub16", "usub8", "shadd16", "shadd8", "shsub16",
    "shsub8", "uhadd16", "uhadd8", "uhsub16", "uhsub8", "smlad", "smladx", "smlsd", "smlsdx",
    "smuad", "smuadx", "smusd", "smusdx", "smlald", "smlaldx", "smlsld", "smlsldx", "smmla",
    "smmlar", "smmls", "smmlsr", "smmul", "smmulr", "smulbb", "smulbt", "smultb", "smultt",
    "smulwb", "smulwt", "smlabb", "smlabt", "smlatb", "smlatt", "smlawb", "smlawt", "usad8",
    "usada8", "uxtab16", "sxtab16", "pkhbt", "pkhtb", "sel", "ssat16", "usat16",
];

/// Mnemonics that exist only in ARMv8-M: TrustZone secure calls and
/// test-target instructions, and acquire/release loads and stores.
const ARMV8M: &[&str] = &[
    "sg", "bxns", "blxns", "tt", "ttt", "tta", "ttat", "lda", "ldab", "ldah", "ldaex", "ldaexb",
    "ldaexh", "stl", "stlb", "stlh", "stlex", "stlexb", "stlexh",
];

/// Advanced SIMD (NEON) mnemonics. Cortex-M cores have no NEON.
const NEON: &[&str] = &[
    "vtbl", "vtbx", "vqshl", "vqshrn", "vshr", "vshl", "vshrn", "vext", "vzip", "vuzp", "vrev16",
    "vrev32", "vrev64", "vqadd", "vqsub", "vmull", "vmlal", "vmlsl", "vaddl", "vsubl", "vabd",
    "vabal", "vhadd", "vhsub", "vrhadd", "vceq", "vcge", "vcgt", "vcle", "vclt", "vsra", "vrshr",
    "vsli", "vsri", "vqrshl", "vqdmulh", "vqdmull", "vld1", "vld2", "vld3", "vld4", "vst1", "vst2",
    "vst3", "vst4", "vdup", "vmovl", "vmovn", "vqmovn", "vcnt", "vbic", "vbsl", "vbif", "vbit",
    "veor", "vpmax", "vpmin", "vpadd", "vmax", "vmin", "vrecpe", "vrsqrte",
];

/// Every hit of one category: address, decoded text, and mnemonic counts.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Hits {
    /// `(address, decoded text)` for every match, in address order.
    pub(crate) sites: Vec<(u32, String)>,
    /// Match count per mnemonic, without its type suffix.
    pub(crate) names: BTreeMap<String, usize>,
}

impl Hits {
    fn add(&mut self, insn: &Insn, name: &str) {
        let text = format!("{} {}", insn.mnemonic, insn.op_str);
        self.sites.push((insn.addr, text.trim_end().to_string()));
        *self.names.entry(name.to_string()).or_default() += 1;
    }

    fn count(&self) -> usize {
        self.sites.len()
    }
}

/// The result of a scan.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) total: usize,
    /// Instructions that are 32 bits long (Thumb-2 encodings).
    pub(crate) wide: usize,
    /// Halfwords the decoder rejected, so the sweep skipped them.
    pub(crate) undecoded: usize,
    /// VFP arithmetic or conversion with a `.f32` suffix (FPv4-SP).
    pub(crate) fp_sp: Hits,
    /// VFP arithmetic or conversion with a `.f64` suffix (FPv5-DP).
    pub(crate) fp_dp: Hits,
    /// FPv5 additions: VSEL, VMAXNM, VMINNM, VRINT and the VCVT rounding forms.
    pub(crate) fp_v5: Hits,
    /// VFP D-register loads, stores and moves with no type suffix.
    pub(crate) fp_d_regs: Hits,
    /// Advanced SIMD mnemonics, which Cortex-M cores do not implement.
    pub(crate) neon: Hits,
    pub(crate) dsp: Hits,
    pub(crate) armv8m: Hits,
    /// VFP mnemonics with counts (for example `vldr`). NEON is not included.
    pub(crate) vfp: BTreeMap<String, usize>,
    /// Every mnemonic with counts, without its type suffix.
    pub(crate) mnemonics: BTreeMap<String, usize>,
}

/// Whether an operand list uses a register of the given letter (`d` or `q`),
/// followed by digits. Tokens are split on every non-alphanumeric character,
/// so `[r1, #0x1d]` is not mistaken for a register.
fn uses_register(op_str: &str, letter: u8) -> bool {
    op_str
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| {
            let bytes = token.as_bytes();
            bytes.len() >= 2 && bytes[0] == letter && bytes[1..].iter().all(u8::is_ascii_digit)
        })
}

/// Whether a `v` instruction is Advanced SIMD: a NEON-only name, an integer
/// element type (`.i8` to `.i64`, which VFP never uses), or a Q register.
fn is_neon(mnemonic: &str, name: &str, op_str: &str) -> bool {
    NEON.contains(&name)
        || [".i8", ".i16", ".i32", ".i64"]
            .iter()
            .any(|suffix| mnemonic.contains(suffix))
        || uses_register(op_str, b'q')
}

/// Whether a VFP name is an FPv5 addition (not in FPv4).
fn is_fpv5(name: &str) -> bool {
    name.starts_with("vsel")
        || name == "vmaxnm"
        || name == "vminnm"
        || name.starts_with("vrint")
        || matches!(name, "vcvta" | "vcvtn" | "vcvtp" | "vcvtm")
}

/// Scans decoded instructions. `undecoded` is the skipped-halfword count.
pub(crate) fn scan(insns: &[Insn], undecoded: usize) -> Report {
    let mut report = Report {
        undecoded,
        ..Report::default()
    };
    for insn in insns {
        report.total += 1;
        if insn.size == 4 {
            report.wide += 1;
        }
        // `vadd.f32` is listed as `vadd`, so the type suffix does not split counts.
        let name = insn.mnemonic.split('.').next().unwrap_or("");
        *report.mnemonics.entry(name.to_string()).or_default() += 1;
        let mnemonic = insn.mnemonic.as_str();

        if name.starts_with('v') && is_neon(mnemonic, name, &insn.op_str) {
            report.neon.add(insn, name);
        } else if name.starts_with('v') {
            *report.vfp.entry(name.to_string()).or_default() += 1;
            if mnemonic.contains(".f64") {
                report.fp_dp.add(insn, name);
            } else if mnemonic.contains(".f32") {
                report.fp_sp.add(insn, name);
            } else if uses_register(&insn.op_str, b'd') {
                report.fp_d_regs.add(insn, name);
            }
            if is_fpv5(name) {
                report.fp_v5.add(insn, name);
            }
        }
        if DSP.contains(&name) {
            report.dsp.add(insn, name);
        }
        if ARMV8M.contains(&name) {
            report.armv8m.add(insn, name);
        }
    }
    report
}

/// Indices of `SAMPLES` evenly spaced entries (or all of them, if fewer).
fn sample_indices(len: usize) -> Vec<usize> {
    if len <= SAMPLES {
        return (0..len).collect();
    }
    (0..SAMPLES)
        .map(|i| i * (len - 1) / (SAMPLES - 1))
        .collect()
}

/// One line per sampled instruction: address and decoded text.
fn samples(hits: &Hits) -> String {
    sample_indices(hits.sites.len())
        .into_iter()
        .map(|i| {
            let (addr, text) = &hits.sites[i];
            format!("\n      0x{addr:08x}  {text}")
        })
        .collect()
}

/// The `LISTED` most common entries, most frequent first.
fn top(counts: &BTreeMap<String, usize>) -> String {
    let mut pairs: Vec<(&String, &usize)> = counts.iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    pairs
        .iter()
        .take(LISTED)
        .map(|(name, n)| format!("{name} {n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One category: its count, its mnemonic breakdown, and spread samples.
fn category(label: &str, hits: &Hits) -> String {
    let mut out = format!("  {label}: {}", hits.count());
    if hits.count() > 0 {
        out.push_str(&format!(" ({})", top(&hits.names)));
        out.push_str(&samples(hits));
    }
    out
}

/// Prints the report as counts, mnemonic breakdowns and spread samples.
pub(crate) fn print(report: &Report) {
    println!(
        "== Instruction scan: {} instructions, linear Thumb sweep ==",
        report.total
    );
    println!(
        "  32-bit (Thumb-2) encodings: {}; undecodable halfwords skipped: {}",
        report.wide, report.undecoded
    );
    println!(
        "{}",
        category("FPv4-SP single-precision arithmetic (.f32)", &report.fp_sp)
    );
    println!(
        "{}",
        category("FPv5-DP double-precision arithmetic (.f64)", &report.fp_dp)
    );
    println!(
        "{}",
        category(
            "FPv5 additions (VSEL, VMAXNM, VRINT, VCVT rounding)",
            &report.fp_v5
        )
    );
    println!(
        "{}",
        category(
            "D-register load/store/move, no suffix (not decisive)",
            &report.fp_d_regs
        )
    );
    println!(
        "{}",
        category(
            "Advanced SIMD (NEON, absent on Cortex-M; data)",
            &report.neon
        )
    );
    println!("{}", category("DSP extension (ARMv7E-M)", &report.dsp));
    println!(
        "{}",
        category("ARMv8-M only (TrustZone, LDA/STL)", &report.armv8m)
    );
    println!("  VFP mnemonics: {}", top(&report.vfp));
    println!("  Most common mnemonics: {}", top(&report.mnemonics));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insn(addr: u32, size: usize, mnemonic: &str, op_str: &str) -> Insn {
        Insn {
            addr,
            size,
            mnemonic: mnemonic.to_string(),
            op_str: op_str.to_string(),
        }
    }

    #[test]
    fn registers_are_recognised_by_their_names() {
        assert!(uses_register("d0, d1, d15", b'd'));
        assert!(uses_register("d8}", b'd'));
        assert!(uses_register("q10, q8, #0x1f", b'q'));
        assert!(!uses_register("s0, s1, s2", b'd'));
        assert!(!uses_register("r0, [r1, #0x1d]", b'd'));
        assert!(!uses_register("r0, sp, #8", b'q'));
    }

    #[test]
    fn scan_counts_each_class() {
        let insns = vec![
            insn(0x100, 4, "vadd.f32", "s0, s1, s2"),
            insn(0x104, 4, "vadd.f64", "d0, d1, d2"),
            insn(0x108, 2, "vmov", "r0, s3"),
            insn(0x10a, 4, "vldr", "d1, [r0]"),
            insn(0x10e, 4, "vselge.f64", "d4, d6, d0"),
            insn(0x112, 4, "smlad", "r0, r1, r2, r3"),
            insn(0x116, 2, "bxns", "lr"),
            insn(0x118, 2, "movs", "r0, #1"),
        ];
        let r = scan(&insns, 5);
        assert_eq!(r.total, 8);
        assert_eq!(r.wide, 5);
        assert_eq!(r.undecoded, 5);
        assert_eq!(r.fp_sp.count(), 1);
        assert_eq!(r.fp_dp.count(), 2);
        assert_eq!(r.fp_dp.sites[0], (0x104, "vadd.f64 d0, d1, d2".to_string()));
        assert_eq!(r.fp_v5.count(), 1);
        assert_eq!(r.fp_d_regs.count(), 1);
        assert_eq!(r.neon.count(), 0);
        assert_eq!(r.dsp.count(), 1);
        assert_eq!(r.armv8m.count(), 1);
        assert_eq!(r.vfp.get("vadd"), Some(&2));
        assert_eq!(r.mnemonics.get("vadd"), Some(&2));
        assert_eq!(r.armv8m.names.get("bxns"), Some(&1));
    }

    #[test]
    fn neon_is_kept_out_of_the_vfp_counts() {
        let r = scan(
            &[
                insn(0x100, 4, "vtbl.8", "d20, {d15}, d6"),
                insn(0x104, 4, "vsub.i8", "d4, d1, d12"),
                insn(0x108, 4, "vpmax.f32", "d15, d1, d1"),
            ],
            0,
        );
        assert_eq!(r.neon.count(), 3);
        assert_eq!(r.fp_sp.count(), 0);
        assert_eq!(r.fp_d_regs.count(), 0);
        assert!(r.vfp.is_empty());
    }

    #[test]
    fn samples_are_spread_across_all_hits() {
        assert_eq!(sample_indices(3), [0, 1, 2]);
        assert_eq!(sample_indices(9), [0, 2, 4, 6, 8]);
        let insns: Vec<Insn> = (0..100).map(|i| insn(0x100 + i * 2, 2, "sg", "")).collect();
        let r = scan(&insns, 0);
        assert_eq!(r.armv8m.count(), 100);
        let shown = samples(&r.armv8m);
        assert_eq!(shown.matches("0x").count(), SAMPLES);
        assert!(shown.contains(&format!("0x{:08x}", 0x100 + 99 * 2)));
    }
}
