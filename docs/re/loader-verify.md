# Loader integrity check: does the 0x0505 loader verify the app before it runs it?

**Status: static analysis only. UNVERIFIED ON HARDWARE.** Nothing here was run on a watch.

## Verdict

**No integrity check found on the statically reachable boot path.** The loader
does not compare a computed hash, CRC or signature of the 0x02bd image against a
value it holds, on any path the static trace can reach from reset. The search is
**not exhaustive**: 60 indirect branches are unresolved (table branches and a
register dispatch cluster), and the trace does not reach the application jump
itself. A check could sit behind one of those sites.

This verdict matters for the project's viability question. A replacement image
that changes the 0x02bd bytes, or whose checksum fields are wrong, is not rejected
by the loader on the paths traced here. Whether the stock updater checks the image
before writing it (outside the loader) is a separate question not answered here.

## Method

Tool: `tools/re`, subcommand `reach`. It is a recursive-descent trace over Thumb code,
starting at the reset vector of region `0x0505` (linked at `0x1ffc0000`):

```sh
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 reach
```

The trace follows direct branches, conditional branches, `cbz`/`cbnz`, and direct
calls (`bl`, `blx #imm`). It stops at returns and at `tbb`/`tbh`, `ldr pc`, `bx rN`
and `blx rN` when `rN` is not known. A `bx`/`blx` is resolved only when the register
was loaded from a literal pool by the instruction just before it on the same
straight-line path. Instructions capstone cannot decode are stepped over by width
(23 sites, all 32-bit system-register or barrier-class encodings).

The implementation has host tests in `tools/re/src/cfg.rs` (straight-line code,
unconditional and conditional branches, backward branches, register branches,
a literal-resolved `bx`, and undecodable wide instructions).

## Reachable code (static)

| Quantity | Value |
|---|---|
| Entry (reset, Thumb bit cleared) | `0x1ffc01f0` |
| Reachable instructions | 7 669 |
| Function entries | 214 |
| Direct calls into the image | 213 |
| `bx`/`blx` resolved through a literal load | 1: `0x1ffc0204` -> `0x1ffc3230` |
| Undecodable instructions stepped over | 23 |
| External direct targets (outside the image) | 0 |
| Unresolved indirect sites | 60 |

The resolved `bx r0` at `0x1ffc0204` transfers from the reset stub to `0x1ffc3230`,
the entry of the loader's main code. The VTOR write recorded in
`docs/re/0505-loader.md` (store at `0x1ffc3262`, value `0x1ffc0000`) lies after that
entry. Whether it is in the same function is not checked.

### Unresolved indirect sites

- `ldr pc, [sp], #4` (return via stack): 10 sites. Returns, not followed.
- `tbb` table branches: 5 sites, `0x1ffc4026`, `0x1ffc7d00`, `0x1ffc7d6e`, `0x1ffc2f92`,
  `0x1ffc290c`. The tables are not decoded, so their targets are unknown.
- `ldr.w pc, [rN, rM, lsl #2]` jump tables: `0x1ffc4d78`, `0x1ffc3074`, `0x1ffc2fa4`,
  `0x1ffc2fe4`, `0x1ffc3022`.
- `bx rN` / `blx rN` with an unknown register: 40 sites, including `bx r3` at
  `0x1ffc027a`, `0x1ffc1f50`, `0x1ffc0b42`, `0x1ffc0b4e`, and a dispatch cluster of
  `blx r6` at `0x1ffc73cc`–`0x1ffc7950`. Those `blx r6` sites share one producer,
  `mov r6, sl` at `0x1ffc7398`, and `sl` is not traced.

Two unresolved `bx r3` sites (`0x1ffc0b42`, `0x1ffc0b4e`) load their target from
memory, through a pointer read from a literal-pool word that the sweep decodes as code.
Their table base is not decoded (see `docs/re/0505-loader.md`). Table-loaded targets
like these are the candidates for the application jump. None is confirmed.

## What the reachable code does not contain

- **No size constant.** None of the 560 literal loads that resolve on the reachable
  path equals the image size `0x004d8000`, `0x004d7ffc` or `0x004d7ff8`. A loop
  bounded by the image size would need one of these, or a value computed from them.
- **No hash or CRC constant.** `docs/re/02bd-header.md` (R5) found no SHA, MD5 or
  CRC-32 constant in the loader, in either byte order. That search covered the whole
  region, not only the reachable part.
- **No application entry in a literal.** Three Thumb literal values in the app range
  (`0x00030d41`, `0x000f423f`, `0x00040011`, at `0x1ffc344e`, `0x1ffc5b82`,
  `0x1ffc6c4e`) look like data. None is the app reset vector `0x000031f1`.
- **No call or branch into the application range.** Every direct target is inside the
  loader image, and nothing outside it is reached.

## Loops

The trace reports 611 backward branches. Most are table-scan or peripheral-polling loops
inside the reachable functions, with few loads or arithmetic per iteration. The loop list
was not classified one loop at a time. None of the reported loops has a bound that
matches the image size, so none is identified as a loop over the whole application.

## Limits

- Static analysis only. No dynamic trace, no hardware.
- The trace does not follow indirect branches, so it cannot prove that the loader reaches
  no check. The 60 unresolved sites are the gap.
- Constants built with `movw`/`movt` or arithmetic are not tracked along the reachable path.
  The size check would be missed if the size were built that way.
- The linear and recursive views disagree on data inside code. The reachable set is the
  stronger one, but both are approximations.
- Whether the loader reads the application at all, and from which flash address, is not
  established here.

## Next

1. Resolve the `tbb` tables and the `blx r6` dispatch (producer of `sl` at the cluster entry).
2. Track `movw`/`movt` and arithmetic constants along the reachable path, so a size check built from parts is not missed.
3. Hardware, owner-run: see the checkpoint entry C-P2-1 in `docs/checkpoints.md`.

## Reproduce

```sh
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x0505 --base 0x1ffc0000 reach
GCD_FIXTURES_DIR=<fixtures> cargo test -p fr245-re
```
