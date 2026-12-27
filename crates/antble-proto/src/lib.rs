//! Host to ANT/BLE radio transport codec. `no_std`, no allocation.
//!
//! UNVERIFIED ON HARDWARE. Both framings below come from public specifications.
//! Neither has been confirmed on the host link to the CYW20719 radio. The
//! firmware evidence is thin: the ANT_BLE image contains the WICED Bluetooth
//! stack, an HCI string, and a UART remote driver (`hwm_wiced_uart_remote.c`),
//! but no ANT message framing. See `docs/re/antble-proto.md`, which marks each
//! constant as confirmed or inferred. Checkpoint C-P4-4 captures a real frame.
//!
//! - [`ant`]: the ANT message frame (sync `0xA4`, length, message ID, payload,
//!   XOR checksum).
//! - [`h4`]: the Bluetooth HCI UART transport (H4): a packet-indicator byte,
//!   then an HCI packet with its own header.

#![no_std]

pub mod ant;
pub mod h4;

/// Errors from encoding or decoding. Decoding never panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The input ends before the packet does. `need` is the total length required, if known.
    Short { need: usize },
    /// The first byte does not match the framing's start marker.
    BadStart(u8),
    /// A checksum does not match. `expected` is computed, `found` is in the input.
    BadChecksum { expected: u8, found: u8 },
    /// The payload is longer than the framing allows.
    PayloadTooLong { len: usize },
    /// The output buffer cannot hold the encoded packet. `need` is its size.
    BufferTooSmall { need: usize },
    /// An H4 packet indicator is not one of the four defined here.
    BadIndicator(u8),
}
