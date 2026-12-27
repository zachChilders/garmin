# RE notes: main app clock and power init (P2-5)

**Status: the ordered init sequence is UNRESOLVED.** Static analysis only.
UNVERIFIED ON HARDWARE. Nothing was run on a watch.

## 1. Reset entry: the stock reset vector looks wrong

- The app's reset vector is `0x000031f1` (Thumb), so the entry is `0x31f0`.
- `0x31f0` does not start a function. The instruction at `0x31e0` is a tail branch
  (`b.w 0x3668`), and the function at `0x31e4` starts with `push {r4, lr}`. `0x31f0`
  is four bytes into that function's body (`cmp r2, #1`, `str r3, [r0, #0x14]`, `bls`).
- A reset handler does not normally start in the middle of a function. So either the
  reset vector is not `0x31f1`, or the base is not `0x00000000`. The base comes from
  the vector-table scoring in `docs/re/02bd-header.md`. That scoring is weak evidence
  on its own, because it counts Thumb-looking words, and small values are common.
- Which is more likely: the reset vector assumption. The base scoring counted 58 Thumb
  entries inside the image, which fits base 0, but it does not show the reset entry is
  correct. Test the reset vector first, for example by reading the stock vector table on
  hardware (owner checkpoint C-P2-5).
- `reach` from `0x31f1` covers 95 instructions, 4 function entries and 3 direct calls,
  with no clock or power register access.

## 2. Stores to clock, oscillator and power blocks (unordered)

Source: `tools/re --region 0x02bd --base 0 stores` (register values tracked along a
linear sweep, so each hit is a candidate). A store is listed only when its base is
known, so this is not a complete list.

The block names come from the Kinetis K-series memory map as recalled from memory
(`tools/re`'s `CLOCK_POWER_BLOCKS`). They are not checked against the reference manual.

| Block (recalled) | Base | Store sites (candidates) |
|---|---|---|
| MCG, clock generator | `0x40064000` | 47 |
| SIM, system integration and clock gates | `0x40048000` | 12 |
| SMC, power mode control | `0x4007e000` | 7 |
| OSC, crystal oscillator | `0x40065000` | 4 |
| PMC, power management | `0x4007d000` | 1 |
| VTOR (`0xe000ed08`) | | 1 |

Full list of store site, effective address and block (addresses only):

```
0x00006d6a  0x40064001  MCG
0x00006d78  0x4006400d  MCG
0x0000724e  0x4007e001  SMC
0x00007250  0x4007e002  SMC
```

The remaining sites are in `target/p2-5-clock-stores.txt` in the operator's workspace
(regenerate with `tools/re --region 0x02bd --base 0 stores`). The list is kept out of the
repo because it is long and is a derived listing of the image.

**Correction to R4.** `docs/re/0505-loader.md` and `tools/re`'s `FLASH_BASES` treated
`0x40064000` as a flash-controller candidate. On the recalled Kinetis map it is MCG, the
clock generator. The flash controller on that map (FTFE) is at `0x40020000`, which is
not in `FLASH_BASES`. So the R4 flash candidate list should be read with that in mind.

## 3. Ordered init sequence: UNRESOLVED

No ordered sequence of (address, value, meaning) is given. The writes above are
unordered, and their values are not resolved. The earlier unverified loader note
(`docs/re/handoff.md`) reports no clock-controller write that is clearly on the path
from the reset vector. Until the reset entry is settled (section 1), any order would be
a guess.

Unknowns, marked rather than guessed:

| Item | Status |
|---|---|
| Real app entry at boot | Unknown. Reset vector suspect (section 1) |
| Oscillator and crystal setup | Unknown |
| MCG mode transitions and PLL setup | Unknown |
| Core and bus dividers (SIM clock dividers) | Unknown |
| Peripheral clock enables (SIM clock gates) | Unknown |
| PMC or SMC power-mode writes | Unknown |
| PMIC or regulator writes (external) | Unknown. None identified |

## 4. Checkpoint

`C-P2-5` in `docs/checkpoints.md`: the owner captures a post-boot register snapshot of the
clock, oscillator, power and SIM blocks over SWD, and checks the stock reset vector. That
is what resolves sections 1 and 3. Agents do not run it.

## Reproduce

```sh
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x02bd --base 0 reach
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x02bd --base 0 disasm --addr 0x31d0 --count 24
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x02bd --base 0 stores
```
