//! Bluetooth HCI UART transport (H4), from the public Bluetooth core specification.
//!
//! Each packet is an indicator byte, then the HCI packet. The HCI header gives
//! the packet's length, so a stream can be split without a delimiter:
//!
//! - command (`0x01`): opcode (2, LE), parameter length (1), parameters.
//! - ACL data (`0x02`): handle (2, LE), data length (2, LE), data.
//! - SCO data (`0x03`): handle (2, LE), data length (1), data.
//! - event (`0x04`): event code (1), parameter length (1), parameters.
//!
//! UNVERIFIED ON HARDWARE. This is the public H4 framing. The firmware strings
//! suggest HCI over a UART remote driver, but the framing on this link is not
//! confirmed (checkpoint C-P4-4).

use crate::Error;

/// Packet indicator for an HCI command.
pub const COMMAND: u8 = 0x01;
/// Packet indicator for ACL data.
pub const ACL_DATA: u8 = 0x02;
/// Packet indicator for SCO data.
pub const SCO_DATA: u8 = 0x03;
/// Packet indicator for an HCI event.
pub const EVENT: u8 = 0x04;

/// The kind of HCI packet, from its indicator byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// HCI command.
    Command,
    /// ACL data.
    AclData,
    /// SCO data.
    ScoData,
    /// HCI event.
    Event,
}

impl Kind {
    /// The indicator byte for this kind.
    pub const fn indicator(self) -> u8 {
        match self {
            Kind::Command => COMMAND,
            Kind::AclData => ACL_DATA,
            Kind::ScoData => SCO_DATA,
            Kind::Event => EVENT,
        }
    }

    /// The kind for an indicator byte, if it is one of the four.
    pub const fn from_indicator(byte: u8) -> Option<Kind> {
        match byte {
            COMMAND => Some(Kind::Command),
            ACL_DATA => Some(Kind::AclData),
            SCO_DATA => Some(Kind::ScoData),
            EVENT => Some(Kind::Event),
            _ => None,
        }
    }

    /// Bytes of HCI header after the indicator, for this kind.
    const fn header_len(self) -> usize {
        match self {
            Kind::Command => 3,
            Kind::AclData => 4,
            Kind::ScoData => 3,
            Kind::Event => 2,
        }
    }
}

/// A decoded packet. Borrows the HCI body (header and payload) from the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet<'a> {
    /// The packet kind.
    pub kind: Kind,
    /// The HCI packet after the indicator byte: header and payload.
    pub body: &'a [u8],
}

/// The data length declared by an HCI header, given the kind.
fn declared_len(kind: Kind, header: &[u8]) -> usize {
    match kind {
        Kind::Command => header[2] as usize,
        Kind::AclData => u16::from_le_bytes([header[2], header[3]]) as usize,
        Kind::ScoData => header[2] as usize,
        Kind::Event => header[1] as usize,
    }
}

/// Encodes one packet into `out` and returns the number of bytes written.
///
/// `body` is the HCI packet after the indicator: the header and the payload.
/// Its declared length must match its size, or `encode` fails with `Short`.
pub fn encode(kind: Kind, body: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let header = kind.header_len();
    if body.len() < header {
        return Err(Error::Short { need: header });
    }
    let need = declared_len(kind, body) + header;
    if body.len() < need {
        return Err(Error::Short { need });
    }
    if body.len() > need {
        return Err(Error::PayloadTooLong {
            len: body.len() - header,
        });
    }
    let total = 1 + body.len();
    if out.len() < total {
        return Err(Error::BufferTooSmall { need: total });
    }
    out[0] = kind.indicator();
    out[1..total].copy_from_slice(body);
    Ok(total)
}

