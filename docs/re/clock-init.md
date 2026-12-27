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
- The other vector entries do not land on function entries either. Entries 2 to 6, 11,
  12 and 15 point at a regular 12-byte stride (`0xa0a0`, `0xa0ac`, `0xa0b8`, `0xa0c4`,
  `0xa0d0`, `0xa0dc`). The targets are mixed. `0xa0ac` is a `pop` epilogue, `0xa0b8` is a tail `b`,
  `0xa0c4` is mid-function (`cmp`), `0xa0dc` is mid-function (`strh.w`), and `0xa0a0` and
  `0xa0d0` are not instruction starts at all. They are not uniform `ldr`/`bl` stubs. The
  mix of epilogues, tail branches and mid-instruction targets is what makes base 0
  suspect. Reviewer-opus noted the same thing on an earlier head.
- So two things are suspect: the reset word, and the base. Test both first, for example by
  reading the stock vector table on hardware (owner checkpoint C-P2-5).
- `reach` from `0x31f1` covers 95 instructions, 4 function entries and 3 direct calls,
  with no clock or power register access.

## Load base is suspect

`docs/re/02bd-header.md` (R2) concluded load base `0x00000000`. That conclusion rests on
the vector table: 58 Thumb entries inside the image. Two things weaken it:

- All base-0 vector targets miss function entries. Entries 2 to 6, 11, 12 and 15 sit on a
  12-byte stride (`0xa0a0`, `0xa0ac`, `0xa0b8`, `0xa0c4`, `0xa0d0`, `0xa0dc`). They decode as an
  epilogue (`0xa0ac`, `pop`), a tail branch (`0xa0b8`, `b`), mid-function code, or land
  inside a multi-byte instruction (`0xa0a0`, `0xa0d0`). Reviewer-opus noted the same.
- The reset vector `0x31f1` lands mid-function (section 1).

So R2's base-0 result is unconfirmed. Nothing else in this note depends on it being right,
but anything built for the watch does. Owner checkpoint `C-P2-5b` confirms the base and the
vector table over SWD before any image built by `crates/fw` or the xtask build-update is
flashed.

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

Columns: store site, effective address, block. 72 sites in total.

```
0x00006d6a 0x40064001 MCG
0x00006d78 0x4006400d MCG
0x0000724e 0x4007e001 SMC
0x00007250 0x4007e002 SMC
0x00007274 0x4007e001 SMC
0x00007276 0x4007e002 SMC
0x00007374 0x4007e001 SMC
0x00007376 0x4007e002 SMC
0x0001201e 0x40064001 MCG
0x0001202e 0x40064000 MCG
0x00012036 0x40064005 MCG
0x0001203e 0x40064001 MCG
0x000120a8 0x40064000 MCG
0x000120b0 0x40064005 MCG
0x000120b8 0x40064001 MCG
0x000120d0 0x40064001 MCG
0x000120f8 0x40064001 MCG
0x00015b70 0x40048028 SIM
0x000161ea 0x40048040 SIM
0x00016356 0x4007e000 SMC
0x0001636c 0xe000ed08 VTOR
0x00016456 0x4007d002 PMC
0x000170b6 0x4004803c SIM
0x00017144 0x4004803c SIM
0x0001764a 0x4006400c MCG
0x000176a8 0x40064008 MCG
0x000176b8 0x40064001 MCG
0x000176c4 0x40064000 MCG
0x000176f0 0x40064001 MCG
0x00017708 0x40064004 MCG
0x00017718 0x40064005 MCG
0x00017724 0x40064004 MCG
0x00017758 0x40065000 OSC
0x00017764 0x40065000 OSC
0x0001776c 0x40065002 OSC
0x0001777a 0x40064001 MCG
0x000177ae 0x40065000 OSC
0x000177b6 0x40064001 MCG
0x00017824 0x40064003 MCG
0x00017834 0x40064000 MCG
0x0001783e 0x40064003 MCG
0x0001784e 0x40064003 MCG
0x00017882 0x40064003 MCG
0x00017898 0x40064000 MCG
0x000178a6 0x40064003 MCG
0x000178bc 0x40064003 MCG
0x000178e8 0x40064001 MCG
0x000178f8 0x40064003 MCG
0x00017908 0x40064000 MCG
0x00017912 0x40064003 MCG
0x0001792c 0x40064003 MCG
0x0001794a 0x40064005 MCG
0x00017958 0x40064001 MCG
0x0001796e 0x40064003 MCG
0x00017986 0x40064000 MCG
0x00017990 0x40064003 MCG
0x000179b6 0x40064001 MCG
0x000179c4 0x40064000 MCG
0x000179d8 0x40064005 MCG
0x000179ec 0x40064005 MCG
0x00017a04 0x40064001 MCG
0x00017a10 0x40064000 MCG
0x00017a24 0x40064005 MCG
0x00017ab2 0x40064004 MCG
0x00017bd4 0x4004803c SIM
0x00017be4 0x4004803c SIM
0x00017bf6 0x40048040 SIM
0x00017c2c 0x40048040 SIM
0x0001822a 0x4004802c SIM
0x000185b8 0x40048054 SIM
0x0001871c 0x4004802c SIM
0x00018776 0x4004802c SIM
```

Regenerate with `tools/re --region 0x02bd --base 0 stores`, then keep the lines whose block
is MCG, SIM, SMC, OSC, PMC or VTOR. The list is addresses only, not image bytes.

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
