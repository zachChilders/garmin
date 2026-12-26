//! Raw GCD records: parse a file into ordered records and write them back.
//!
//! A file is the 8-byte signature `GARMINd\0` followed by records. Each record
//! is a `u16` type and a `u16` length, both little-endian, then `length` bytes
//! of payload. The file ends with an end record (type `0xffff`, length 0).
//! Any bytes after the end record are kept as `trailing` so that
//! `to_bytes(parse(f)) == f` holds for every input that parses.

use alloc::vec::Vec;
use core::fmt;

/// The 8-byte file signature.
pub const SIGNATURE: [u8; 8] = *b"GARMINd\0";

/// Record type of the end-of-file marker. Its length is always 0.
pub const END_TYPE: u16 = 0xffff;

/// Size of a record header: `u16` type plus `u16` length.
const HEADER_LEN: usize = 4;

/// Largest payload a single record can hold (the length field is a `u16`).
pub const MAX_PAYLOAD_LEN: usize = u16::MAX as usize;

/// Largest binary payload per record, as in the Python reference
/// (`MAX_BLOCK_LENGTH`). A few stock regions use a larger first record; see
/// the recipe module notes.
pub const MAX_BLOCK_LEN: usize = 0xff00;

/// Errors from parsing or building GCD data. Parsing never panics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The input does not start with `GARMINd\0`.
    BadSignature,
    /// The input ends before the end record, or inside a header or payload.
    /// `offset` is the byte offset where more data was needed.
    Truncated { offset: usize },
    /// A payload is longer than `0xffff` bytes and cannot be encoded.
    PayloadTooLong { len: usize },
    /// An empty record of type `0xffff` would be read back as the end record.
    EndRecordAsData,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadSignature => write!(f, "missing GARMINd signature"),
            Error::Truncated { offset } => {
                write!(f, "input truncated at byte offset {offset}")
            }
            Error::PayloadTooLong { len } => {
                write!(
                    f,
                    "payload of {len} bytes exceeds the {MAX_PAYLOAD_LEN}-byte limit"
                )
            }
            Error::EndRecordAsData => {
                write!(f, "an empty record of type 0xffff is the end marker")
            }
        }
    }
}

/// One record: a type and its raw payload. The length is `payload().len()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    kind: u16,
    payload: Vec<u8>,
}

impl Record {
    /// Builds a record. Fails if `payload` is longer than [`MAX_PAYLOAD_LEN`],
    /// or if the record would be an end marker (type `0xffff`, empty payload).
    pub fn new(kind: u16, payload: Vec<u8>) -> Result<Self, Error> {
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(Error::PayloadTooLong { len: payload.len() });
        }
        if kind == END_TYPE && payload.is_empty() {
            return Err(Error::EndRecordAsData);
        }
        Ok(Record { kind, payload })
    }

    /// The record type.
    pub fn kind(&self) -> u16 {
        self.kind
    }

    /// The raw payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// A parsed GCD file: records in file order, plus any bytes after the end
/// record. The end record itself is not stored; [`Gcd::to_bytes`] writes it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Gcd {
    records: Vec<Record>,
    trailing: Vec<u8>,
}

impl Gcd {
    /// Builds a file from records, with no trailing bytes.
    pub fn from_records(records: Vec<Record>) -> Self {
        Gcd {
            records,
            trailing: Vec::new(),
        }
    }

    /// The records, in file order, excluding the end record.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// Bytes that followed the end record in the parsed input.
    pub fn trailing(&self) -> &[u8] {
        &self.trailing
    }

    /// Serializes the signature, the records, exactly one end record, and
    /// the trailing bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let body: usize = self
            .records
            .iter()
            .map(|r| HEADER_LEN + r.payload.len())
            .sum();
        let mut out = Vec::with_capacity(SIGNATURE.len() + body + HEADER_LEN + self.trailing.len());
        out.extend_from_slice(&SIGNATURE);
        for record in &self.records {
            // Lengths are checked in `Record::new`, so this cast cannot truncate.
            out.extend_from_slice(&record.kind.to_le_bytes());
            out.extend_from_slice(&(record.payload.len() as u16).to_le_bytes());
            out.extend_from_slice(&record.payload);
        }
        out.extend_from_slice(&END_TYPE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&self.trailing);
        out
    }
}

