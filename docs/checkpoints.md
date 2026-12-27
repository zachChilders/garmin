# Owner-run checkpoints

Hardware-in-the-loop steps the swarm cannot perform. Each is written up by the
task that needs it, with the exact command/procedure, so the operator can run
them in one pass later. Agents never execute these.

| ID | Phase | What the operator runs | Produced by |
|----|-------|------------------------|-------------|
| C0 | 0 | Flash signature-test GCDs; report accept/reject + current fw version | operator (files ready in ~/src/garmin-work/sigtest) |
| C0b | 0 | Open spare watch; read main-MCU markings; SWD dump all flash | operator |
| C-P4-7 | 4 | With the watch's GPS powered and a sky view, capture raw receiver output to a file outside the repo for one minute. Report the sentence types seen (confirm `$..RMC` and `$..GGA` NMEA 0183, or name the binary format), the fix quality, and whether any altitude is negative. Confirms or rules out the NMEA assumption in `crates/gps`. Not run by agents. | P4-7 (UNVERIFIED ON HARDWARE) |
| C-P2-1 | 2 | After C0b, on the spare watch over SWD: halt at reset, set a DWT data-read watchpoint over the app image's flash range (range from the C0b dump), run to the app jump, and report every read that hits the range before the jump, the PC of the jump, and the value of VTOR at the jump. Confirms or rules out the static verdict in `docs/re/loader-verify.md`. Not run by agents. | P2-1 (UNVERIFIED ON HARDWARE) |

| C-P2-2 | 2 | After C0b, on the spare watch over SWD: halt at the loader's reset vector (`0x1ffc01f0`), then at the first instruction of the app image after the loader's jump. At each halt, record VTOR (`0xe000ed08`), SP, CONTROL and PRIMASK, and the PC of the jump. Confirms or corrects the table in `docs/re/handoff.md`. Not run by agents. | P2-2 (UNVERIFIED ON HARDWARE) |

| C-P2-3 | 2 | After C0b, identify the main MCU and its datasheet or vendor memory map. Then, on the spare watch over SWD, read the registers at each candidate base in `docs/re/peripherals.md` (`0x40064000`, `0x400ac000`, `0x400da000`, `0x400a1000`, `0x40047000`, `0x40008000`, and the rest of the table), in a known state (backlight on, then off). Record which base changes with which state, and whether any base is the flash controller. Confirms or rules out the hypotheses in that table. Not run by agents. | P2-3 (UNVERIFIED ON HARDWARE) |
| C-P2-5 | 2 | On the spare watch over SWD, after C0b: (a) read the stock reset vector word at `0x1ffc0004` and at the app's vector table base, and report which address the watch actually starts executing at reset; (b) take a post-boot snapshot of the clock, oscillator, power and SIM registers (MCG `0x40064000`, OSC `0x40065000`, SIM `0x40048000`, PMC `0x4007d000`, SMC `0x4007e000`) and report the values. Settles the reset-entry question and the register state for `docs/re/clock-init.md`. Not run by agents. | P2-5 (UNVERIFIED ON HARDWARE) |
| C-P2-5b | 2 | GATE: do not flash anything built by `crates/fw` or xtask build-update until the owner has confirmed the `0x02bd` load base and vector table over SWD (this row). `crates/fw/memory.x` and the packer assume base 0, which is now suspect. Report the vector words read, which base the reset vector resolves against, and whether the handlers land on function entries. Not run by agents. | P2-5 (UNVERIFIED ON HARDWARE) |

| C-P4-3 | 4 | With the spare watch and a host-side tap on the main-to-sensor-hub link (UART or SPI, whichever carries BMX traffic), capture a few seconds of traffic to a file outside the repo. Report the first bytes of each frame: the sync byte, the length width and byte order, the type values seen, and whether the trailing two bytes match CRC-16/CCITT-FALSE over type and payload. Confirms or corrects every inferred field in `crates/sensorhub-proto` (`docs/re/sensorhub-proto.md`). Not run by agents. | P4-3 (UNVERIFIED ON HARDWARE) |
| C-P2-4 | 2 | After C0b, on the spare watch over SWD: read the registers at the bases in `svd/fr245-main.svd` and compare each `REG_<offset>` with the datasheet name once the chip is identified. Also read `0x40020000` (Kinetis FTFE, not in the draft) and report whether it responds. Confirms or corrects `docs/re/svd.md`. Not run by agents. | P2-4 (UNVERIFIED ON HARDWARE) |

| C-P2-6 | 2 | On the spare watch over SWD, after C0b and C-P2-5b: (a) read the FTFE block at `0x40020000` (FSTAT, FCCOB) and the QuadSPI block at `0x400da000` and report which respond; (b) read the external storage device's JEDEC ID through the QuadSPI controller, if it responds, and report the device size; (c) report which flash ranges the loader and the main image actually occupy, against `docs/re/flash-map.md`. Calibration and reserved blocks must be located before anything outside the main image is erased. Not run by agents. | P2-6 (UNVERIFIED ON HARDWARE) |

Tasks append rows here as they add checkpoints.
