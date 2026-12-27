# Display: geometry, pixel format and commands (P4-5)

**Status: UNVERIFIED ON HARDWARE.** Geometry, pixel format and the command set are assumptions.
The RE evidence below does not confirm any of them.

## What the firmware strings show

Searched in the stock main image (region `0x02bd`, copy from the R2 dump). Offsets are into the region.

| Evidence | Offset | What it tells us |
|---|---|---|
| `Backlight`, `Current backlight brightness`, `backlight_workq_item`, `wbl_backlight.c` | `0x2cef94`, `0x3fe0a4`, `0x3f9d3c`, `0x3fa4ff` | A backlight manager exists. Brightness is a percentage |
| `Display Mode`, `Display Connected`, `Extended Display`, `Edge display battery is low.` | `0x443eb4`, `0x4450e8`, `0x441b6c`, `0x43f134` | Display modes and a connected display device. The display in these strings may be the phone or an external device, not the watch panel |
| `2FMIPHO` | `0x2cc9e4` | A short token. It may hint at a memory-in-pixel (MIP) panel, but this is not established |
| `display` | `0x3bd058` | Generic |

No resolution, pixel-format or panel-command string was found. No `240` size constant was checked
against a display register in this pass.

## What is assumed (not confirmed)

- **Geometry: 240 x 240.** From the task hint. Not from the RE notes.
- **Pixel format: 1 bit per pixel, MSB first, rows padded to whole bytes.** Assumed for a
  memory-in-pixel panel. The `2FMIPHO` token is weak evidence.
- **Command format: Sharp-style line update.** A command byte (`0x80`), then per line a 1-based
  line address, the line's bytes and a zero trailer, then a zero trailer. Clear is `0x20 0x00`.
  Both command bytes are assumed values from the Sharp memory LCD family, not from this firmware.
- **Transport: SPI.** The SPI block on this chip is not identified (`docs/re/svd.md`).

All of these are parameters or named constants in `crates/display`, so replacing them does not
change the encoding logic.

## What was not done

- Locating the display driver code. The strings say where the display subsystem is, not how it
  drives the panel. A code analysis of the functions that use the backlight and display strings
  would find the panel's command bytes. That is the next step.
- Any hardware check.

## Check (no hardware)

```sh
cargo test -p display
cargo build -p display --features watch --target thumbv7em-none-eabihf
```

## Owner-run capture (checkpoint C-P4-5)

Identifies the panel and confirms or corrects the assumptions above. See `docs/checkpoints.md`.
