# tools/swd: read-only SWD harness (checkpoint C0b)

**UNVERIFIED ON HARDWARE.** It has run only against a simulated debug port. Agents never
run it against a watch. The owner runs it on a **spare** watch only: opening the case and
attaching wires can kill a watch even though reading cannot.

`swd.py` drives OpenOCD. It replaces a probe-rs version that could not work: it misread
probe-rs output, and probe-rs 0.32 has no Kinetis flash support.

| Subcommand | What it does |
|---|---|
| `check` | reads the lock status from the debug port. Does not touch the CPU or memory |
| `ident` | `check`, then CPUID, `SIM_SDID` and `FTFE_FSEC` |
| `dump` | `check`, then reads a range twice, compares, and writes the image and a sha256 manifest |

## Safety

- There is no command that writes, erases, resets or halts. Restoring a dump needs a write
  path that does not exist yet.
- **If `check` says LOCKED, stop.** Flash on a locked Kinetis cannot be read over SWD, and
  the usual unlock is a mass erase, which destroys the firmware. Never run
  `kinetis mdm mass_erase`. Do not connect with SEGGER's own software: users report that
  it erased locked Kinetis parts on connect.
- `ident` and `dump` make the same check in the same session, before they touch the CPU.
- OpenOCD's GDB, telnet and Tcl servers are off, so nothing else can attach.
- ST-Link is refused: as a high-level adapter it cannot read the lock status.
- `dump` refuses an output directory inside the repo. Dumps must never be committed.

## Steps (owner, spare watch only)

Needs OpenOCD 0.12 (`OPENOCD` overrides the binary) and Python 3.9 or later.

1. Identify SWDIO, SWCLK, ground and the MCU supply. No public pad map was found for this
   watch. If the pads are not certain, stop.
2. Measure the MCU supply. Use a probe that adapts to it. A fixed 3.3 V probe can damage a
   lower-voltage part. Connect the supply only to the probe's voltage-sense pin. Never
   power the watch from the probe.
3. `python3 tools/swd/swd.py check --i-have-a-spare-watch`
4. `python3 tools/swd/swd.py ident --i-have-a-spare-watch`
5. `python3 tools/swd/swd.py dump --i-have-a-spare-watch --out ~/garmin-dumps/spare-1`

The default interface is `interface/jlink.cfg`. For a CMSIS-DAP probe pass
`--interface interface/cmsis-dap.cfg`. The default clock is 100 kHz; `--speed 1000` makes
`dump` faster once the wiring is proven.

The default range is 2 MB at 0, the internal flash of a K28F. That part is not confirmed
for this watch. The stock main image is 5 MB, so if the part is right, some of it is in
external flash, and this dump is **not a full backup** (C-P2-6).

Record the results in `docs/checkpoints.md` under C0b.

## Host tests

No watch or probe needed:

    python3 -m unittest discover -s tools/swd -p 'test_*.py'

`test_openocd.py` runs the real OpenOCD against `fake_kinetis.py`, and is skipped when
OpenOCD is not installed. It checks that nothing is written to flash, RAM, peripherals or
the port that holds the mass-erase bit, and that a locked chip's memory is never accessed.
It uses JTAG, because OpenOCD 0.12's test adapter has no SWD. The SWD wiring itself is untested.
