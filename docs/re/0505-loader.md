# RE notes: region 0x0505 (loader image)

Source: region `0x0505` of the stock `Forerunner245_1370.gcd`, read from `$GCD_FIXTURES_DIR`.
Produced by `tools/re` (`cargo run -p fr245-re`). The tool's output is not committed:
it contains firmware-derived strings and per-instruction data. Addresses and counts
below are the only firmware-derived values recorded here.

Status: heuristic. The disassembly is a linear Thumb sweep with no data-flow analysis.
Every "candidate" below is a lead to check by hand, not a finding about behaviour.

## Image

- Size 37 120 bytes (`0x9100`), linked at `0x1ffc0000`, ending at `0x1ffc9100`.
- The payload length matches the descriptor's `binary_len`.
- Vector table, first 16 words:
  - `[00]` initial SP `0x1ffeb080`. This is the SP that `Forerunner245_1370.gcd` records in the plan.
  - `[01]` reset handler `0x1ffc01f1`, Thumb. Entry is `0x1ffc01f0`, inside the image.
  - `[02]`-`[06]`, `[11]`, `[12]`, `[14]`, `[15]` all point to `0x1ffc7f64` (Thumb). One shared handler, probably a default or fault handler. Not yet identified.
  - `[07]`-`[10]` and `[13]` are zero, so those vectors are unused.
- The vector table sits at the start of the image. The table is only read at reset if the vector-table base is moved here, which needs checking in the boot code (see Next).

## Memory ranges used

Literal-pool loads, grouped by the value each load produces. Ranges use the generic
ARMv7-M map, and the chip's own map is not yet confirmed:

| Loaded value falls in | Load sites | Distinct values |
|---|---|---|
| this image (`0x1ffc0000`-`0x1ffc9100`) | 156 | 113 |
| code space `0x00000000`-`0x1fffffff`, outside image | 356 | 127 |
| SRAM space `0x20000000`-`0x3fffffff` | 95 | 29 |
| peripheral space `0x40000000`-`0x5fffffff` | 181 | 43 |
| external RAM `0x60000000`-`0x9fffffff` | 4 | 3 |
| external device `0xa0000000`-`0xdfffffff` | 2 | 2 |
| system space `0xe0000000`-`0xffffffff` | 35 | 6 |

829 literal loads resolve inside the image. The SP value `0x1ffeb080` lies in the
code-space range of the generic map, but the chip uses that range as RAM, so the
"code space" row also covers RAM.

## Peripheral addresses

Peripheral addresses loaded from literals, with load-site counts (4 KB pages with
the most loads):

| Address | Load sites | First load site |
|---|---|---|
| `0x40064000` | 39 | `0x1ffc1f6c` |
| `0x400a1000` | 19 | `0x1ffc46d0` |
| `0x40047000` | 17 | `0x1ffc2020` |
| `0x400da000` | 16 | `0x1ffc332c` |
| `0x40008000` | 9 | `0x1ffc0a12` |

43 distinct peripheral addresses in total. `0x42c80000` appears once (loaded at
`0x1ffc0990`). It is in the `0x42000000`-`0x43ffffff` bit-band alias range, so it
is probably a bit-band access to a peripheral word.

We do not yet know which peripheral each address belongs to. That needs the SVD
work in Phase 2.

## Jump to application (candidates)

- `msr msp` occurs 0 times. The loader does not set the stack pointer itself, so any
  jump to an application image would not reset SP here.
- `bx`/`blx` through a register other than `lr`: 52 sites. 43 have a register writer
  within 16 instructions, and only 1 of those writers is a literal load.
- Literal-loaded targets outside this image that point into code space: 0 candidates.
  So no direct jump to a literal-loaded address outside the image was found.

The loader's indirect branches are computed, not loaded from a literal pool. The next
step is to trace the 43 writers, using the disassembly, and find where their values
come from (a table, RAM, or a computed address).

## Flash-write candidates (heuristic)

Stores within 12 instructions of a load of a peripheral address: 148 sites. The tool
prints the first 40 only. Examples, as load site -> store site:

- `0x1ffc0a4c` (loads `0x40021000`) -> `0x1ffc0a5e`, `strb`.
- `0x1ffc1f6c` (loads `0x40064000`) -> `0x1ffc1f78`, `strb`.
- `0x1ffc2020` (loads `0x40047000`) -> `0x1ffc2028`, `str`.
- `0x1ffc2294` (loads `0x40037000`) -> `0x1ffc2298`, `str.w` with offset `0x128`.

These are only places where a peripheral address is loaded close to a store. A real
flash write also needs the unlock sequence, an erase or program command, and a busy
wait, none of which is checked here.

## Strings

Printable runs of at least 6 bytes with four or more consecutive lowercase letters:
two hits. One is the product name `Forerunner 245` at `0x1ffc907a`. The other is
a code artefact. The string filter is noisy, so treat it as a lead generator.

## Limits

- Linear sweep: data inside the image is decoded as code, so some instructions are
  not real.
- A literal load is matched only in the `ldr Rt, [pc, #imm]` form.
- The register writer search is limited to 16 instructions and ignores control flow.
- The memory map is generic ARMv7-M. The chip's real map is unknown.

## Next

1. Find the boot code that sets VTOR or copies the vector table, if any.
2. Trace the 43 `bx`/`blx` writers and record where each value comes from.
3. Identify the peripheral behind `0x40064000`, `0x400a1000`, `0x40047000` and `0x400da000` (SVD, Phase 2).
4. Confirm or reject the flash-write candidates by reading the code around them.
