//! Bring-up binary for the Forerunner 245 main image: a boot banner and a
//! heartbeat, both over defmt/RTT.
//!
//! UNVERIFIED ON HARDWARE. This has not run on a watch. Build it with
//! `--features logging`. Nothing here flashes a device: the flash-and-observe
//! step is an owner-run checkpoint (see docs/checkpoints.md, C-P3-3).

#![no_std]
#![no_main]

use cortex_m::asm;
use cortex_m_rt::entry;
use defmt::info;
use defmt_rtt as _;
use panic_probe as _;

/// Busy-wait between heartbeats, in CPU cycles. The clock is not confirmed
/// (C-P2-5), so this is roughly a second at a 16 MHz clock and nothing more.
const HEARTBEAT_CYCLES: u32 = 16_000_000;

#[entry]
fn main() -> ! {
    info!(
        "fr245 bring-up: version {}, UNVERIFIED ON HARDWARE",
        env!("CARGO_PKG_VERSION")
    );
    let mut beat: u32 = 0;
    loop {
        beat = beat.wrapping_add(1);
        info!("heartbeat {}", beat);
        asm::delay(HEARTBEAT_CYCLES);
    }
}
