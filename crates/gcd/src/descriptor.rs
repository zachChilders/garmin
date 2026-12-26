//! Type 6 field lists, type 7 values, and the binary records they describe.
//!
//! A type-6 record lists 16-bit field ids, terminated by `0x5003`. The type-7
//! record that follows holds one value per id, packed little-endian and in the
//! same order. Each id fixes the value's width (see [`width`]). The binary
//! records after a type-7 record hold the payload of the region named by field
//! `0x100a` (block type). Field `0x2015` is the total length of that payload.

use alloc::vec::Vec;
use core::fmt;

use crate::record::{Gcd, Record};

/// Record type of a field list.
pub const TYPE_FIELD_LIST: u16 = 0x0006;
/// Record type of the values for the preceding field list.
pub const TYPE_VALUES: u16 = 0x0007;
/// Terminates a field list.
pub const FIELD_LIST_END: u16 = 0x5003;

/// Hardware id of the device.
pub const FID_HW_ID: u16 = 0x1009;
/// Block type: the record type of the binary records for this descriptor.
pub const FID_BLOCK_TYPE: u16 = 0x100a;
/// Firmware version.
pub const FID_VERSION: u16 = 0x100d;
/// Total length in bytes of the binary payload.
pub const FID_BINARY_LEN: u16 = 0x2015;

/// Wire width of a field value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// One byte.
    U8,
    /// Two bytes, little-endian.
    U16,
    /// Four bytes, little-endian.
    U32,
    /// 31 raw bytes (field `0x4007`).
    Raw31,
    /// No bytes. Only the `0x5003` terminator has this width.
    Zero,
}

impl Width {
    /// Number of bytes this width occupies in a type-7 payload.
    pub fn size(self) -> usize {
        match self {
            Width::U8 => 1,
            Width::U16 => 2,
            Width::U32 => 4,
            Width::Raw31 => 31,
            Width::Zero => 0,
        }
    }
}

/// The width of field `fid`, or `None` if the id is not in the known table.
///
/// The table matches the field definitions in the Python reference
/// (`grmn/tlv.py`, `TLV6.FIELD_TYPES`). Ids outside it are errors, not guesses.
pub fn width(fid: u16) -> Option<Width> {
    Some(match fid {
        0x000a | 0x000b | 0x000c | 0x0020 => Width::U8,
        0x1009 | 0x100a | 0x100c..=0x1016 => Width::U16,
        0x2015 | 0x2017..=0x201a => Width::U32,
        0x4007 => Width::Raw31,
        FIELD_LIST_END => Width::Zero,
        _ => return None,
    })
}

/// A decoded field value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A one-byte value.
    U8(u8),
    /// A two-byte little-endian value.
    U16(u16),
    /// A four-byte little-endian value.
    U32(u32),
    /// Field `0x4007`: 31 raw bytes.
    Raw31([u8; 31]),
}

impl Value {
    fn decode(width: Width, bytes: &[u8]) -> Option<Value> {
        Some(match width {
            Width::U8 => Value::U8(*bytes.first()?),
            Width::U16 => Value::U16(u16::from_le_bytes(bytes.try_into().ok()?)),
            Width::U32 => Value::U32(u32::from_le_bytes(bytes.try_into().ok()?)),
            Width::Raw31 => Value::Raw31(bytes.try_into().ok()?),
            Width::Zero => return None,
        })
    }

    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Value::U8(v) => out.push(*v),
            Value::U16(v) => out.extend_from_slice(&v.to_le_bytes()),
            Value::U32(v) => out.extend_from_slice(&v.to_le_bytes()),
            Value::Raw31(v) => out.extend_from_slice(v),
        }
    }
}

/// One field of a descriptor: its id and value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    id: u16,
    value: Value,
}

impl Field {
    /// The field id.
    pub fn id(&self) -> u16 {
        self.id
    }

    /// The field value.
    pub fn value(&self) -> &Value {
        &self.value
    }
}

