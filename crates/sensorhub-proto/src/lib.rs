//! Host to sensor-hub frame codec. `no_std`, no allocation.
//!
//! UNVERIFIED ON HARDWARE. The frame layout below is an inference, not a confirmed format.
//! The sync byte, the length width and byte order, the message-type field, and the CRC
//! polynomial are all hypotheses. See `docs/re/sensorhub-proto.md` for what the firmware
//! strings do and do not show. Treat every constant here as inferred until a frame captured
//! from the real link (checkpoint C-P4-3) confirms it.
//!
//! Inferred layout (all little-endian):
//!
//! ```text
//! +------+--------+--------+------+-----------------+--------+--------+
//! | sync | len lo | len hi | type | payload (len)   | crc lo | crc hi |
//! +------+--------+--------+------+-----------------+--------+--------+
//! ```
//!
//! `len` counts the payload only. The CRC is CRC-16/CCITT-FALSE over `type` and the payload.

#![no_std]

/// Inferred sync byte. Not confirmed.
pub const SYNC: u8 = 0xA5;

/// Bytes before the payload: sync, length (2), type.
pub const HEADER_LEN: usize = 4;

/// Bytes after the payload: CRC.
pub const TRAILER_LEN: usize = 2;

/// Largest payload this codec accepts. Inferred limit, not confirmed.
pub const MAX_PAYLOAD: usize = 512;

/// Errors from encoding or decoding a frame. Decoding never panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The input ends before the frame does. `need` is the total frame length, if known.
    Short { need: usize },
    /// The first byte is not [`SYNC`].
    BadSync(u8),
    /// The declared payload is longer than [`MAX_PAYLOAD`].
    TooLong(usize),
    /// The CRC in the frame does not match the computed one.
    BadCrc { expected: u16, actual: u16 },
    /// The output buffer cannot hold the encoded frame.
    OutputTooSmall { need: usize },
}

/// A decoded frame, borrowing its payload from the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    /// Message type. Values are not yet mapped to names.
    pub msg_type: u8,
    pub payload: &'a [u8],
}

/// CRC-16/CCITT-FALSE: polynomial `0x1021`, initial value `0xFFFF`, no reflection, no final XOR.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Total encoded length of a frame with `payload_len` bytes of payload.
pub const fn frame_len(payload_len: usize) -> usize {
    HEADER_LEN + payload_len + TRAILER_LEN
}

/// Encodes one frame into `out` and returns the number of bytes written.
pub fn encode(msg_type: u8, payload: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    if payload.len() > MAX_PAYLOAD {
        return Err(Error::TooLong(payload.len()));
    }
    let need = frame_len(payload.len());
    if out.len() < need {
        return Err(Error::OutputTooSmall { need });
    }
    let len = payload.len() as u16;
    out[0] = SYNC;
    out[1..3].copy_from_slice(&len.to_le_bytes());
    out[3] = msg_type;
    out[HEADER_LEN..HEADER_LEN + payload.len()].copy_from_slice(payload);
    let crc = crc16(&out[3..HEADER_LEN + payload.len()]);
    let end = HEADER_LEN + payload.len();
    out[end..end + TRAILER_LEN].copy_from_slice(&crc.to_le_bytes());
    Ok(need)
}

