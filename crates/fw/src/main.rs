//! Firmware skeleton for the Forerunner 245 main image.
//!
//! This crate drives no hardware. It exists to check the build: the vector
//! table, the reset handler, and the fault handlers. It MUST NOT be flashed
//! until Phase 0 is complete.
//!
//! On the watch target the reset handler (from cortex-m-rt) sets up `.data` and
//! `.bss`, calls `main`, and `main` sleeps in a `wfi` loop. Every fault and
//! unhandled interrupt spins in a `wfi` loop.

#![cfg_attr(all(target_arch = "arm", target_os = "none"), no_std, no_main)]

mod watchdog;

#[cfg(feature = "usb-msc")]
mod usb_msc;

/// Kinetis flash configuration field (`0x400`-`0x40F`). UNVERIFIED ON HARDWARE.
///
/// Unsecured as this crate understands it: backdoor key, FPROT, FOPT, FEPROT
/// and FDPROT `0xFF`; FSEC `0xFE` (SEC unsecured, mass erase enabled). The FSEC
/// bit meanings are a Kinetis hypothesis, not checked against a datasheet.
/// `xtask build-update` refuses an image whose FSEC would secure the chip or
/// disable mass erase.
///
/// The `.fcf` section is placed at `0x400` by `build.rs` (`fcf.x`), and
/// `memory.x` moves `.text` to `0x410`.
#[cfg(all(target_arch = "arm", target_os = "none"))]
#[used]
#[link_section = ".fcf"]
static FCF: [u8; 16] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, // backdoor key 0x400-0x407
    0xFF, 0xFF, 0xFF, 0xFF, // FPROT 0x408-0x40B
    0xFE, // FSEC 0x40C: unsecured, mass erase enabled
    0xFF, // FOPT 0x40D
    0xFF, // FEPROT 0x40E
    0xFF, // FDPROT 0x40F
];

#[cfg(all(target_arch = "arm", target_os = "none"))]
mod firmware {
    #[cfg(not(feature = "logging"))]
    use core::panic::PanicInfo;

    use cortex_m::asm;
    use cortex_m_rt::{entry, exception, ExceptionFrame};

    #[entry]
    fn main() -> ! {
        loop {
            asm::wfi();
        }
    }

    /// Hard fault. UNVERIFIED ON HARDWARE.
    ///
    /// Current behaviour: sleeps in `wfi`. It stores no record and does not reset.
    /// Planned behaviour, once `fr245-pac` exists (C-P3-1): take the stacked
    /// frame with `watchdog::Frame::from_stacked`, encode a `watchdog::Record` of
    /// kind `HardFault` into a RAM block that survives reset, then reset the
    /// chip. The record format and the decision to reset are in `watchdog.rs`.
    #[exception]
    unsafe fn HardFault(_frame: &ExceptionFrame) -> ! {
        loop {
            asm::wfi();
        }
    }

    /// Any interrupt or exception without its own handler.
    #[exception]
    unsafe fn DefaultHandler(_irqn: i16) {
        loop {
            asm::wfi();
        }
    }

    // With `logging`, panic-probe provides the panic handler (it reports over RTT).
    #[cfg(feature = "logging")]
    use defmt_rtt as _;
    #[cfg(feature = "logging")]
    use panic_probe as _;

    #[cfg(not(feature = "logging"))]
    #[panic_handler]
    fn panic(_info: &PanicInfo) -> ! {
        loop {
            asm::wfi();
        }
    }
}

/// Host builds (`cargo test --workspace`) compile this crate to an empty binary.
#[cfg(not(all(target_arch = "arm", target_os = "none")))]
fn main() {}
