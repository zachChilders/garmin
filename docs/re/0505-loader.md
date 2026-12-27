# RE notes: 0x0505 loader image

Source: region `0x0505` of `Forerunner245_1370.gcd` (37 120 bytes, `0x9100`).
All numbers come from `tools/re` on the merged `main`:

```
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 vectors
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 pools --cap 1000 --sites 1000
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 strings
```

The image is not committed. Addresses, counts and short strings only.

Method limit: `pools` is a linear Thumb sweep (14 939 instructions) that matches
`ldr Rt, [pc, #imm]` only. Data inside the image is decoded as code, so a few loads
may be spurious. Nothing here is a data-flow result.

## Image and vector table

- Linked at `0x1ffc0000`, ending at `0x1ffc9100`.
- Initial SP `0x1ffeb080`. This is the SP recorded in `docs/plan.md` for this file.
- Reset handler `0x1ffc01f1` (Thumb). Entry `0x1ffc01f0` lies inside the image.
- Vector entries 2-6, 11, 12, 14 and 15 all hold `0x1ffc7f65` (Thumb, so the handler
  is at `0x1ffc7f64`). Probably one default handler. Not decoded yet.
- Entries 7-10 and 13 are zero, so those vectors are unused.

## Literal loads by range

829 literal loads resolve inside the image. Grouped by the value each load produces:

| Value falls in | Distinct values | Load sites |
|---|---|---|
| this image (`0x1ffc0000`-`0x1ffc9100`) | 113 | 156 |
| code space `0x00000000`-`0x1fffffff`, outside the image | 127 | 356 |
| SRAM space `0x20000000`-`0x3fffffff` | 29 | 95 |
| peripheral space `0x40000000`-`0x5fffffff` | 43 | 181 |
| external RAM `0x60000000`-`0x9fffffff` | 3 | 4 |
| external device `0xa0000000`-`0xdfffffff` | 2 | 2 |
| system space `0xe0000000`-`0xffffffff` | 6 | 35 |

The ranges use the generic ARMv7-M map. The chip's own map is not confirmed. The SP
`0x1ffeb080` sits in the code-space range, but this chip uses that range as RAM.

## Peripheral addresses

43 distinct values in `0x40000000`-`0x5fffffff`. The five with the most load sites:

| Address | Load sites | First load site |
|---|---|---|
| `0x40064000` | 39 | `0x1ffc1f6c` |
| `0x400a1000` | 19 | `0x1ffc46d0` |
| `0x40047000` | 17 | `0x1ffc2020` |
| `0x400da000` | 16 | `0x1ffc332c` |
| `0x40008000` | 9 | `0x1ffc0a12` |

The peripheral each address belongs to is not identified yet. That needs the SVD
work in Phase 2.

`0x42c80000` appears once (`0x1ffc0990`). It lies in the bit-band alias range
`0x42000000`-`0x43ffffff`.

Three constants in the peripheral range look like data, not register addresses:

- `0x5af05af0`: 2 sites (`0x1ffc3750`, `0x1ffc37e6`).
- `0x5f3759e1`: 2 sites (`0x1ffc58fa`, `0x1ffc5e46`). Close to the fast inverse-square-root constant `0x5f3759df`, but not that value, so its meaning is unknown.
- `0x4b679301`: 1 site (`0x1ffc4d8c`).

## System space

These match standard Cortex-M blocks by address (not yet confirmed on this chip):

| Address | Load sites | Block |
|---|---|---|
| `0xe000e010` | 3 | SysTick control and status |
| `0xe000e100` | 13 | NVIC |
| `0xe000ed00` | 11 | SCB |
| `0xe000ed14` | 1 | SCB configuration and control |
| `0xe000edf0` | 6 | Debug halting control and status |

`0xf0402b00` appears once (`0x1ffc4d84`) and is not identified.

## Strings

Two runs pass the default filter (six or more bytes, with four lowercase letters in a row):

- `Forerunner 245` at `0x1ffc907a`: the product name.
- `scaciC` at `0x1ffc327d`: probably code bytes, not text.

## VTOR, app jump and flash-controller writes (R4)

Two new subcommands, `stores` and `branches`, in `tools/re/src/flow.rs`. They track
register values along the linear Thumb sweep, for at most 64 instructions after each
write. A linear sweep does not follow control flow, so every hit below is a candidate
with its address, not a data-flow result.

```
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 stores
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 branches
```

### VTOR write: found

- **Store at `0x1ffc3262`:** `str r3, [r4, #8]`. The base register holds `0xe000ed00`,
  so the store goes to VTOR `0xe000ed08`.
- **Value stored: `0x1ffc0000`.** This is the loader's own base, not the application's base
  `0x00000000`. Both values come from literal loads at `0x1ffc325e` and `0x1ffc3260`.
- The `bpl` at `0x1ffc324c` falls through to the store, so the store runs on both paths of
  that branch. Whether that function runs during boot is not verified yet.
- Only one store to `0xe000ed08` appears in the sweep.

### App jump: not found

- 52 register branches (`bx` or `blx` on a register) appear, plus 173 returns through `lr`.
- Literal-valued targets: `bx r0` at `0x1ffc0204` to `0x1ffc3231`, which is inside the loader.
  Two `blx` to `0x40064000`, which is a peripheral address and not code. None of the literal
  targets falls in the application range (`0x00000000`-`0x004d8000`).
- Two sequences load a value from memory, then branch on it: `ldr r3,[r3]`, `ldr r3,[r3]`,
  `bx r3` at `0x1ffc0b40`-`0x1ffc0b42`, and `ldr r3,[r3,#4]`, `bx r3` at
  `0x1ffc0b4c`-`0x1ffc0b4e`. The base words come from literal-pool entries that the
  linear sweep decodes as code, so their values are unknown. These look like calls through
  a table, not a jump to the application. Not confirmed.
- The "load SP, then `bx`" pattern from the plan does not appear with a known application
  address. No `msr msp` before a branch to the application was found.

### Flash-controller writes: stores found, block not identified

Every candidate block has stores in this region. Counts are candidate store sites from the
sweep, not confirmed flash writes:

| Block | Candidate store sites |
|---|---|
| `0x40064000` | 43 |
| `0x400a1000` | 38 |
| `0x40047000` | 8 |
| `0x400da000` | 57 |

Which of the four is the flash controller is not identified. That needs the SVD (Phase 2).
The `0x40064000` block has byte stores in one cluster around `0x1ffc1f78`-`0x1ffc1fa0`, which
is also where its first literal load is. That is consistent with a register sequence but does
not establish it.

## Next

1. Confirm the VTOR write at `0x1ffc3262` is on the boot path: find callers of its function.
2. Identify the peripherals behind `0x40064000`, `0x400a1000`, `0x40047000` and `0x400da000` (SVD, Phase 2).
3. Decode the default handler at `0x1ffc7f64`.
4. Resolve the table-based branches at `0x1ffc0b42` and `0x1ffc0b4e`: find what fills the table, and whether it holds an application address.