/// Errors from reading field lists, values, and binary records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A field list payload has an odd length, so it is not whole 16-bit ids.
    OddFieldList { len: usize },
    /// A field list does not end with `0x5003`.
    UnterminatedFieldList,
    /// `0x5003` appears before the end of a field list.
    EarlyFieldListEnd,
    /// A field id is not in the known table.
    UnknownField { id: u16 },
    /// A type-7 record has no preceding type-6 record.
    ValuesWithoutFieldList,
    /// A type-6 record is not followed by a type-7 record.
    FieldListWithoutValues,
    /// A type-7 payload does not match the widths its field list implies.
    ValuesLength { expected: usize, actual: usize },
    /// A descriptor lacks a field that binary association needs.
    MissingField { id: u16 },
    /// Binary records for a descriptor do not add up to its declared length.
    BinaryLength {
        block_type: u16,
        declared: u32,
        actual: u64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::OddFieldList { len } => {
                write!(f, "field list of {len} bytes is not whole 16-bit ids")
            }
            Error::UnterminatedFieldList => write!(f, "field list does not end with 0x5003"),
            Error::EarlyFieldListEnd => write!(f, "0x5003 appears inside a field list"),
            Error::UnknownField { id } => write!(f, "unknown field id 0x{id:04x}"),
            Error::ValuesWithoutFieldList => write!(f, "values record has no field list"),
            Error::FieldListWithoutValues => write!(f, "field list has no values record"),
            Error::ValuesLength { expected, actual } => {
                write!(f, "values are {actual} bytes, expected {expected}")
            }
            Error::MissingField { id } => write!(f, "descriptor lacks field 0x{id:04x}"),
            Error::BinaryLength {
                block_type,
                declared,
                actual,
            } => write!(
                f,
                "binary 0x{block_type:04x} has {actual} bytes, declared {declared}"
            ),
        }
    }
}

/// Parses a type-6 payload into field ids. The terminator is not included.
pub fn parse_field_list(payload: &[u8]) -> Result<Vec<u16>, Error> {
    if !payload.len().is_multiple_of(2) {
        return Err(Error::OddFieldList { len: payload.len() });
    }
    let words: Vec<u16> = payload
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    match words.split_last() {
        Some((&FIELD_LIST_END, ids)) => {
            for &id in ids {
                if id == FIELD_LIST_END {
                    return Err(Error::EarlyFieldListEnd);
                }
                if width(id).is_none() {
                    return Err(Error::UnknownField { id });
                }
            }
            Ok(ids.to_vec())
        }
        _ => Err(Error::UnterminatedFieldList),
    }
}

/// A field list with its decoded values: one descriptor of a region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descriptor {
    fields: Vec<Field>,
}

impl Descriptor {
    /// Decodes type-7 `values` against the field ids `fids`.
    pub fn from_values(fids: &[u16], values: &[u8]) -> Result<Self, Error> {
        let mut layout = Vec::with_capacity(fids.len());
        let mut expected = 0usize;
        for &id in fids {
            let w = width(id).ok_or(Error::UnknownField { id })?;
            expected += w.size();
            layout.push((id, w));
        }
        if expected != values.len() {
            return Err(Error::ValuesLength {
                expected,
                actual: values.len(),
            });
        }

        let mut fields = Vec::with_capacity(layout.len());
        let mut pos = 0usize;
        for (id, w) in layout {
            if w == Width::Zero {
                continue;
            }
            let end = pos + w.size();
            let bytes = values.get(pos..end).ok_or(Error::ValuesLength {
                expected,
                actual: values.len(),
            })?;
            let value = Value::decode(w, bytes).ok_or(Error::ValuesLength {
                expected,
                actual: values.len(),
            })?;
            fields.push(Field { id, value });
            pos = end;
        }
        Ok(Descriptor { fields })
    }

    /// All fields, in field-list order.
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    /// The value of field `id`, if the descriptor has it.
    pub fn get(&self, id: u16) -> Option<&Value> {
        self.fields.iter().find(|f| f.id == id).map(|f| &f.value)
    }

    /// Field `0x1009`: hardware id.
    pub fn hw_id(&self) -> Option<u16> {
        match self.get(FID_HW_ID)? {
            Value::U16(v) => Some(*v),
            _ => None,
        }
    }

    /// Field `0x100a`: block type, the record type of the binary records.
    pub fn block_type(&self) -> Option<u16> {
        match self.get(FID_BLOCK_TYPE)? {
            Value::U16(v) => Some(*v),
            _ => None,
        }
    }

