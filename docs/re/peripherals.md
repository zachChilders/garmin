# Main-MCU peripheral identification (P2-3)

**Status: static analysis only. UNVERIFIED ON HARDWARE.** Nothing was read from a watch.
Every peripheral type below is a hypothesis from access patterns. Confidence is low unless
stated. Nothing here is a register map.

## Method

`tools/re` subcommand `periph` runs a linear Thumb sweep over the main image (region
`0x02bd`, linked at `0x00000000`). It tracks which register holds a peripheral address,
using the same register tracker as `stores` and `branches` (literal loads and `movw`/`movt`
pairs, valid for 64 instructions). Every `ldr`/`str` through a tracked register is counted
under that base. A store counts as read-modify-write (RMW) when its source came from an ALU
op within 4 instructions, and the same address was loaded within 8 instructions.

```sh
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x02bd --base 0 periph
```

Limits that matter here:

- A linear sweep decodes data inside code as instructions. Many bases in the raw output
  (for example `0x44444444`, `0x4ff0e92d`, `0x5fe06867`) are data, not peripherals. Only bases
  aligned to `0x100` and in the peripheral region are used below.
- The tracker follows no control flow. Accesses on the wrong path, or on paths where the base
  was set before the window, are missed or misattributed.
- No ISR correlation. The sweep does not map which interrupt handler touches which base.
- No datasheet was checked. The Kinetis cross-reference below is from recall of the NXP K-series
  memory map and is labelled as such. It is a hypothesis to test, not a source.

## Candidate bases

Filter: base aligned to `0x100`, at least 10 accesses. Counts are from the linear sweep.

| Base | Accesses (loads / stores) | RMW | Widths 8/16/32 | Offsets seen | Access pattern | Hypothesis | Confidence |
|---|---|---|---|---|---|---|---|
| `0x40064000` | 166 (119 / 47) | 39 | 164 / 2 / 0 | 0x0-0x6, 0x8, 0xc, 0xd | Byte registers, many RMW | Clock generator (MCG-type), per the Kinetis cross-reference below. The earlier GPIO guess is withdrawn | Medium (widths fit, not confirmed) |
| `0x400ac000` | 144 (63 / 81) | 7 | 17 / 15 / 112 | 0x0, 0xc, 0x2c, 0x34, 0x36, 0x38 | Mixed widths, store-heavy | Serial or display block (SPI, I2C, UART or LCD-type) | Low |
| `0x400da000` | 80 (21 / 59) | 6 | 0 / 1 / 79 | 30 distinct, most in 0x100-0x3b0 | 32-bit, store-heavy, banked | Multi-channel block with per-channel banks (DMA, PLL or display) | Low |
| `0x400a1000` | 63 (25 / 38) | 11 | 0 / 0 / 63 | 0x140-0x1bc, 0x184, 0x1a8-0x1bc | 32-bit banked above 0x140, RMW | Timer or clock block with per-channel banks | Low |
| `0x4003d000` | 62 (49 / 13) | 6 | 1 / 4 / 57 | 0x0-0x30 | Read-heavy, small offsets | Status or sensor-interface block | Low |
| `0x400ff000` | 53 (19 / 34) | 0 | 0 / 3 / 50 | 0x0-0x14, step 4 | Store-heavy register file, no RMW | Timer or counter bank | Low |
| `0x40037000` | 26 (14 / 12) | 0 | 0 / 0 / 26 | 0x0, 0xe0-0x138 | 32-bit, sparse, no RMW | Configuration table block | Low |
| `0x400a2000` | 23 (10 / 13) | 9 | 0 / 0 / 23 | 0x0, 0x30, 0xa0, 0xc4, 0x130 | Sparse 32-bit, RMW | Same family as `0x400a1000` (likely a related block) | Low |
| `0x4007c000` | 22 (4 / 18) | 0 | 22 / 0 / 0 | 0x0-0xb, step 1 | Byte array, sequential | Byte-wide array (segment RAM, pin table or LUT) | Low |
| `0x4003b000` | 19 (1 / 18) | 1 | 0 / 0 / 19 | 0x20-0x54 (18 distinct) | Store-heavy | Write-heavy configuration block | Low |
| `0x40032000` | 18 (2 / 16) | 0 | 4 / 6 / 8 | 0x0, 0x2-0x4, 0x8 | Mixed widths, store-heavy | Unclassified | None |
| `0x40047000` | 18 (9 / 9) | 8 | 1 / 0 / 17 | 0x0, 0x4 | Two 32-bit registers, RMW | Clock, power or reset control pair | Low to medium |
| `0x40008000` | 16 (14 / 2) | 1 | 0 / 0 / 16 | 0x4, 0x14, 0x24, 0x2c, 0x44 | Read-heavy, 32-bit | Status or timer block | Low |
| `0x40040000` | 13 (1 / 12) | 0 | 0 / 2 / 11 | 0x0, 0x4, 0x8, 0x20 | Store-heavy, mostly 32-bit | Write-heavy configuration block | Low |
| `0x400a0000` | 13 (8 / 5) | 5 | 0 / 0 / 13 | 0x0, 0x7c | RMW on two offsets | Unclassified | None |

