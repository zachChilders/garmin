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

// The app image has no Kinetis flash configuration field. The 0x02bd image is linked at
// 0x3000 (C1), and the FCF lives in the bootloader in the first 0x3000 bytes, which the
// update does not replace. See crates/fw/README.md. UNVERIFIED ON HARDWARE.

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