/// Parses a GCD file into records.
///
/// Checks the signature, then reads records until the end record. A record
/// with type `0xffff` and nonzero length is an ordinary record. Zero-length
/// records of other types are kept with empty payloads. Bytes after the end
/// record are stored in [`Gcd::trailing`]. Returns [`Error::Truncated`] if
/// the input ends before the end record or inside a record.
pub fn parse(input: &[u8]) -> Result<Gcd, Error> {
    let sig_seen = input.len().min(SIGNATURE.len());
    if input[..sig_seen] != SIGNATURE[..sig_seen] {
        return Err(Error::BadSignature);
    }
    if input.len() < SIGNATURE.len() {
        return Err(Error::Truncated {
            offset: input.len(),
        });
    }

    let mut pos = SIGNATURE.len();
    let mut records = Vec::new();
    loop {
        let header = input.get(pos..pos + HEADER_LEN).ok_or(Error::Truncated {
            offset: input.len(),
        })?;
        let kind = u16::from_le_bytes([header[0], header[1]]);
        let len = u16::from_le_bytes([header[2], header[3]]) as usize;
        let is_end = kind == END_TYPE && len == 0;
        pos += HEADER_LEN;

        if is_end {
            return Ok(Gcd {
                records,
                trailing: input[pos..].to_vec(),
            });
        }

        let end = pos.checked_add(len).ok_or(Error::Truncated {
            offset: input.len(),
        })?;
        let payload = input.get(pos..end).ok_or(Error::Truncated {
            offset: input.len(),
        })?;
        records.push(Record {
            kind,
            payload: payload.to_vec(),
        });
        pos = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Signature, then the given raw record bytes, then the end record.
    fn file(body: &[u8]) -> Vec<u8> {
        let mut v = SIGNATURE.to_vec();
        v.extend_from_slice(body);
        v.extend_from_slice(&[0xff, 0xff, 0x00, 0x00]);
        v
    }

    #[test]
    fn empty_file_round_trips() {
        let bytes = file(&[]);
        let gcd = parse(&bytes).unwrap();
        assert!(gcd.records().is_empty());
        assert!(gcd.trailing().is_empty());
        assert_eq!(gcd.to_bytes(), bytes);
    }

    #[test]
    fn records_keep_order_and_payloads() {
        let bytes = file(&[
            0x03, 0x00, 0x02, 0x00, 0xaa, 0xbb, // type 3, len 2
            0x01, 0x00, 0x00, 0x00, // type 1, len 0
            0x02, 0x00, 0x01, 0x00, 0x7f, // type 2, len 1
        ]);
        let gcd = parse(&bytes).unwrap();
        let recs = gcd.records();
        assert_eq!(recs.len(), 3);
        assert_eq!((recs[0].kind(), recs[0].payload()), (3, &[0xaa, 0xbb][..]));
        assert_eq!((recs[1].kind(), recs[1].payload()), (1, &[][..]));
        assert_eq!((recs[2].kind(), recs[2].payload()), (2, &[0x7f][..]));
        assert_eq!(gcd.to_bytes(), bytes);
    }

    #[test]
    fn zero_length_records_round_trip() {
        let bytes = file(&[0x05, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00]);
        let gcd = parse(&bytes).unwrap();
        assert_eq!(gcd.records().len(), 2);
        assert!(gcd.records().iter().all(|r| r.payload().is_empty()));
        assert_eq!(gcd.to_bytes(), bytes);
    }

    #[test]
    fn nonzero_length_ffff_is_an_ordinary_record() {
        let bytes = file(&[0xff, 0xff, 0x01, 0x00, 0x42]);
        let gcd = parse(&bytes).unwrap();
        assert_eq!(gcd.records()[0].kind(), END_TYPE);
        assert_eq!(gcd.records()[0].payload(), &[0x42]);
        assert_eq!(gcd.to_bytes(), bytes);
    }

    #[test]
    fn trailing_bytes_are_kept() {
        let mut bytes = file(&[0x03, 0x00, 0x01, 0x00, 0x11]);
        bytes.extend_from_slice(b"tail");
        let gcd = parse(&bytes).unwrap();
        assert_eq!(gcd.trailing(), b"tail");
        assert_eq!(gcd.to_bytes(), bytes);
    }

    #[test]
    fn bad_signature_is_rejected() {
        let mut bytes = file(&[]);
        bytes[7] = b'X';
        assert_eq!(parse(&bytes), Err(Error::BadSignature));
        assert_eq!(parse(b"GARMIN"), Err(Error::Truncated { offset: 6 }));
        assert_eq!(parse(b"XARMIN"), Err(Error::BadSignature));
        assert_eq!(parse(b""), Err(Error::Truncated { offset: 0 }));
    }

    #[test]
    fn truncated_input_is_an_error_not_a_panic() {
        let full = file(&[0x03, 0x00, 0x02, 0x00, 0xaa, 0xbb]);
        // Every prefix shorter than the whole file must fail cleanly.
        for cut in 0..full.len() {
            let result = parse(&full[..cut]);
            assert!(
                matches!(
                    result,
                    Err(Error::Truncated { .. }) | Err(Error::BadSignature)
                ),
                "prefix of {cut} bytes gave {result:?}"
            );
        }
        assert!(parse(&full).is_ok());
    }

    #[test]
    fn missing_end_record_is_truncated() {
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&[0x03, 0x00, 0x00, 0x00]);
        assert_eq!(
            parse(&bytes),
            Err(Error::Truncated {
                offset: bytes.len()
            })
        );
    }

    #[test]
    fn payload_length_past_end_is_truncated() {
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&[0x03, 0x00, 0x10, 0x00, 0x01]);
        assert_eq!(
            parse(&bytes),
            Err(Error::Truncated {
                offset: bytes.len()
            })
        );
    }

    #[test]
    fn writer_emits_exactly_one_end_record() {
        let gcd = Gcd::from_records(vec![Record::new(3, vec![1, 2]).unwrap()]);
        let bytes = gcd.to_bytes();
        assert_eq!(
            bytes,
            [
                &SIGNATURE[..],
                &[0x03, 0x00, 0x02, 0x00, 1, 2, 0xff, 0xff, 0, 0]
            ]
            .concat()
        );
        // Parsing the output again must not see a second end record as data.
        assert_eq!(parse(&bytes).unwrap().records().len(), 1);
    }

    #[test]
    fn record_rejects_oversized_payload() {
        let big = vec![0u8; MAX_PAYLOAD_LEN + 1];
        assert_eq!(
            Record::new(1, big),
            Err(Error::PayloadTooLong {
                len: MAX_PAYLOAD_LEN + 1
            })
        );
        assert!(Record::new(1, vec![0u8; MAX_PAYLOAD_LEN]).is_ok());
    }

    #[test]
    fn record_rejects_empty_end_type() {
        assert_eq!(Record::new(END_TYPE, vec![]), Err(Error::EndRecordAsData));
        assert!(Record::new(END_TYPE, vec![0x42]).is_ok());
    }
}
