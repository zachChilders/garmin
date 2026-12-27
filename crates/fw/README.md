# fw: firmware skeleton

A `no_std` Cortex-M firmware skeleton for the Forerunner 245 main image. It sets up the vector table, the reset handler, and the default fault handlers. It does nothing else.

**NOTE: this drives no hardware and MUST NOT be flashed until Phase 0 is complete.**

## Target and layout

- Target: `thumbv7em-none-eabihf` (Cortex-M4F, see `docs/re/cpu-target.md`).
- Flash: base `0x00000000`, 0x4d8000 bytes, the stock `0x02bd` region (`memory.x`).
- RAM: ends at `0x2001b330`, the stock initial stack pointer. Its start (`0x20000000`) is an assumption.

## Build

The crate has no `.cargo/config.toml`, so pass the target explicitly:

```sh
rustup target add thumbv7em-none-eabihf
cargo build -p fw --release --target thumbv7em-none-eabihf
```

The linker script and `memory.x` are passed by `build.rs`, and only for the watch target. On the host, `fw` compiles to an empty binary, so `cargo test --workspace` is unaffected.

## Check

The reset vector must point inside the image. Address 4 of the vector table holds the reset handler, and it must fall inside the flash region above.
