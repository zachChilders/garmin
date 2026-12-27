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

## Not in this note

- Jump-to-application and flash-write candidates. An earlier revision of the tool
  reported them. The merged tool does not, so the earlier figures are dropped here
  and not claimed. Adding a branch or candidate subcommand would be a separate task.

## Next

1. Find the boot code that sets VTOR or copies the vector table, if any.
2. Identify the peripherals behind `0x40064000`, `0x400a1000`, `0x40047000` and `0x400da000` (SVD, Phase 2).
3. Decode the default handler at `0x1ffc7f64`.
4. Check which loads of the peripheral addresses are stores to flash-controller registers, by reading the code around them.