/// Decodes the first packet in `input`. Returns it with the bytes it used.
pub fn decode(input: &[u8]) -> Result<(Packet<'_>, usize), Error> {
    let Some(&indicator) = input.first() else {
        return Err(Error::Short { need: 2 });
    };
    let Some(kind) = Kind::from_indicator(indicator) else {
        return Err(Error::BadIndicator(indicator));
    };
    let header = kind.header_len();
    if input.len() < 1 + header {
        return Err(Error::Short { need: 1 + header });
    }
    let total = 1 + header + declared_len(kind, &input[1..]);
    if input.len() < total {
        return Err(Error::Short { need: total });
    }
    Ok((
        Packet {
            kind,
            body: &input[1..total],
        },
        total,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HCI_Reset: opcode 0x0C03, no parameters.
    const HCI_RESET: [u8; 4] = [0x01, 0x03, 0x0C, 0x00];

    /// Command Complete for HCI_Reset, status success: event 0x0E, params 04 01 03 0C 00.
    const COMMAND_COMPLETE: [u8; 7] = [0x04, 0x0E, 0x04, 0x01, 0x03, 0x0C, 0x00];

    #[test]
    fn encodes_the_public_hci_reset_vector() {
        let mut out = [0u8; 8];
        let n = encode(Kind::Command, &HCI_RESET[1..], &mut out).unwrap();
        assert_eq!(&out[..n], HCI_RESET);
    }

    #[test]
    fn decodes_the_public_hci_reset_vector() {
        let (packet, used) = decode(&HCI_RESET).unwrap();
        assert_eq!(used, 4);
        assert_eq!(packet.kind, Kind::Command);
        assert_eq!(packet.body, [0x03, 0x0C, 0x00]);
    }

    #[test]
    fn decodes_the_public_command_complete_vector() {
        let (packet, used) = decode(&COMMAND_COMPLETE).unwrap();
        assert_eq!(used, 7);
        assert_eq!(packet.kind, Kind::Event);
        assert_eq!(packet.body[0], 0x0E);
    }

    #[test]
    fn acl_length_is_two_bytes_little_endian() {
        // handle 0x0040 (LE 40 00), length 0x0102 (LE 02 01), then 258 bytes.
        let mut input = [0u8; 1 + 4 + 258];
        input[0] = ACL_DATA;
        input[1] = 0x40;
        input[3] = 0x02;
        input[4] = 0x01;
        let (packet, used) = decode(&input).unwrap();
        assert_eq!(used, input.len());
        assert_eq!(packet.kind, Kind::AclData);
        assert_eq!(packet.body.len(), 4 + 258);
    }

    #[test]
    fn a_short_packet_reports_what_it_needs() {
        assert_eq!(decode(&HCI_RESET[..3]), Err(Error::Short { need: 4 }));
        assert_eq!(decode(&[]), Err(Error::Short { need: 2 }));
        assert_eq!(decode(&[COMMAND, 0x03]), Err(Error::Short { need: 4 }));
    }

    #[test]
    fn an_unknown_indicator_is_rejected() {
        assert_eq!(decode(&[0x05, 0x00]), Err(Error::BadIndicator(0x05)));
    }

    #[test]
    fn encode_rejects_a_body_whose_length_does_not_match() {
        let mut out = [0u8; 8];
        // Command header says 1 parameter byte, but none is given.
        assert_eq!(
            encode(Kind::Command, &[0x03, 0x0C, 0x01], &mut out),
            Err(Error::Short { need: 4 })
        );
        // Header is cut short.
        assert_eq!(
            encode(Kind::Command, &[0x03], &mut out),
            Err(Error::Short { need: 3 })
        );
        // Declared length is 0, but a parameter byte is given.
        assert_eq!(
            encode(Kind::Command, &[0x03, 0x0C, 0x00, 0xFF], &mut out),
            Err(Error::PayloadTooLong { len: 1 })
        );
    }

    #[test]
    fn encode_checks_the_buffer() {
        let mut out = [0u8; 2];
        assert_eq!(
            encode(Kind::Command, &HCI_RESET[1..], &mut out),
            Err(Error::BufferTooSmall { need: 4 })
        );
    }

    #[test]
    fn indicator_round_trips_for_each_kind() {
        for kind in [Kind::Command, Kind::AclData, Kind::ScoData, Kind::Event] {
            assert_eq!(Kind::from_indicator(kind.indicator()), Some(kind));
        }
    }
}
