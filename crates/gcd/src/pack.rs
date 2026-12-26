//! Packing: replace the payload of named binary regions in a template GCD.
//!
//! Every record of the template is copied unchanged, except for the regions
//! being replaced. For each replaced region, the field list is copied as it
//! is, and its values change in two places: the binary length (`0x2015`)
//! becomes the new payload length, and the version (`0x100d`) is set when a
//! version is given. The payload is split into records of at most
//! [`MAX_BLOCK_LEN`] bytes, and the checksums are fixed last.

use alloc::vec::Vec;
use core::fmt;

use crate::checksum::fix_rectifiers;
use crate::descriptor::{
    self, binaries, Descriptor, Value, FID_BINARY_LEN, FID_VERSION, TYPE_VALUES,
};
use crate::record::{Error as RecordError, Gcd, Record, MAX_BLOCK_LEN};

/// Errors from packing a template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The same block type was given more than once.
    DuplicateRegion { block_type: u16 },
    /// The template has no region of this block type whose binary records
    /// directly follow its field list and values.
    UnknownRegion { block_type: u16 },
    /// A descriptor being replaced has no field that packing has to set.
    MissingField { id: u16 },
    /// The payload is longer than the `u32` length field can hold.
    TooLong { len: usize },
    /// The packed file does not read back with the requested payload. The
    /// region's binary records are not where the template's descriptor says.
    Layout { block_type: u16 },
    /// The template could not be read.
    Descriptor(descriptor::Error),
    /// A record could not be built.
    Record(RecordError),
}

impl From<descriptor::Error> for Error {
    fn from(e: descriptor::Error) -> Self {
        Error::Descriptor(e)
    }
}

impl From<RecordError> for Error {
    fn from(e: RecordError) -> Self {
        Error::Record(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::DuplicateRegion { block_type } => {
                write!(f, "region 0x{block_type:04x} was given twice")
            }
            Error::UnknownRegion { block_type } => write!(
                f,
                "the template has no region 0x{block_type:04x} with binary records after its values"
            ),
            Error::MissingField { id } => write!(f, "descriptor lacks field 0x{id:04x}"),
            Error::TooLong { len } => write!(f, "payload of {len} bytes is too long"),
            Error::Layout { block_type } => write!(
                f,
                "region 0x{block_type:04x} does not read back with its payload"
            ),
            Error::Descriptor(e) => write!(f, "{e}"),
            Error::Record(e) => write!(f, "{e}"),
        }
    }
}

/// Replaces the payload of each region named in `regions`.
///
/// `regions` gives `(block type, payload)` pairs. Regions not named are copied
/// unchanged. If `version` is `Some`, it is written to field `0x100d` of each
/// replaced descriptor. The result has exactly one end record and valid
/// checksums, and it is checked to read back with each new payload.
pub fn pack(template: &Gcd, regions: &[(u16, &[u8])], version: Option<u16>) -> Result<Gcd, Error> {
    for (i, (block, _)) in regions.iter().enumerate() {
        if regions[..i].iter().any(|(b, _)| b == block) {
            return Err(Error::DuplicateRegion { block_type: *block });
        }
    }

    let records = template.records();
    let mut out = Vec::with_capacity(records.len());
    let mut replaced = Vec::new();
    let mut i = 0;
    while i < records.len() {
        if let Some(run) = descriptor::run_at(records, i)? {
            if let Some(&(_, payload)) = regions.iter().find(|(b, _)| *b == run.block) {
                let mut descriptor = run.descriptor;
                let len = u32::try_from(payload.len())
                    .map_err(|_| Error::TooLong { len: payload.len() })?;
                set(&mut descriptor, FID_BINARY_LEN, Value::U32(len))?;
                if let Some(version) = version {
                    set(&mut descriptor, FID_VERSION, Value::U16(version))?;
                }
                out.push(records[i].clone());
                out.push(Record::new(TYPE_VALUES, descriptor.values_payload())?);
                for chunk in payload.chunks(MAX_BLOCK_LEN) {
                    out.push(Record::new(run.block, chunk.to_vec())?);
                }
                replaced.push(run.block);
                i = run.end;
                continue;
            }
        }
        out.push(records[i].clone());
        i += 1;
    }

    for (block, _) in regions {
        if !replaced.contains(block) {
            return Err(Error::UnknownRegion { block_type: *block });
        }
    }

    let packed = Gcd::from_records(fix_rectifiers(out)?);

    let found = binaries(&packed)?;
    for &(block, payload) in regions {
        let reads_back = found.iter().any(|b| {
            b.descriptor().block_type() == Some(block)
                && b.payload() == payload
                && b.descriptor().binary_len() == Some(payload.len() as u32)
        });
        if !reads_back {
            return Err(Error::Layout { block_type: block });
        }
    }
    Ok(packed)
}

