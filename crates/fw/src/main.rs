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

#[cfg(all(target_arch = "arm", target_os = "none"))]
mod firmware {
    use core::panic::PanicInfo;

    use cortex_m::asm;
    use cortex_m_rt::{entry, exception, ExceptionFrame};

    #[entry]
    fn main() -> ! {
        loop {
            asm::wfi();
        }
    }

    /// Hard fault: nothing to recover to yet, so sleep.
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