/// Decodes the frame at the start of `input`. Returns the frame and the bytes it used.
pub fn decode(input: &[u8]) -> Result<(Frame<'_>, usize), Error> {
    let Some(&sync) = input.first() else {
        return Err(Error::Short { need: HEADER_LEN });
    };
    if sync != SYNC {
        return Err(Error::BadSync(sync));
    }
    if input.len() < HEADER_LEN {
        return Err(Error::Short { need: HEADER_LEN });
    }
    let len = usize::from(u16::from_le_bytes([input[1], input[2]]));
    if len > MAX_PAYLOAD {
        return Err(Error::TooLong(len));
    }
    let need = frame_len(len);
    if input.len() < need {
        return Err(Error::Short { need });
    }
    let msg_type = input[3];
    let payload = &input[HEADER_LEN..HEADER_LEN + len];
    let end = HEADER_LEN + len;
    let actual = u16::from_le_bytes([input[end], input[end + 1]]);
    let expected = crc16(&input[3..end]);
    if actual != expected {
        return Err(Error::BadCrc { expected, actual });
    }
    Ok((Frame { msg_type, payload }, need))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_standard_check_value() {
        // CRC-16/CCITT-FALSE check value for "123456789" is 0x29B1.
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn round_trip_with_payload() {
        let mut buf = [0u8; 32];
        let n = encode(0x42, b"hello", &mut buf).unwrap();
        assert_eq!(n, frame_len(5));
        let (frame, used) = decode(&buf[..n]).unwrap();
        assert_eq!(used, n);
        assert_eq!(frame.msg_type, 0x42);
        assert_eq!(frame.payload, b"hello");
    }

    #[test]
    fn round_trip_empty_payload() {
        let mut buf = [0u8; 8];
        let n = encode(0x01, &[], &mut buf).unwrap();
        let (frame, _) = decode(&buf[..n]).unwrap();
        assert!(frame.payload.is_empty());
        assert_eq!(frame.msg_type, 0x01);
    }

    #[test]
    fn round_trip_max_payload() {
        let payload = [0x5Au8; MAX_PAYLOAD];
        let mut buf = [0u8; MAX_PAYLOAD + 8];
        let n = encode(0x07, &payload, &mut buf).unwrap();
        let (frame, _) = decode(&buf[..n]).unwrap();
        assert_eq!(frame.payload, &payload[..]);
    }

    #[test]
    fn decode_reports_how_much_it_used() {
        // Two frames back to back: decode takes only the first.
        let mut buf = [0u8; 32];
        let a = encode(1, b"ab", &mut buf).unwrap();
        let b = encode(2, b"cde", &mut buf[a..]).unwrap();
        let (first, used) = decode(&buf[..a + b]).unwrap();
        assert_eq!(used, a);
        assert_eq!(first.payload, b"ab");
        let (second, _) = decode(&buf[a..a + b]).unwrap();
        assert_eq!(second.payload, b"cde");
    }

    #[test]
    fn bad_sync_is_rejected() {
        let mut buf = [0u8; 8];
        let n = encode(1, b"x", &mut buf).unwrap();
        buf[0] = 0x00;
        assert_eq!(decode(&buf[..n]), Err(Error::BadSync(0x00)));
    }

    #[test]
    fn short_input_reports_the_needed_length() {
        let mut buf = [0u8; 16];
        let n = encode(1, b"abcd", &mut buf).unwrap();
        assert_eq!(decode(&buf[..n - 1]), Err(Error::Short { need: n }));
        assert_eq!(decode(&buf[..2]), Err(Error::Short { need: HEADER_LEN }));
        assert_eq!(decode(&[]), Err(Error::Short { need: HEADER_LEN }));
    }

    #[test]
    fn corrupted_payload_fails_the_crc() {
        let mut buf = [0u8; 16];
        let n = encode(1, b"abcd", &mut buf).unwrap();
        buf[HEADER_LEN] ^= 0x01;
        assert!(matches!(decode(&buf[..n]), Err(Error::BadCrc { .. })));
    }

    #[test]
    fn oversized_declared_length_is_rejected_without_reading_past_input() {
        let input = [SYNC, 0xFF, 0xFF, 0x01];
        assert_eq!(decode(&input), Err(Error::TooLong(0xFFFF)));
    }

    #[test]
    fn encode_checks_output_and_payload_sizes() {
        let mut small = [0u8; 3];
        assert_eq!(
            encode(1, b"ab", &mut small),
            Err(Error::OutputTooSmall { need: frame_len(2) })
        );
        let big = [0u8; MAX_PAYLOAD + 1];
        let mut out = [0u8; MAX_PAYLOAD + 16];
        assert_eq!(
            encode(1, &big, &mut out),
            Err(Error::TooLong(MAX_PAYLOAD + 1))
        );
    }

    #[test]
    fn decode_never_panics_on_short_or_odd_inputs() {
        // Every prefix of a valid frame, and every single-byte input, must return an error or a frame.
        let mut buf = [0u8; 16];
        let n = encode(9, b"sensor", &mut buf).unwrap();
        for cut in 0..n {
            assert!(decode(&buf[..cut]).is_err(), "prefix {cut} must not decode");
        }
        for b in 0..=255u8 {
            let _ = decode(&[b]);
        }
    }
}