fn set(descriptor: &mut Descriptor, id: u16, value: Value) -> Result<(), Error> {
    if descriptor.set_value(id, value) {
        Ok(())
    } else {
        Err(Error::MissingField { id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// One descriptor's records: a field list (block type, binary length,
    /// version), its values, and the binary records of `data`.
    fn region(block: u16, version: u16, data: &[u8]) -> Vec<Record> {
        let mut values = Vec::new();
        values.extend_from_slice(&block.to_le_bytes());
        values.extend_from_slice(&(data.len() as u32).to_le_bytes());
        values.extend_from_slice(&version.to_le_bytes());
        vec![
            // Field list [0x100a, 0x2015, 0x100d, 0x5003].
            Record::new(0x0006, vec![0x0a, 0x10, 0x15, 0x20, 0x0d, 0x10, 0x03, 0x50]).unwrap(),
            Record::new(0x0007, values).unwrap(),
            Record::new(block, data.to_vec()).unwrap(),
        ]
    }

    fn template() -> Gcd {
        let mut records = region(0x0505, 1, &[1, 2, 3, 4]);
        records.extend(region(0x02bd, 2, &[5, 6]));
        Gcd::from_records(records)
    }

    #[test]
    fn replaces_the_payload_and_sets_the_length() {
        let packed = pack(&template(), &[(0x0505, &[9, 8, 7])], None).unwrap();
        let found = binaries(&packed).unwrap();
        assert_eq!(found[0].payload(), [9, 8, 7]);
        assert_eq!(found[0].descriptor().binary_len(), Some(3));
        assert_eq!(found[0].descriptor().version(), Some(1));
    }

    #[test]
    fn other_regions_are_copied_unchanged() {
        let before = template();
        let packed = pack(&before, &[(0x0505, &[9])], None).unwrap();
        let found = binaries(&packed).unwrap();
        assert_eq!(found[1].payload(), [5, 6]);
        assert_eq!(found[1].descriptor().version(), Some(2));
        assert_eq!(found[1].descriptor().binary_len(), Some(2));
    }

    #[test]
    fn version_is_set_on_replaced_regions_only() {
        let packed = pack(&template(), &[(0x0505, &[9])], Some(0x055b)).unwrap();
        let found = binaries(&packed).unwrap();
        assert_eq!(found[0].descriptor().version(), Some(0x055b));
        assert_eq!(found[1].descriptor().version(), Some(2));
    }

    #[test]
    fn payload_is_split_at_the_block_limit() {
        let data = vec![0x33u8; MAX_BLOCK_LEN + 3];
        let packed = pack(&template(), &[(0x0505, &data)], None).unwrap();
        let sizes: Vec<usize> = packed
            .records()
            .iter()
            .filter(|r| r.kind() == 0x0505)
            .map(|r| r.payload().len())
            .collect();
        assert_eq!(sizes, [MAX_BLOCK_LEN, 3]);
        assert_eq!(binaries(&packed).unwrap()[0].payload(), data);
    }

    #[test]
    fn unknown_region_is_an_error() {
        assert_eq!(
            pack(&template(), &[(0x0401, &[1])], None),
            Err(Error::UnknownRegion { block_type: 0x0401 })
        );
    }

    #[test]
    fn duplicate_region_is_an_error() {
        assert_eq!(
            pack(&template(), &[(0x0505, &[1]), (0x0505, &[2])], None),
            Err(Error::DuplicateRegion { block_type: 0x0505 })
        );
    }

    #[test]
    fn version_needs_a_version_field() {
        let gcd = Gcd::from_records(vec![
            // Field list [0x100a, 0x2015, 0x5003]: no version field.
            Record::new(0x0006, vec![0x0a, 0x10, 0x15, 0x20, 0x03, 0x50]).unwrap(),
            Record::new(0x0007, vec![0x05, 0x05, 0x01, 0x00, 0x00, 0x00]).unwrap(),
            Record::new(0x0505, vec![1]).unwrap(),
        ]);
        assert_eq!(
            pack(&gcd, &[(0x0505, &[9])], Some(3)),
            Err(Error::MissingField { id: FID_VERSION })
        );
    }
}
