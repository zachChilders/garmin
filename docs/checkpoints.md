# Owner-run checkpoints

Hardware-in-the-loop steps the swarm cannot perform. Each is written up by the
task that needs it, with the exact command/procedure, so the operator can run
them in one pass later. Agents never execute these.

| ID | Phase | What the operator runs | Produced by |
|----|-------|------------------------|-------------|
| C0 | 0 | Flash signature-test GCDs; report accept/reject + current fw version | operator (files ready in ~/src/garmin-work/sigtest) |
| C0b | 0 | Open spare watch; read main-MCU markings; SWD dump all flash | operator |
| C-P2-1 | 2 | After C0b, on the spare watch over SWD: halt at reset, set a DWT data-read watchpoint over the app image's flash range (range from the C0b dump), run to the app jump, and report every read that hits the range before the jump, the PC of the jump, and the value of VTOR at the jump. Confirms or rules out the static verdict in `docs/re/loader-verify.md`. Not run by agents. | P2-1 (UNVERIFIED ON HARDWARE) |

| C-P2-2 | 2 | After C0b, on the spare watch over SWD: halt at the loader's reset vector (`0x1ffc01f0`), then at the first instruction of the app image after the loader's jump. At each halt, record VTOR (`0xe000ed08`), SP, CONTROL and PRIMASK, and the PC of the jump. Confirms or corrects the table in `docs/re/handoff.md`. Not run by agents. | P2-2 (UNVERIFIED ON HARDWARE) |

Tasks append rows here as they add checkpoints.
