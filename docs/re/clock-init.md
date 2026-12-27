# RE notes: main app clock and power init (P2-5)

**Status: BLOCKED. No ordered clock or power register sequence has been extracted.**
Static analysis only. UNVERIFIED ON HARDWARE. Nothing was run on a watch.

## What the spec needs

An ordered register-write list (address, value, meaning) for the main app's early
init: oscillator and PLL, core and bus dividers, peripheral clock enables, and any PMIC
or regulator writes. Unknowns must be marked.

## What the static trace shows

Method: `tools/re` `reach` and `disasm` on region `0x02bd`, base `0x00000000`:

```sh
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x02bd --base 0 reach
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x02bd --base 0 disasm --addr 0x31f0 --count 200
```

- The app's reset vector is `0x000031f1` (Thumb), so the entry is `0x31f0`.
- The code at `0x31f0` is not a reset stub. It begins `cmp r2, #1; str r3, [r0, #0x14]; bls`,
  which looks like the middle of a function. Either the vector points into a function,
  or the entry is reached some other way. This is not resolved.
- `reach` from the reset vector covers 95 instructions, 4 function entries and 3 direct
  calls into the image. It resolves no indirect branches. Its literal loads are not
  clock-controller addresses.
- The loader does not hand off to `0x31f0` on any statically located path (`docs/re/handoff.md`).
  P2-1 found no jump into the app range.

## Unknown (marked, not guessed)

| Item | Status |
|---|---|
| App entry actually executed at boot | Unknown. Reset vector points mid-function |
| Oscillator and PLL configuration | Unknown. No clock-controller register identified |
| Core and bus dividers | Unknown |
| Peripheral clock enables | Unknown |
| PMIC or regulator writes | Unknown. No PMIC block identified |
| Where the clock init lives, if not at reset | Unknown |

## What would unblock this

1. Find the code that runs before the app's main loop. Candidates: a function the app
   calls first from a real init path, or a function reached through the 60 unresolved
   indirect sites in `docs/re/loader-verify.md`.
2. Identify the clock-controller block. The four candidate blocks in `docs/re/0505-loader.md`
   are not identified, and one of them may be the RCC.
3. Confirm the app entry on hardware. That is an owner-run checkpoint, not a static task.

## Not claimed

No register list is given here. The `disasm` output is in the operator's `target/`
directory, not in the repo.
