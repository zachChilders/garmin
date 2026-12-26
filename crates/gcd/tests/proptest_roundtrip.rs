//! Property tests: random valid record lists round-trip, and a type-1 fixer
//! computed with `Checksum` makes the file valid.

use gcd::{parse, Checksum, Gcd, Record, END_TYPE};
use proptest::collection::vec;
use proptest::prelude::*;

/// Any record, except the empty `0xffff` record that `Record::new` rejects.
fn record_strategy() -> impl Strategy<Value = Record> {
    (any::<u16>(), vec(any::<u8>(), 0..48))
        .prop_filter("empty 0xffff is the end marker", |(kind, payload)| {
            !(*kind == END_TYPE && payload.is_empty())
        })
        .prop_map(|(kind, payload)| Record::new(kind, payload).unwrap())
}

/// Bytes an arbitrary `Gcd` serializes to, with the same records re-parsed.
fn serialize(records: &[Record]) -> Vec<u8> {
    Gcd::from_records(records.to_vec()).to_bytes()
}

/// Size of the record header for one record: type plus length.
const HEADER: usize = 4;
/// Signature length.
const SIG: usize = 8;

proptest! {
    #[test]
    fn random_records_round_trip(records in vec(record_strategy(), 0..24)) {
        let bytes = serialize(&records);
        let gcd = parse(&bytes).unwrap();
        prop_assert_eq!(gcd.records(), &records[..]);
        prop_assert!(gcd.trailing().is_empty());
        prop_assert_eq!(gcd.to_bytes(), bytes);
    }

    #[test]
    fn random_records_with_trailing_bytes_round_trip(
        records in vec(record_strategy(), 0..24),
        tail in vec(any::<u8>(), 0..32),
    ) {
        let mut bytes = serialize(&records);
        bytes.extend_from_slice(&tail);
        let gcd = parse(&bytes).unwrap();
        prop_assert_eq!(gcd.records(), &records[..]);
        prop_assert_eq!(gcd.trailing(), &tail[..]);
        prop_assert_eq!(gcd.to_bytes(), bytes);
    }

    #[test]
    fn fixer_makes_checksum_valid_and_any_flip_breaks_it(
        prefix in vec(record_strategy(), 0..16),
        suffix in vec(record_strategy(), 0..16),
        flip_at in any::<usize>(),
        flip_by in 1u8..=255,
    ) {
        // Placeholder fixer: a type-1 record with a one-byte payload.
        let mut records = prefix.clone();
        records.push(Record::new(1, vec![0]).unwrap());
        records.extend(suffix.iter().cloned());

        // The fixer byte sits after the signature, the prefix records, and
        // the type-1 header.
        let prefix_body: usize = prefix.iter().map(|r| HEADER + r.payload().len()).sum();
        let fixer_at = SIG + prefix_body + HEADER;

        let placeholder = serialize(&records);
        let fixer = {
            let mut c = Checksum::new();
            c.add(&placeholder[..fixer_at]);
            c.fixer()
        };

        records[prefix.len()] = Record::new(1, vec![fixer]).unwrap();
        let bytes = serialize(&records);
        prop_assert_eq!(bytes[fixer_at], fixer);

        // Valid through the fixer byte.
        let mut c = Checksum::new();
        c.add(&bytes[..=fixer_at]);
        prop_assert!(c.is_valid());

        // Changing any byte through the fixer breaks the sum, because the
        // delta is nonzero mod 256.
        let idx = flip_at % (fixer_at + 1);
        let mut broken = bytes.clone();
        broken[idx] = broken[idx].wrapping_add(flip_by);
        let mut c = Checksum::new();
        c.add(&broken[..=fixer_at]);
        prop_assert!(!c.is_valid());

        // The parser still round-trips the fixed file.
        prop_assert_eq!(parse(&bytes).unwrap().to_bytes(), bytes);
    }
}
