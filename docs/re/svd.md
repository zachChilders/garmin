# Draft SVD for the main MCU (P2-4)

**Status: UNVERIFIED ON HARDWARE.** The draft is built from static analysis and recall. Nothing
was read from a watch, and no register name is confirmed.

File: `svd/fr245-main.svd`. Check (no hardware):

```sh
GCD_FIXTURES_DIR=<fixtures> cargo test -p fr245-re --test svd
```

The test parses the file with `svd-parser`, the parser `svd2rust` uses, and checks that
registers within each peripheral do not overlap. It does not check addresses or names.

## What is in the draft

- **Candidate peripherals from `docs/re/peripherals.md` (P2-3):** the aligned bases with at least
  10 accesses, plus the candidate blocks named in `docs/re/0505-loader.md`.
- **Named by hypothesis:** MCG, GPIO, PIT, EDMA, SIM, SIM_SCGC (at `0x40048000`), QSPI. The names
  come from the Kinetis K-series map (recall) and the reviewer's cross-reference. Each description
  says so.
- **Unidentified:** `UNID_<base>` for the other bases. The name is a placeholder.
- **Architectural (ARMv7-M, not chip-specific):** SysTick, NVIC (first registers) and SCB, with
  VTOR at `SCB+0x8`.
- **Registers:** one entry per observed offset, named `REG_<offset>`. Fields are not known, so
  none are written. Widths come from the access pattern (8, 16 or 32 bits). Where two observed
  accesses overlap, the wider or the one the access pattern supports is kept, and the test
  rejects overlaps.

## What is not in the draft, and why

- **FTFE (Kinetis flash controller) at `0x40020000`.** Not included. The linear sweep found no
  accesses to `0x40020000`. The only nearby block is `0x40021000`, with 5 accesses at offsets
  `0x0` and `0x1f`, which is not enough to name a block. Nothing here confirms or rules out an FTFE.
- **Blocks with fewer than 10 accesses.** Left out, because the linear sweep's data-as-code noise
  dominates at that count.
- **Load base.** The SVD uses absolute peripheral addresses from literal loads, so it does not
  depend on the 0x02bd load base, which P2-5 flags as suspect.

## Next (owner or later task)

1. Replace `REG_<offset>` names with datasheet names once the chip is identified (C0b).
2. Add fields where a read or write pattern is clear.
3. Confirm each base on the spare watch (checkpoint C-P2-4).