    /// Field `0x100d`: firmware version.
    pub fn version(&self) -> Option<u16> {
        match self.get(FID_VERSION)? {
            Value::U16(v) => Some(*v),
            _ => None,
        }
    }

    /// Field `0x2015`: total length of the binary payload.
    pub fn binary_len(&self) -> Option<u32> {
        match self.get(FID_BINARY_LEN)? {
            Value::U32(v) => Some(*v),
            _ => None,
        }
    }

    /// The type-6 payload for this descriptor: its ids, then `0x5003`.
    pub fn field_list_payload(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(2 * (self.fields.len() + 1));
        for field in &self.fields {
            out.extend_from_slice(&field.id.to_le_bytes());
        }
        out.extend_from_slice(&FIELD_LIST_END.to_le_bytes());
        out
    }

    /// The type-7 payload for this descriptor: its values, packed in order.
    pub fn values_payload(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for field in &self.fields {
            field.value.encode(&mut out);
        }
        out
    }

    /// Replaces the value of field `id`. Returns `false`, and changes nothing,
    /// if the descriptor has no such field or the new value has another width.
    pub fn set_value(&mut self, id: u16, value: Value) -> bool {
        let same_width =
            |old: &Value| core::mem::discriminant(old) == core::mem::discriminant(&value);
        match self.fields.iter_mut().find(|f| f.id == id) {
            Some(field) if same_width(&field.value) => {
                field.value = value;
                true
            }
            _ => false,
        }
    }
}

/// A field list, its values, and the binary records of its block type that
/// follow them.
pub(crate) struct Run {
    pub(crate) descriptor: Descriptor,
    pub(crate) block: u16,
    /// Index one past the last binary record.
    pub(crate) end: usize,
}

/// If `records[i]` is a field list, `records[i + 1]` its values, and the
/// records after them are binary records of its block type, returns the run.
pub(crate) fn run_at(records: &[Record], i: usize) -> Result<Option<Run>, Error> {
    let (Some(list), Some(values)) = (records.get(i), records.get(i + 1)) else {
        return Ok(None);
    };
    if list.kind() != TYPE_FIELD_LIST || values.kind() != TYPE_VALUES {
        return Ok(None);
    }
    let fids = parse_field_list(list.payload())?;
    let descriptor = Descriptor::from_values(&fids, values.payload())?;
    let Some(block) = descriptor.block_type() else {
        return Ok(None);
    };
    let start = i + 2;
    let count = records
        .get(start..)
        .unwrap_or(&[])
        .iter()
        .take_while(|r| r.kind() == block)
        .count();
    if count == 0 {
        return Ok(None);
    }
    Ok(Some(Run {
        descriptor,
        block,
        end: start + count,
    }))
}

/// A descriptor and the binary records that carry its region's payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binary {
    descriptor: Descriptor,
    records: Vec<Record>,
}

impl Binary {
    /// The descriptor for this region.
    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    /// The binary records, in file order.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The region payload: every binary record's payload, concatenated.
    pub fn payload(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for record in &self.records {
            out.extend_from_slice(record.payload());
        }
        out
    }
}

/// Pairs each type-6/type-7 descriptor with the binary records of its region.
///
/// Records of the descriptor's block type that follow its type-7 record are
/// attached to it, until the next field list. Other records are not part of
/// any descriptor and are skipped. Returns an error if a field list and values
/// records do not pair up, a required field (`0x100a`, `0x2015`) is missing, or
/// the binary records do not add up to the declared length.
pub fn binaries(gcd: &Gcd) -> Result<Vec<Binary>, Error> {
    let mut out = Vec::new();
    let mut field_list: Option<Vec<u16>> = None;
    let mut current: Option<Binary> = None;

    for record in gcd.records() {
        match record.kind() {
            TYPE_FIELD_LIST => {
                if field_list.is_some() {
                    return Err(Error::FieldListWithoutValues);
                }
                if let Some(done) = current.take() {
                    out.push(check_length(done)?);
                }
                field_list = Some(parse_field_list(record.payload())?);
            }
            TYPE_VALUES => {
                let fids = field_list.take().ok_or(Error::ValuesWithoutFieldList)?;
                let descriptor = Descriptor::from_values(&fids, record.payload())?;
                if descriptor.block_type().is_none() {
                    return Err(Error::MissingField { id: FID_BLOCK_TYPE });
                }
                if descriptor.binary_len().is_none() {
                    return Err(Error::MissingField { id: FID_BINARY_LEN });
                }
                current = Some(Binary {
                    descriptor,
                    records: Vec::new(),
                });
            }
            kind => {
                if let Some(binary) = current.as_mut() {
                    if Some(kind) == binary.descriptor.block_type() {
                        binary.records.push(record.clone());
                    }
                }
            }
        }
    }

    if field_list.is_some() {
        return Err(Error::FieldListWithoutValues);
    }
    if let Some(done) = current.take() {
        out.push(check_length(done)?);
    }
    Ok(out)
}

