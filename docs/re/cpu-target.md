# RE notes: Cortex-M target (F0)

## Decision

- **rustc target: `thumbv7em-none-eabihf`.** ARMv7E-M with the single-precision hard-float ABI.
- **Core: Cortex-M4F** (FPv4-SP single-precision FPU, DSP extension).
- **Not supported by the image:** Cortex-M7 double precision (no double-precision arithmetic is used) and Cortex-M33 / ARMv8-M (no TrustZone or ARMv8-M-only instructions found).

Confirm the core on hardware (see *Open items*). Do not rely on the chip's marketing name, which the spec says is unidentified.

## Method

`tools/re` gained an `isa` subcommand (`tools/re/src/isa.rs`). It is a linear sweep in Thumb mode with capstone. It counts instruction classes and prints the mnemonics in each class, plus five samples spread across the whole region. The scan is evidence, not proof. Data mixed into code adds noise, and the report says so.

```sh
env GCD_FIXTURES_DIR=... cargo run -q -p fr245-re -- --region 0x02bd --base 0 isa
env GCD_FIXTURES_DIR=... cargo run -q -p fr245-re -- --region 0x0505 --base 0x1ffc0000 isa
```

The loader (`0x0505`) is the clean sample: 14 939 instructions and 124 halfwords the decoder rejected. It is shipped code for the same watch, so it is the baseline. The main image (`0x02bd`, 2 033 838 instructions, 79 680 rejected halfwords) is the one that matters for the decision.

## Results

| Class | Loader `0x0505` | Main `0x02bd` |
|---|---|---|
| FPv4-SP arithmetic (`.f32`) | 31 | 16 371 |
| FPv5-DP arithmetic (`.f64`) | 0 | 40 (see below) |
| FPv5 additions (VSEL, VMAXNM, VRINT, VCVT rounding) | 0 | 165 |
| D-register loads/stores/moves, no suffix | 2 | 4 857 |
| Advanced SIMD (NEON, absent on Cortex-M) | 5 (data) | 6 885 (data) |
| DSP extension (ARMv7E-M) | 9 | 586 |
| ARMv8-M only (`bxns`, `blxns`, `tt`, `sg`, LDA/STL) | 0 | 803 |

### Main image, examples

Single-precision arithmetic runs through the whole image, not one corner of it:

- `0x00006a8c` `vmov.f32 s14, #5.000000e-01`
- `0x0011cd14` `vcvt.s32.f32 s15, s15`
- `0x00221532` `vmov.f32 s11, s20`
- `0x003434a4` `vdiv.f32 s0, s12, s13`
- `0x004d08d4` `vcmpe.f32 s14, s3`

The mnemonic breakdown of the 16 371 `.f32` hits is led by `vmov`, `vcvt`, `vdiv`, `vcmpe`, `vmul`, `vcmp`, `vadd`, `vsub`, `vfma`. `vpmax`/`vpmin` are NEON-only pairwise instructions, so they are counted under NEON, not here.

## Why the target is M4F

1. **There is an FPU, and it is single precision.** The loader has 31 `.f32` arithmetic instructions and no `.f64` at all. The main image has 16 371 `.f32` instructions spread over the whole region.
2. **No double-precision arithmetic.** Classic double-precision arithmetic (`vadd.f64`, `vmul.f64`, `vdiv.f64`, `vsqrt.f64`, `vsub.f64`) does not appear in the scan. The 40 `.f64` hits are all VSEL and VMAXNM mnemonics (`vmaxnm` 12, `vseleq` 12, `vselvs` 4, `vselge` 3, plus a few `vmla`, `vfma`, `vfnma`). Those are not double-precision arithmetic, and they are about 0.002% of the image. The Cortex-M7 double-precision FPU is therefore not needed.
3. **DSP is present, as M4F requires.** 586 DSP instructions in the main image, and 9 in the loader. Cortex-M3 has no DSP. M4, M7 and M33 all do.
4. **No ARMv8-M.** The 803 `bxns`, `blxns`, `tt` and `ttat` hits fit chance decoding, not code. BXNS and BLXNS are two 16-value families of 16-bit encodings, 32 of 65 536, or 0.05%. The main image has 803 of 2 033 838 decoded instructions, or 0.04%. `sg` (secure gateway, which every TrustZone image needs) appears zero times, and the loader has no ARMv8-M instruction at all.
5. **FPv5 additions are noise.** The 165 VSEL, VMAXNM and VRINT hits include `vselvs.f16` (`0x00153d3c`) and `vmaxnm.f16` (`0x00163216`). No Cortex-M core has half-precision FP, so those decodes come from data. The loader has none of them. They are about 0.008% of the image, so they do not establish an FPv5 FPU.

Advanced SIMD (NEON) appears in the main image at 6 885, including `vpmax`/`vpmin`, `vcge.f32` on D registers, and integer-typed forms. No Cortex-M core implements NEON, so these are data decodes. For example, `vtbl.8` at `0x00000416` cannot run on an M-profile core, so the decode is data.

## Why M7 and M33 are not picked

- **M7:** it has a double-precision FPU, but nothing in the image uses double precision. An M7 would run this code, so the ISA evidence cannot exclude it. M4F is the conservative choice, and the hardware check below settles it.
- **M33:** no ARMv8-M instructions are found (see point 4), and no secure gateway exists.

## Kinetis path (supporting, not relied on)

The source path `HWM\core\garminos\processor\kinetis\k8x\hwm_clock.c` and `hwm_dma.c` (from R3, `docs/re/subsystems.md`) suggests an NXP Kinetis K8x part. My understanding is that the Kinetis K80 family is Cortex-M4F, but I have not checked that against NXP's datasheet. This agrees with the decision, but the decision rests on the image.

## Open items

1. **Confirm the core on hardware (Phase 0, owner step; not a blocker for this decision).** Read `SCB->CPUID` over SWD. Cortex-M4 reads `0x410FC24x`. Cortex-M7 reads `0x411FC27x`. Any other value, or an M33, changes the target.
2. **Install the target** before building firmware: `rustup target add thumbv7em-none-eabihf`. It is not installed on the worker-1 machine (checked with `rustup target list --installed`).
3. **Linear-sweep noise.** A sweep through data gives a noise floor. Use the counts for comparison, not as exact totals.

## Reproduce

```sh
env GCD_FIXTURES_DIR=/path/to/fixtures cargo run -q -p fr245-re -- --region 0x0505 --base 0x1ffc0000 isa
env GCD_FIXTURES_DIR=/path/to/fixtures cargo run -q -p fr245-re -- --region 0x02bd --base 0 isa
```

The loader case is pinned by a fixture test (`tools/re/tests/cli.rs`, `isa_scan_of_the_loader_is_single_precision_only`).
