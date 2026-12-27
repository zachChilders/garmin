//! ANT message frame, from the public ANT message protocol.
//!
//! Layout: `sync (0xA4) | length | message id | payload (length bytes) | checksum`.
//! The checksum is the XOR of every byte before it, sync included.
//!
//! UNVERIFIED ON HARDWARE. This matches the public ANT framing. Nothing here
//! confirms that the CYW20719 host link uses it.

use crate::Error;

/// Start-of-frame byte, from the public ANT message protocol.
pub const SYNC: u8 = 0xA4;

/// Bytes before the payload: sync, length, message id.
pub const HEADER_LEN: usize = 3;

/// Largest payload: the length field is one byte.
pub const MAX_PAYLOAD: usize = 255;

/// A decoded message. Borrows the payload from the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message<'a> {
    /// ANT message ID.
    pub id: u8,
    /// Payload bytes, without the header or checksum.
    pub payload: &'a [u8],
}

/// XOR of all bytes. The ANT checksum.
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |acc, b| acc ^ b)
}

/// Encodes one message into `out` and returns the number of bytes written.
pub fn encode(id: u8, payload: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    if payload.len() > MAX_PAYLOAD {
        return Err(Error::PayloadTooLong { len: payload.len() });
    }
    let total = HEADER_LEN + payload.len() + 1;
    if out.len() < total {
        return Err(Error::BufferTooSmall { need: total });
    }
    out[0] = SYNC;
    out[1] = payload.len() as u8;
    out[2] = id;
    out[HEADER_LEN..HEADER_LEN + payload.len()].copy_from_slice(payload);
    out[total - 1] = checksum(&out[..total - 1]);
    Ok(total)
}

/// Decodes the first message in `input`. Returns it with the bytes it used.
pub fn decode(input: &[u8]) -> Result<(Message<'_>, usize), Error> {
    let Some(&sync) = input.first() else {
        return Err(Error::Short {
            need: HEADER_LEN + 1,
        });
    };
    if sync != SYNC {
        return Err(Error::BadStart(sync));
    }
    if input.len() < HEADER_LEN {
        return Err(Error::Short {
            need: HEADER_LEN + 1,
        });
    }
    let len = input[1] as usize;
    let total = HEADER_LEN + len + 1;
    if input.len() < total {
        return Err(Error::Short { need: total });
    }
    let expected = checksum(&input[..total - 1]);
    let found = input[total - 1];
    if expected != found {
        return Err(Error::BadChecksum { expected, found });
    }
    let message = Message {
        id: input[2],
        payload: &input[HEADER_LEN..HEADER_LEN + len],
    };
    Ok((message, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Public ANT vector: Reset System (message 0x4A, one zero byte).
    const RESET_SYSTEM: [u8; 5] = [0xA4, 0x01, 0x4A, 0x00, 0xEF];

    #[test]
    fn encodes_the_public_reset_system_vector() {
        let mut out = [0u8; 16];
        let n = encode(0x4A, &[0x00], &mut out).unwrap();
        assert_eq!(&out[..n], RESET_SYSTEM);
    }

    #[test]
    fn decodes_the_public_reset_system_vector() {
        let (msg, used) = decode(&RESET_SYSTEM).unwrap();
        assert_eq!(used, 5);
        assert_eq!(msg.id, 0x4A);
        assert_eq!(msg.payload, [0x00]);
    }

    #[test]
    fn round_trip_with_a_full_payload() {
        let payload: [u8; MAX_PAYLOAD] = core::array::from_fn(|i| i as u8);
        let mut out = [0u8; HEADER_LEN + MAX_PAYLOAD + 1];
        let n = encode(0x4E, &payload, &mut out).unwrap();
        assert_eq!(n, out.len());
        let (msg, used) = decode(&out).unwrap();
        assert_eq!(used, n);
        assert_eq!(msg.id, 0x4E);
        assert_eq!(msg.payload, payload);
    }

    #[test]
    fn a_flipped_byte_fails_the_checksum() {
        let mut bad = RESET_SYSTEM;
        bad[3] ^= 0x01;
        assert_eq!(
            decode(&bad),
            Err(Error::BadChecksum {
                expected: 0xEF ^ 0x01,
                found: 0xEF
            })
        );
    }

    #[test]
    fn a_short_input_reports_what_it_needs() {
        assert_eq!(decode(&RESET_SYSTEM[..4]), Err(Error::Short { need: 5 }));
        assert_eq!(decode(&[]), Err(Error::Short { need: 4 }));
        assert_eq!(decode(&[SYNC, 0x01]), Err(Error::Short { need: 4 }));
    }

    #[test]
    fn a_wrong_sync_byte_is_rejected() {
        assert_eq!(
            decode(&[0xA5, 0x00, 0x4A, 0xEF]),
            Err(Error::BadStart(0xA5))
        );
    }

    #[test]
    fn encode_checks_length_and_buffer() {
        let mut out = [0u8; 4];
        assert_eq!(
            encode(0x4A, &[0x00], &mut out),
            Err(Error::BufferTooSmall { need: 5 })
        );
        let big = [0u8; MAX_PAYLOAD + 1];
        let mut out = [0u8; 300];
        assert_eq!(
            encode(0x4A, &big, &mut out),
            Err(Error::PayloadTooLong {
                len: MAX_PAYLOAD + 1
            })
        );
    }

    #[test]
    fn decode_takes_only_the_first_message() {
        let mut two = [0u8; 10];
        two[..5].copy_from_slice(&RESET_SYSTEM);
        two[5..].copy_from_slice(&RESET_SYSTEM);
        let (_, used) = decode(&two).unwrap();
        assert_eq!(used, 5);
    }
}
