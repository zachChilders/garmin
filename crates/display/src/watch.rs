//! Target transport for the display. UNVERIFIED ON HARDWARE.
//!
//! No SPI driver exists yet: `fr245-pac` is a stub until the owner generates it (C-P3-1), and
//! the SPI block on this chip is not identified. `PacTransport` therefore fails every send.
//! It exists so the target build checks the trait wiring. Nothing here drives a pin.

use crate::Transport;

/// Transport with no SPI behind it. Every send fails.
pub struct PacTransport;

/// Error for [`PacTransport`]: there is no SPI yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSpi;

impl Transport for PacTransport {
    type Error = NoSpi;

    fn send(&mut self, _bytes: &[u8]) -> Result<(), NoSpi> {
        Err(NoSpi)
    }
}
