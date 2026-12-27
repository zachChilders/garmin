# Loader to app handoff state (P2-2)

**Status: static analysis only. UNVERIFIED ON HARDWARE.** Nothing was run on a watch.

This note lists what the stock loader (region `0x0505`, linked at `0x1ffc0000`) leaves
for the application (region `0x02bd`, linked at `0x00000000`). It is what
`crates/fw`'s reset handler may and may not assume. Each row gives evidence, or says
"unknown".

Method: `tools/re` subcommands `reach` (reachable code from the reset vector) and
`handoff` (SP writes, system-register writes, interrupt-state changes):

```sh
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 handoff
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 reach
```

The trace follows direct branches and calls, and resolves `bx`/`blx` through a literal
load on the same path. It does not follow the 60 unresolved indirect sites recorded in
`docs/re/loader-verify.md`. So "reachable" means reachable in the static graph, not
proven on the boot path.

## Summary

| Item | Value the loader leaves | Evidence | Confidence |
|---|---|---|---|
| VTOR | `0x1ffc0000` (the loader's own base) | store `str r3, [r4, #8]` at `0x1ffc3262`; base `0xe000ed00`, value from literals at `0x1ffc325e`, `0x1ffc3260` | Static. Runs before the jump: unknown |
| SP | `0x1ffeb080` (loader's stack), not the app's | `ldr.w sp, [pc, #8]` at `0x1ffc01fe`, literal `0x1ffeb080` | Static. Only SP write on the reachable path |
| CONTROL | `0` (thread mode, MSP) | `mov.w r0, #0` at `0x1ffc01f2`, `msr CONTROL, r0` at `0x1ffc01f6` | Static |
| PRIMASK / interrupts | disabled at entry (`cpsid i` at `0x1ffc01f0`). 16 `cps` changes and 10 `msr PRIMASK` writes are reachable, with values not resolved | `handoff` output | Static. State at the jump: unknown |
| Clocks and PLLs | unknown | no identified clock-controller register | Unknown |
| Peripherals left initialized | unknown | stores exist to four candidate blocks (R4), none identified | Unknown |
| Jump instruction address | unknown | P2-1 found no jump to the app range | Unknown |

## VTOR

- `str r3, [r4, #8]` at `0x1ffc3262` writes `0x1ffc0000` to VTOR (`0xe000ed08`).
- That is the loader's own vector table, not the app's (`0x00000000`). Nothing in the
  reachable code writes VTOR to `0x00000000`.
- Whether this store runs before the jump is unknown. The store is in the reachable set,
  but the jump is not located.
- **Consequence for `crates/fw`:** the reset handler must set VTOR to its own table
  before enabling interrupts. Do not assume VTOR has a useful value at entry.

## SP

- The reachable path has one SP write: `ldr.w sp, [pc, #8]` at `0x1ffc01fe`, which loads
  `0x1ffeb080`. That is the loader's stack top, the value in `docs/plan.md` for this file.
- No `mov sp`, `msr msp` or `ldr sp` appears on any other reachable path.
- The app's initial SP (word 0 of its vector table, `0x2001b330` in the plan) is not loaded
  anywhere in the reachable code. The source of SP at the app's entry is unknown.
- **Consequence for `crates/fw`:** the reset handler sets SP itself, as the hardware does
  from the vector table. Do not assume the loader's SP is valid for the firmware.

## CONTROL and PRIMASK

- The reset stub clears CONTROL: `mov.w r0, #0` then `msr CONTROL, r0`. CONTROL is 0 at
  the loader's entry, which means privileged thread mode on the main stack.
- Interrupts are disabled at loader entry (`cpsid i` at `0x1ffc01f0`).
- Reachable code has 16 `cps` changes: 15 `cpsid i` and one `cpsie i` (at `0x1ffc39cc`).
  It also has 10 `msr PRIMASK, rN` writes (undecoded by capstone, so the `handoff` tool
  names the register but not the value). Which of these runs before the app jump, and the
  value each one writes, is unknown.
- Scope of these counts: the numbers above are for the reachable set only. Whole-image
  linear-sweep counts are different. A reviewer's whole-image count was 3 `cpsie i` and 14
  `msr PRIMASK` sites. That count was not reproduced in this note.
- **Consequence for `crates/fw`:** the reset handler sets PRIMASK and CONTROL explicitly
  rather than inheriting them.

## Clocks, PLLs and peripherals

- No clock-controller register is identified. The four flash-controller candidate blocks
  from R4 (`0x40064000`, `0x400a1000`, `0x40047000`, `0x400da000`) are written by the loader,
  but their identity is not established (see `docs/re/0505-loader.md`).
- **Consequence for `crates/fw`:** do not assume any clock, PLL or peripheral is running or
  configured. The firmware brings up its own clocks. This is the conservative assumption.

## Jump instruction

- P2-1 found no jump into the application range. The resolved `bx r0` at `0x1ffc0204` goes
  to the loader's own code at `0x1ffc3230`.
- The two table-loaded `bx r3` sites (`0x1ffc0b42`, `0x1ffc0b4e`) are candidates only.
  Neither is confirmed.
- The address of the jump is unknown.

## What `crates/fw` may assume

Nothing from the loader except:

1. The image is entered at its reset vector with the Thumb bit set.
2. Interrupts are disabled at entry (`cpsid i` is the first instruction of the reset path).

Everything else in the table above is set by the reset handler itself: VTOR, SP, CONTROL,
PRIMASK, clocks, and peripherals.

## Limits

- Static analysis. The reachable set excludes the unresolved indirect sites, so the
  handoff state might differ on paths the trace does not follow.
- Constants built with `movw`/`movt` or arithmetic on the path are not tracked for SP or
  VTOR. The `handoff` output lists register writes, not values, except for literal loads.

## Checkpoint

Owner-run, not executed by agents: C-P2-2 in `docs/checkpoints.md`. It records VTOR, SP,
CONTROL and PRIMASK on the spare watch at the first instruction after the loader's jump.
