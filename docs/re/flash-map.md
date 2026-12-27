# RE notes: flash and storage map (P2-6)

**Status: partial. Static evidence only. UNVERIFIED ON HARDWARE.** Nothing was run on a watch.
Rows marked Unknown are not guessed. The map is not final: the load base is still
suspect (C-P2-5b), so every flash address below depends on it.

## Evidence used

- `crates/fw/memory.x`: FLASH origin `0x00003000` (C1), length `0x004d8000` (the stock region, so the image ends at `0x004db000`); RAM `0x20000000`, length
  `0x0001b330`. These are assumptions, not measurements.
- `docs/re/02bd-header.md` and `docs/re/clock-init.md`: the main image's base `0x00000000` is
  unconfirmed. Its vector targets do not land on function entries.
- `docs/re/0505-loader.md`, `docs/re/handoff.md`: the loader is linked at `0x1ffc0000`, 37 120
  bytes, and uses SP `0x1ffeb080`.
- `docs/re/svd.md` (P2-4): the loader accesses FTFE, the Kinetis flash controller, at `0x40020000`.
- `docs/re/subsystems.md`: the main image contains flash-filesystem strings (TFS, FFS,
  FAT, defragmentation, `Unable to access flash`).
- `docs/re/peripherals.md`: `0x400da000` is a QuadSPI hypothesis (external flash), unconfirmed.
- The GCD descriptor for region `0x02bd`: `binary_len` `0x004d8000`.
- The Python reference `grmn/tlv.py` region names: `0x0510` logo, `0x0533` dskimg,
  `0x0555` fw, `0x0566` files.bin, `0x057f` and `0x059e` resources. These are region types
  a GCD can carry. Their flash addresses are not known.

## Address map

| Region | Address | Size | Evidence | Confidence | Do not erase |
|---|---|---|---|---|---|
| Main image (stock `0x02bd`) | `0x00003000` | `0x004d8000` | `memory.x`, GCD `binary_len` | Medium: base `0x3000` from C1 string-pointer evidence, not yet confirmed on hardware (C-P2-5b) | Yes. Any sector holding it, until C-P2-5b confirms the base |
| Main image as stored in the GCD | (not a device address) | `0x004d8000` | GCD descriptor | High (container) | n/a |
| Loader image (stock `0x0505`) | `0x1ffc0000` | `0x9100` | `0505` doc; linked here | Medium: runs from a RAM-alias range | Yes. Its flash copy, if any, is not located |
| Loader stack | SP `0x1ffeb080` | n/a | loader vector word 0 | Medium | n/a |
| RAM (app, per `memory.x`) | `0x20000000` to `0x2001b330` | `0x1b330` | `memory.x`; stock SP `0x2001b330` | Low: chip RAM map not confirmed | n/a |
| FTFE flash controller | `0x40020000` | peripheral | `svd.md`, loader access | Medium (Kinetis map plus loader access) | n/a |
| External storage controller (QuadSPI, hypothesis) | `0x400da000` | peripheral | `peripherals.md`, P2-4 SVD | Low | n/a |
| External storage device: "Samsung 4GB" | Unknown | Unknown | Operator-supplied in the P2-6 task spec; not confirmed from the image or hardware. UNVERIFIED | None | Yes. Treat its contents as user data |
| Flash filesystem (TFS, FFS, FAT) | Unknown (inside the storage above, or internal) | Unknown | strings in `02bd` | Low | Yes. User data and logs |
| Calibration and reserved blocks | Unknown | Unknown | none located | None | Yes. Until located, all flash outside the main image is treated as do-not-erase |
| Logo, display image, `files.bin`, resources | Unknown | Unknown | GCD region types only | None | Yes. Until located |

## Things that do not fit

- **A 5 MB main image.** `0x4d8000` is much larger than a typical Kinetis internal flash.
  So either the image is mapped from external storage at base `0`, or the flash layout is
  different from what `memory.x` assumes. This is the biggest open question.
- **Two addresses for RAM.** The loader uses `0x1ffc0000` to `0x1ffeb080`. `memory.x` puts RAM
  at `0x20000000`. Both can be true on a part where `0x1fff...` aliases RAM. This is not confirmed.
- **`0x40064000` is the MCG clock generator,** not a flash block (see `docs/re/clock-init.md`).

## Do-not-erase list (policy until mapped)

1. Any sector that holds the stock main image, until C-P2-5b confirms the base.
2. The stock loader copy, wherever it is.
3. The external storage device contents, which are user data.
4. The flash filesystem (TFS, FFS, FAT volumes).
5. Calibration and reserved blocks. These are not located, so all flash outside the main
   image is treated as do-not-erase until they are.
6. The logo, display image, `files.bin` and resource blocks, until located.

## Harness and checkpoint

- Host check: `tools/re/tests/flashmap.rs` checks that `memory.x`'s FLASH length matches the
  stock `0x02bd` `binary_len`, and that the RAM window ends at the stock SP. It is
  fixture-gated and runs with `GCD_FIXTURES_DIR` set.
- Owner checkpoint `C-P2-6` in `docs/checkpoints.md`: read the FTFE block, the QuadSPI
  configuration and the external device ID over SWD, and report the layout. Agents do not run it.

## Next

1. Settle the load base and vector table (C-P2-5b). Every address here depends on it.
2. Locate the external storage device and its size (C-P2-6).
3. Find the calibration and reserved blocks, from the TFS or FFS layout once it is mapped.
