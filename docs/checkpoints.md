# Owner-run checkpoints

Hardware-in-the-loop steps the swarm cannot perform. Each is written up by the
task that needs it, with the exact command/procedure, so the operator can run
them in one pass later. Agents never execute these.

| ID | Phase | What the operator runs | Produced by |
|----|-------|------------------------|-------------|
| C0 | 0 | Flash signature-test GCDs; report accept/reject + current fw version | operator (files ready in ~/src/garmin-work/sigtest) |
| C0b | 0 | Open spare watch; read main-MCU markings; SWD dump all flash | operator |

Tasks append rows here as they add checkpoints.