Bit-band alias regions (`0x42000000`-`0x43ffffff`) also appear, at addresses such as
`0x428b4423` and `0x42xxxxxx`. Those values were not aligned to a peripheral base, so they are
not classified here.

## Kinetis cross-reference (hypotheses, from recall)

Labelled hypotheses. They come from recall of the NXP Kinetis K-series memory map, as a reviewer
pointed out. None is checked against a datasheet. Each row says how the access pattern fits.

| Base | Kinetis block (from recall) | Fit with the access pattern | Confidence |
|---|---|---|---|
| `0x40064000` | MCG (clock generator) | 8-bit registers (164 of 166 accesses are byte-wide), many RMW | Medium |
| `0x400ff000` | GPIO (port block) | 32-bit register file, store-heavy, offsets 0x0-0x14 in steps of 4 | Medium |
| `0x40037000` | PIT (periodic interrupt timer) | 32-bit, sparse, offsets in a 0x100-0x138 bank | Low to medium |
| `0x40008000` | eDMA (DMA controller) | 32-bit, read-heavy, offsets fit a per-channel layout | Low |
| `0x40047000` | SIM (system integration, clock gating) | Two 32-bit registers with RMW | Low to medium |
| `0x400da000` | QuadSPI, per the reviewer | 32-bit, store-heavy, banked at 0x100-0x3b0 | Low |

The reviewer's cross-reference also places the other candidates (SIM, GPIO, PIT and eDMA) by
offset. Those rows are consistent with the table above. Nothing here changes the flash-controller
finding: no Kinetis block in this list is a flash controller, and the reviewer did not claim one.

## What the table supports, and what it does not

- **Clock or reset control (`0x40047000`, low to medium).** Two 32-bit registers with 8 RMW
  sequences is the pattern a clock or power control pair would show. This is the most specific
  hypothesis, and it is still not established.
- **Flash controller.** None of the four candidate blocks named in `docs/re/0505-loader.md`
  (`0x40064000`, `0x400a1000`, `0x40047000`, `0x400da000`) is identified as the flash controller.
  `0x40064000` is now a clock-generator hypothesis, not a flash block. `0x400da000` is the
  closest match to a flash-interface role, if the reviewer's QuadSPI cross-reference holds. A
  QuadSPI controller drives external flash. That is still unconfirmed.
- **Timers, RTC, UART, SPI, I2C, PMIC, charger IO.** No base is identified as any of these.
  The serial and display hypotheses for `0x400ac000` are guesses from width and offsets.
- **Interrupt-driven behaviour.** Not analysed (see Limits).

## Next (not for agents)

1. Map each base to a vendor memory map and check the register offsets. Requires the chip identity from C0b.
2. Correlate accesses with interrupt handlers, using the vector table.
3. Confirm on hardware (checkpoint C-P2-3). Read the registers at each base over SWD in a known state.

## Checkpoint

Owner-run, not executed by agents: C-P2-3 in `docs/checkpoints.md`.
