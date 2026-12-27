# tools/swd: owner-run SWD harness (P3-5, checkpoint C0b)

**UNVERIFIED ON HARDWARE.** Agents never run this against a watch. The owner runs it on
the **spare** watch only. Nothing here has been executed against a probe or a device.
The probe-rs flags and output format were written without running probe-rs; step 1 below
checks them before anything else.

## What it does

`swd.py` wraps the `probe-rs` command-line tool.

| Subcommand | Writes flash? | What it does |
|---|---|---|
| `detect` | no | lists debug probes (`probe-rs list`) |
| `ident` | no | reads CPUID (`0xE000ED00`) and prints a core guess |
| `dump` | no | reads internal flash to files, with a sha256 manifest |
| `flash` | **yes** | writes an image at an explicit base address |
| `recover` | **yes** | writes a saved dump back, after checking its sha256 |

## Guards (refusals)

- **SAFETY: lockout guard.** `flash` and `recover` check the Kinetis Flash Configuration
  Field (`0x400-0x40F`). If the image covers it, the FSEC byte at `0x40C` is read, and
  the write is refused when it would secure the device or disable mass erase. Either can
  lock SWD permanently. Backdoor-key off is a warning only. The standard unsecured value
  `0xFE` is accepted. An erased FCF reads `0xFF` and is refused (SEC is secured). A partial overlap that does not include `0x40C` is refused as
  unverifiable. The bit meanings are recalled from the Kinetis manual and are
  **UNVERIFIED against the datasheet for this part**. Owner: check them before any flash.
  `--i-understand-fcf-may-lock-the-chip` skips this refusal only. Do not pass it unless
  you have verified FSEC for the image.
- Every subcommand refuses unless `--i-have-a-spare-watch` is passed.
- `flash` and `recover` also refuse unless `--i-have-c-p2-5b-cleared` is passed. That
  flag means the owner has confirmed the `0x02bd` load base and vector table (C-P2-5b).
  Until then, do not flash anything built by `crates/fw` or xtask.
- `--chip` must be set to the identified part. The placeholder `UNKNOWN-SET-BY-OWNER`
  (from `crates/fw/Embed.toml`) is refused.
- `dump` refuses an output directory inside the repo. Dumps contain watch flash, and must
  never be committed.
- `flash` has no default base. The `0x0` base is suspect until C-P2-5b.
- `recover` refuses a dump whose sha256 does not match its manifest.

Internal flash only. External storage (QuadSPI) is not reached by this harness; that
is C-P2-6.

## Steps (owner, spare watch only)

Set `PROBE_RS` if `probe-rs` is not on `PATH`. Set `OUT` to a directory outside the repo,
for example `~/garmin-dumps/spare-watch-1`.

1. Check the probe-rs flags. The harness assumes `probe-rs list`,
   `probe-rs read --chip C b32 0xADDR N`, and
   `probe-rs download --chip C --binary-format bin --base-address 0xBASE FILE`.
   Run `probe-rs --help` and `probe-rs read --help` first. Also run one small read and
   check that the output is `0x`-prefixed or decimal words. If the output differs, the
   parser refuses it (`unrecognised probe-rs output token`), and the harness must be fixed
   before any dump.
2. `python3 tools/swd/swd.py detect --i-have-a-spare-watch`
3. Identify the part (C0b: read the main-MCU markings and record them), then:
   `python3 tools/swd/swd.py ident --i-have-a-spare-watch --chip <PART>`
   Record the CPUID guess. It should be Cortex-M4 (`0x410FC24x`) or Cortex-M7
   (`0x411FC27x`). The Phase 0 open item is whether the SWD CPUID matches the F0 choice.
4. Dump internal flash:
   `python3 tools/swd/swd.py dump --i-have-a-spare-watch --chip <PART> --out "$OUT"`
   The default length (`0x4d8000`) is taken from `crates/fw/memory.x` and is not measured.
   Pass `--start` and `--length` to change it. Keep the manifest with its image.
5. Recovery to stock, only if needed (needs the C-P2-5b gate):
   `python3 tools/swd/swd.py recover --i-have-a-spare-watch --i-have-c-p2-5b-cleared --chip <PART> --manifest "$OUT/<file>.json"`
6. Flashing the bring-up image (C-P3-3) is a separate checkpoint. It also needs
   `--i-have-c-p2-5b-cleared`, and it uses `--base` with no default:
   `python3 tools/swd/swd.py flash --i-have-a-spare-watch --i-have-c-p2-5b-cleared --chip <PART> --image <bin> --base <addr>`

Record the outcome of each step in `docs/checkpoints.md` under C0b.

## Host tests

No watch or probe needed:

    python3 -m unittest discover -s tools/swd -p 'test_*.py'

The tests cover the guards, the word parser, CPUID decoding, dump and manifest writing,
the repo-path refusal, and the sha256 check before recovery.
