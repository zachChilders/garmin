# fr245-pac: peripheral access crate (UNVERIFIED ON HARDWARE)

**PAC sources pending owner-run generation.** `src/lib.rs` is a stub that compiles. It has no register API yet.

**UNVERIFIED ON HARDWARE.** Nothing in this crate has been checked against a watch, a datasheet, or a register read.

## Where the register names come from

`svd/fr245-main.svd` is a draft. Its names follow a **hypothesised Kinetis K map** from recall (see `docs/re/peripherals.md`), not a datasheet. Many blocks are placeholders named `UNID_*`. The nested-interrupt priority width (`nvicPrioBits = 4`) is an assumption.

## Regenerating

The owner runs this once, on a machine with svd2rust 0.37 and form installed:

```sh
sh scripts/gen-pac.sh
cargo build -p fr245-pac --target thumbv7em-none-eabihf
```

The script's svd2rust and form flags are unverified (see the script's header). Agents do not run the generator. It is tracked as checkpoint C-P3-1 in `docs/checkpoints.md`.

## Build

- Host: `cargo test --workspace` builds the stub.
- Target: `cargo build -p fr245-pac --target thumbv7em-none-eabihf`.