fn check_length(binary: Binary) -> Result<Binary, Error> {
    let declared = binary.descriptor.binary_len().unwrap_or(0);
    let actual: u64 = binary
        .records
        .iter()
        .map(|r| r.payload().len() as u64)
        .sum();
    if actual != u64::from(declared) {
        return Err(Error::BinaryLength {
            block_type: binary.descriptor.block_type().unwrap_or(0),
            declared,
            actual,
        });
    }
    Ok(binary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Field list of the FR245 1370 descriptors.
    fn fr245_field_list() -> Vec<u8> {
        vec![
            0x0b, 0x00, 0x0a, 0x00, 0x0a, 0x10, 0x15, 0x20, 0x09, 0x10, 0x14, 0x10, 0x15, 0x10,
            0x0d, 0x10, 0x03, 0x50,
        ]
    }

    /// Values for the main-firmware region: block type 0x0505, length 37120.
    fn fr245_values() -> Vec<u8> {
        vec![
            0x00, 0x00, // 0x000b, 0x000a
            0x05, 0x05, // 0x100a block type
            0x00, 0x91, 0x00, 0x00, // 0x2015 length 37120
            0x04, 0x0c, // 0x1009 hw_id 0x0c04
            0xd2, 0x00, // 0x1014
            0x20, 0x03, // 0x1015
            0x5a, 0x05, // 0x100d version 0x055a
        ]
    }

    fn file(records: Vec<Record>) -> Gcd {
        Gcd::from_records(records)
    }

    #[test]
    fn field_list_parses_ids_without_terminator() {
        let ids = parse_field_list(&fr245_field_list()).unwrap();
        assert_eq!(
            ids,
            vec![0x000b, 0x000a, 0x100a, 0x2015, 0x1009, 0x1014, 0x1015, 0x100d]
        );
    }

    #[test]
    fn field_list_rejects_missing_terminator() {
        assert_eq!(
            parse_field_list(&[0x0a, 0x10]),
            Err(Error::UnterminatedFieldList)
        );
        assert_eq!(parse_field_list(&[]), Err(Error::UnterminatedFieldList));
    }

    #[test]
    fn field_list_rejects_odd_length() {
        assert_eq!(
            parse_field_list(&[0x0a, 0x10, 0x03]),
            Err(Error::OddFieldList { len: 3 })
        );
    }

    #[test]
    fn field_list_rejects_unknown_id() {
        assert_eq!(
            parse_field_list(&[0x34, 0x12, 0x03, 0x50]),
            Err(Error::UnknownField { id: 0x1234 })
        );
    }

    #[test]
    fn field_list_rejects_early_terminator() {
        assert_eq!(
            parse_field_list(&[0x03, 0x50, 0x0a, 0x10, 0x03, 0x50]),
            Err(Error::EarlyFieldListEnd)
        );
    }

    #[test]
    fn widths_follow_the_reference_table() {
        assert_eq!(width(0x000a), Some(Width::U8));
        assert_eq!(width(0x0020), Some(Width::U8));
        assert_eq!(width(0x100a), Some(Width::U16));
        assert_eq!(width(0x1016), Some(Width::U16));
        assert_eq!(width(0x2015), Some(Width::U32));
        assert_eq!(width(0x201a), Some(Width::U32));
        assert_eq!(width(0x4007), Some(Width::Raw31));
        assert_eq!(width(0x5003), Some(Width::Zero));
        assert_eq!(width(0x100b), None);
        assert_eq!(width(0x1017), None);
    }

    #[test]
    fn values_decode_and_re_encode_byte_for_byte() {
        let fids = parse_field_list(&fr245_field_list()).unwrap();
        let d = Descriptor::from_values(&fids, &fr245_values()).unwrap();
        assert_eq!(d.block_type(), Some(0x0505));
        assert_eq!(d.binary_len(), Some(37120));
        assert_eq!(d.hw_id(), Some(0x0c04));
        assert_eq!(d.version(), Some(0x055a));
        assert_eq!(d.get(0x1014), Some(&Value::U16(0xd2)));
        assert_eq!(d.get(0x1015), Some(&Value::U16(0x320)));
        assert_eq!(d.field_list_payload(), fr245_field_list());
        assert_eq!(d.values_payload(), fr245_values());
    }

    #[test]
    fn raw31_field_round_trips() {
        let fids = [0x4007];
        let raw: Vec<u8> = (0u8..31).collect();
        let d = Descriptor::from_values(&fids, &raw).unwrap();
        assert_eq!(
            d.get(0x4007),
            Some(&Value::Raw31(raw.clone().try_into().unwrap()))
        );
        assert_eq!(d.values_payload(), raw);
        assert_eq!(d.field_list_payload(), vec![0x07, 0x40, 0x03, 0x50]);
    }

    #[test]
    fn values_of_wrong_length_are_rejected() {
        let fids = parse_field_list(&fr245_field_list()).unwrap();
        let mut short = fr245_values();
        short.pop();
        assert_eq!(
            Descriptor::from_values(&fids, &short),
            Err(Error::ValuesLength {
                expected: 16,
                actual: 15
            })
        );
    }

    #[test]
    fn binaries_attach_split_records_to_their_descriptor() {
        let gcd = file(vec![
            Record::new(TYPE_FIELD_LIST, fr245_field_list()).unwrap(),
            Record::new(TYPE_VALUES, fr245_values()).unwrap(),
            Record::new(0x0001, vec![0x00]).unwrap(),
            Record::new(0x0505, vec![0xaa; 30000]).unwrap(),
            Record::new(0x0505, vec![0xbb; 7120]).unwrap(),
        ]);
        let found = binaries(&gcd).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].descriptor().block_type(), Some(0x0505));
        assert_eq!(found[0].records().len(), 2);
        assert_eq!(found[0].payload().len(), 37120);
    }

    #[test]
    fn binaries_reject_length_mismatch() {
        let gcd = file(vec![
            Record::new(TYPE_FIELD_LIST, fr245_field_list()).unwrap(),
            Record::new(TYPE_VALUES, fr245_values()).unwrap(),
            Record::new(0x0505, vec![0xaa; 37119]).unwrap(),
        ]);
        assert_eq!(
            binaries(&gcd),
            Err(Error::BinaryLength {
                block_type: 0x0505,
                declared: 37120,
                actual: 37119
            })
        );
    }

    #[test]
    fn values_without_field_list_are_rejected() {
        let gcd = file(vec![Record::new(TYPE_VALUES, fr245_values()).unwrap()]);
        assert_eq!(binaries(&gcd), Err(Error::ValuesWithoutFieldList));
    }

    #[test]
    fn field_list_without_values_is_rejected() {
        let gcd = file(vec![
            Record::new(TYPE_FIELD_LIST, fr245_field_list()).unwrap()
        ]);
        assert_eq!(binaries(&gcd), Err(Error::FieldListWithoutValues));

        let gcd = file(vec![
            Record::new(TYPE_FIELD_LIST, fr245_field_list()).unwrap(),
            Record::new(TYPE_FIELD_LIST, fr245_field_list()).unwrap(),
        ]);
        assert_eq!(binaries(&gcd), Err(Error::FieldListWithoutValues));
    }

    #[test]
    fn descriptor_without_block_type_is_rejected() {
        // Field list [0x1009, 0x5003]: hw_id only.
        let fields = vec![0x09, 0x10, 0x03, 0x50];
        let gcd = file(vec![
            Record::new(TYPE_FIELD_LIST, fields).unwrap(),
            Record::new(TYPE_VALUES, vec![0x04, 0x0c]).unwrap(),
        ]);
        assert_eq!(
            binaries(&gcd),
            Err(Error::MissingField { id: FID_BLOCK_TYPE })
        );
    }
}
