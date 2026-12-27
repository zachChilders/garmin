# Plan: Forerunner 245 replacement firmware in Rust

## Goal

Replace the main application firmware of the Garmin Forerunner 245 (hw_id `0x0c04`) with firmware written in Rust, packaged as a GCD update the watch accepts.

"Binary compatible" has two parts:

1. **Container compatibility.** The Rust image is packed into a GCD file the watch's updater accepts: same hw_id, block types, descriptor fields, and checksums. This is the hard contract and is Phase 1.
2. **Functional compatibility.** The Rust image does what the stock image does. This is built up step by step from Phase 3 on.

## Facts about the stock files

Stock files live outside this repo (set `GCD_FIXTURES_DIR`, normally `~/src/gcd-parser`):

| File | Region | Size | Notes |
|---|---|---|---|
| `Forerunner245_1370.gcd` | `0x0505` | 37 120 B | Cortex-M image that runs from RAM: SP `0x1ffeb080`, reset `0x1ffc01f1`. Contains `Forerunner 245`, ` V13.70`. Probably the updater/loader. |
| | `0x02bd` | 5 079 040 B | Main application. Plain Thumb code, SP `0x2001b330`, reset `0x31f1`. Not encrypted. |
| `Forerunner245_SensorHub_1804.gcd` | `0x0401` | 360 152 B | Ambiq Apollo sensor hub firmware, SKU `006-B3078-00`. Stays stock. |
| `Forerunner245_ANTBLE_615.gcd` | `0x0401` | 170 274 B | ANT/BLE radio firmware, SKU `006-B3204-00`. Stays stock. |

GCD format (reference implementation: `~/src/gcd-parser/grmn/gcd.py`, `tlv.py`, `chksum.py`):

- File starts with the 8-byte signature `GARMINd\0`.
- Then records: `u16 type, u16 length` (little-endian) followed by `length` bytes.
- Type `0x0001` is a 1-byte checksum fixer: the byte sum of the whole file up to and including that byte must be 0 mod 256.
- Type `0x0002` is zero padding. Type `0x0003` is a part number. Type `0x0005` is a copyright string.
- Type `0x0006` lists 16-bit field ids terminated by `0x5003`. Width comes from the id: `0x0xxx` = u8, `0x1xxx` = u16, `0x2xxx` = u32, `0x4007` = 31 raw bytes.
- Type `0x0007` holds the values for the preceding type-6 list, packed little-endian. Field `0x100a` is the binary type that follows, `0x2015` its total length, `0x1009` hw_id, `0x100d` version.
- Binary payloads are split into records of at most `0xff00` bytes.
- Type `0xffff` with length 0 ends the file. No bytes follow (the FR245 1370 file has no trailing signature).
- FR245 1370 descriptors: `0x000b=0`, `0x000a=0`, `0x100a`, `0x2015`, `0x1009=0x0c04`, `0x1014=0xd2`, `0x1015=0x320`, `0x100d=0x055a`. Unknown fields are copied unchanged.
- Python bug: `Gcd.save()` appends `ffff 0000` even when the loaded structure already contains the end record, producing two. The Rust tools must write exactly one, so do not use Python load-and-save output as a reference. Python `gcdcompile.py` from a recipe is a valid reference.

## Phases

### Phase 0: What the watch allows (owner only, by hand)

Agents never flash a watch, write to a mounted `GARMIN` volume, or touch a debug probe.

1. Back up versions and SHA-256 of the stock GCDs.
2. Confirm the `GARMIN/GUPDATE.GCD` install path.
3. Control test: rebuild stock from a recipe, confirm identical bytes, flash.
4. Signature test: change a visible string without changing its length, repack, flash.
5. Version test: does the watch refuse older or equal versions, and does flag `0x000b` change that.
6. Spare watch: identify the main chip, find SWD pads, dump all flash with `tools/swd` (OpenOCD), look for a bootloader recovery mode.

Go/no-go: continue past Phase 2 only if a patched image runs and SWD reflashing works.

### Phase 1: GCD tools in Rust

Workspace:

- `crates/gcd`: `no_std` + `alloc` library. Typed records, parser that never panics, writer, checksum rule, type-6/7 fields, `0x0401` component header (version at bytes 4..6, SKU at 10..20).
- `crates/gcd-cli`: binary `gcd` with `struct`, `validate`, `dump`, `compile`, `pack`.
- `xtask`: firmware ELF to raw binary to `gcd pack` to `GUPDATE.GCD`.

Acceptance tests:

- `serialize(parse(f)) == f` byte for byte for all three FR245 GCDs.
- `gcd compile x.rcp` equals `gcdcompile.py x.rcp` byte for byte.
- Every type-1 record validates; flipping one byte makes validation fail.
- `pack(stock 0x02bd binary, template = stock GCD)` equals the stock file.
- Parser fuzzed with `cargo-fuzz`; unknown field ids are errors, not panics.

Tests that need stock files read `GCD_FIXTURES_DIR` and skip when it is unset, so CI passes without Garmin files.

### Phase 2: Reverse engineering (desk work first)

- Ghidra: load `0x02bd` at the base Phase 0 confirms (expected 0), `0x0505` at `0x1ffc0000`.
- How the loader starts the main image: header, internal checksum or hash, version and hw_id checks, entry.
- Register snapshot of the stock firmware after boot over SWD (owner, needs hardware).
- Hand-written SVD for the main chip, `svd2rust` bindings.
- Flash layout: loader, main image, resources, user filesystem, calibration.
- Protocols to the sensor hub and the ANT/BLE chip (logic analyzer captures plus decompiled code).

Results go in `docs/re/*.md`. Never commit firmware bytes, disassembly listings longer than a few lines, or extracted binaries.

### Phase 3: Minimal Rust image that boots

- `no_std`, `cortex-m-rt`, `memory.x` matching the stock load address, any loader-required header.
- Start over SWD with `defmt`/RTT first. Then clocks from the snapshot, watchdog, backlight or vibration.
- Flash via `GUPDATE.GCD` on the spare watch only after SWD recovery works.
- Before untethered use: correct charger and PMIC driver, low-battery shutdown, safe hard-fault reset, USB mass storage that hands a `GUPDATE.GCD` to the stock updater.

### Phase 4: Features one at a time

Buttons, display, RTC, external flash and filesystem, USB, sensor hub link, ANT/BLE host, GPS, FIT recording. First full version: tells time, shows heart rate, records a GPS run to FIT, syncs over USB.

## Risks

- A signature check found in Phase 0 can end the project.
- Charging code must be correct before the watch runs unattended.
- Without SWD recovery a bad image can brick the watch.
- Only flash images packed for hw_id `0x0c04`.
