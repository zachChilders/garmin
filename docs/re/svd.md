# Draft SVD for the main MCU (P2-4)

**Status: UNVERIFIED ON HARDWARE.** The draft is built from static analysis and recall. Nothing
was read from a watch, and no register name is confirmed.

**Chip identity (C3): NXP Kinetis K-series, most likely K28F, is a HYPOTHESIS.** The peripheral
bases below follow the K-series map as recalled. They are not checked against the NXP reference
manual. The owner-run `SIM_SDID` read at `0x40048024` (checkpoint C-C3) is the first check; a
different family retires the map. See `docs/re/cpu-target.md`, *Chip identity*.

File: `svd/fr245-main.svd`. Check (no hardware):

```sh
GCD_FIXTURES_DIR=<fixtures> cargo test -p fr245-re --test svd
```

The test parses the file with `svd-parser`, the parser `svd2rust` uses, and checks that
registers within each peripheral do not overlap. It does not check addresses or names.

## Inclusion rule

A peripheral is in the draft if one of these holds:

1. **Candidate from the access sweep.** It is an aligned base with at least 10 accesses in
   `docs/re/peripherals.md` (main image, linear sweep).
2. **Clock, power or flash block from the loader or the clock notes.** It appears in
   `docs/re/clock-init.md` with store sites, or it is the FTFE flash controller with loader
   accesses (`docs/re/0505-loader.md`). Blocks in this group can have fewer than 10 accesses.
3. **Architectural.** SysTick, NVIC and SCB are ARMv7-M blocks, not chip-specific.

Each chip-specific entry says in its description how many accesses or store sites support it,
and that it is a Kinetis hypothesis, unverified. The `<cpu>` element is an assumption where
noted in the file.

## What is in the draft

- **Named by Kinetis hypothesis (recall, unverified):** MCG, GPIO, PIT, EDMA, SIM, SIM_SCGC
  (at `0x40048000`, with SIM offsets `0x28` and `0x54` from `clock-init.md`), QSPI, SMC, PMC,
  OSC and FTFE.
- **`SIM_SCGC` page `SDID` (`0x40048024`):** the identification register, the only register
  the C-C3 read targets. It is a candidate, not a confirmed name.
- **Unidentified:** `UNID_<base>` for the other sweep candidates. The name is a placeholder.
- **Architectural (ARMv7-M):** SysTick, NVIC (`ISER0`, `ICER0`, `ISPR0`, `ICPR0`, `IABR0`,
  `IPR0`) and SCB (with VTOR at `SCB+0x8`).
- **CPU:** Cortex-M4 with FPU, from the F0 decision in `docs/re/cpu-target.md`. `nvicPrioBits` is
  set to 4 as an assumption, not established for this chip.
- **Registers:** one entry per observed offset, named `REG_<offset>`. Fields are not known, so
  none are written. Widths come from the access pattern (8, 16 or 32 bits). The test rejects
  overlaps.

## FTFE (Kinetis flash controller)

FTFE at `0x40020000` is **included** (rule 2). The loader accesses it: byte loads and stores at
`0x40020000`, 32-bit stores at `0x40020004` (4 sites) and `0x40020008` (1 site). Those offsets
match the flash-command pattern that the reviewer described (FSTAT at 0, FCCOB at 4 and 8).
This is evidence from the loader only. The main-image sweep in `docs/re/peripherals.md` did not
show it, and the draft does not claim the main image uses it.

## What is not in the draft, and why

- **Other sweep candidates with fewer than 10 accesses**, unless rule 2 applies. The linear
  sweep's data-as-code noise dominates at that count.
- **Load base.** The SVD uses absolute peripheral addresses from literal loads, so it does not
  depend on the 0x02bd load base. C1 (`e0f121f`) corrected that base to `0x3000`, and the SVD
  is unaffected by the change.

## Next (owner or later task)

1. Replace `REG_<offset>` names with datasheet names once the chip is identified (C0b).
2. Add fields where a read or write pattern is clear.
3. Confirm each base on the spare watch (checkpoint C-P2-4).
4. Read `SIM_SDID` and decode the chip identity first (checkpoint C-C3). Do not regenerate the
   PAC from this SVD until that read has been recorded.
