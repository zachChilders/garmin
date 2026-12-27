# Design: USB mass storage for the GUPDATE.GCD drop path (P3-6)

**Status: design and skeleton only. UNVERIFIED ON HARDWARE.** Nothing here touches a USB
controller, a flash device or the stock updater. Do not flash an image built with the
`usb-msc` feature until the owner has run checkpoint C-P3-6.

## Goal

An operator copies a `GUPDATE.GCD` onto a USB mass-storage volume named `GARMIN`, and the
stock updater path installs it. The firmware must expose that volume and hand the file on.

This design covers the firmware side only. How the stock updater finds a staged file, and where
it expects that file, is not known yet (see Open questions).

## Hard rules (from `docs/plan.md` and `docs/re/flash-map.md`)

1. **Read-only by default.** The write policy refuses every write unless a range is on an
   explicit allowlist. Nothing is on the allowlist until the flash layout is mapped.
2. **Do-not-erase list is absolute.** The main image, the loader copy, external device contents,
   the flash filesystem, calibration blocks, and the logo, display, `files.bin` and resource
   blocks. Protected ranges always win over the allowlist.
3. **Gate on any command that emits a GUPDATE.GCD.** Keep `FR245_I_UNDERSTAND=1` and the
   do-not-flash warning. This skeleton emits no file, so the gate is not wired yet. It must be
   wired before any build step produces a GUPDATE.GCD (see `xtask build-update`).
4. **No hardware in agent work.** No flash writes, no `GARMIN` volume writes, no probe.

## Components

| Component | Where | Status |
|---|---|---|
| Write policy and block routing (`Policy`, `Msc`, `Storage`) | `crates/usb-msc` | Host-tested. `no_std`, no hardware |
| Compile-only skeleton (`NoStorage`, read-only policy) | `crates/fw/src/usb_msc.rs`, feature `usb-msc` | Builds for `thumbv7em-none-eabihf`. Fails every operation |
| USB device and class driver | Not started | Needs the USB peripheral identified (not in the SVD draft) |
| SCSI command layer (INQUIRY, TEST UNIT READY, READ CAPACITY, READ(10), WRITE(10), REQUEST SENSE) | Not started | Mapping to `Msc::read` and `Msc::write` only |
| Backing storage | Not started | Depends on the storage map (`flash-map.md`): internal, external or both are unknown |
| Handoff to the stock updater | Not started | Unknown. See Open questions |

## Write path

```
host WRITE(10) -> SCSI layer -> Msc::write(lba, buf)
                                  |-- size not a whole number of blocks -> Denied(BadRange)
                                  |-- Policy::check_write(range)
                                  |     |-- zero count or overflow     -> Denied(BadRange)
                                  |     |-- overlaps a protected range -> Denied(Protected)
                                  |     |-- not inside an allowed range -> Denied(NotAllowed)
                                  |     '-- allowed
                                  '-> Storage::write(lba, buf)
```

A denied write becomes a SCSI error for the host. The read path is not policed: the host may
read any block the device presents.

## Verification

- **Host (no hardware):** `cargo test -p usb-msc` (9 tests: default read-only, allowlist edges,
  protected precedence, zero-count and overflow, partial block, read after refused write), and
  `cargo test -p fw --features usb-msc` (skeleton refuses writes and has no blocks).
- **Build:** `cargo build -p fw --target thumbv7em-none-eabihf --features usb-msc` compiles with no
  warnings. This is the "builds for target" check; it does not show that the code runs.
- **Owner (C-P3-6):** see `docs/checkpoints.md`.

## Open questions

1. **How is a staged file handed to the stock updater?** Is it a file the loader scans at boot,
   a flag in a fixed RAM or flash location, or a reset into a specific entry? Not known. Phase 0
   step 2 (confirm the `GARMIN/GUPDATE.GCD` install path) answers part of it.
2. **Which storage backs the volume?** The external device's layout is unknown (`flash-map.md`).
3. **Which USB peripheral?** Not identified in the SVD draft (`docs/re/svd.md`).
4. **Does the updater verify the file?** The updater's check is not analysed here. The loader
   integrity result (`docs/re/loader-verify.md`) found no check on the boot path, but the stock
   updater is a separate path.

## Not in this design

- Writing a GUPDATE.GCD. That is `xtask build-update`, behind the gate.
- Erasing any sector. The skeleton has no erase operation.
