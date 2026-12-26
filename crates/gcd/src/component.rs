//! Typed view of the `0x0401` binary component header.
//!
//! Ported from `TLVbinary0401` in `grmn/tlv.py`. The header lives at the
//! start of the payload:
//!
//! - bytes 4..6: version, `u16` little-endian
//! - bytes 10..20: ASCII SKU field. When bytes 10..14 are `006B`, the field is
//!   a firmware SKU such as `006B320400`, shown as `006-B3204-00`. When they
//!   are `SW_I`, it is a software inventory name.
//!
//! Parsing never panics. A payload that is too short or does not match either
//! form is [`ComponentHeader::Unknown`].

use alloc::string::String;

use crate::Record;

/// Record type of a binary component.
pub const COMPONENT_TYPE: u16 = 0x0401;

/// Byte range of the `u16` version.
const VERSION: core::ops::Range<usize> = 4..6;
/// Byte range of the ASCII SKU field.
const SKU_FIELD: core::ops::Range<usize> = 10..20;
/// Marker at the start of the SKU field for a firmware SKU.
const FIRMWARE_MARKER: &[u8] = b"006B";
/// Marker at the start of the SKU field for a software inventory header.
const INVENTORY_MARKER: &[u8] = b"SW_I";

/// The decoded `0x0401` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComponentHeader {
    /// A firmware component. `sku` is formatted as `006-B3204-00`. `hw_id` is
    /// the decimal value of SKU digits 4..8, as the Python reference computes it.
    Firmware {
        version: u16,
        sku: String,
        hw_id: u16,
    },
    /// A software inventory header. `name` is the raw 10-byte field.
    SoftwareInventory { name: String },
    /// Any other header, or a payload too short to hold one.
    Unknown,
}

impl ComponentHeader {
    /// Decodes the header at the start of a `0x0401` payload.
    pub fn parse(payload: &[u8]) -> Self {
        let Some(field) = payload.get(SKU_FIELD) else {
            return ComponentHeader::Unknown;
        };
        if field.starts_with(FIRMWARE_MARKER) {
            firmware(payload, field).unwrap_or(ComponentHeader::Unknown)
        } else if field.starts_with(INVENTORY_MARKER) {
            inventory(field).unwrap_or(ComponentHeader::Unknown)
        } else {
            ComponentHeader::Unknown
        }
    }

    /// Decodes `record` if it is a `0x0401` record. Returns `None` for any other type.
    pub fn of(record: &Record) -> Option<Self> {
        (record.kind() == COMPONENT_TYPE).then(|| Self::parse(record.payload()))
    }
}

fn firmware(payload: &[u8], field: &[u8]) -> Option<ComponentHeader> {
    let version = u16::from_le_bytes(payload.get(VERSION)?.try_into().ok()?);
    let sku = ascii(field)?;
    let digits = sku.get(4..8)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hw_id: u16 = digits.parse().ok()?;
    let formatted = alloc::format!("{}-{}-{}", &sku[0..3], &sku[3..8], &sku[8..10]);
    Some(ComponentHeader::Firmware {
        version,
        sku: formatted,
        hw_id,
    })
}

fn inventory(field: &[u8]) -> Option<ComponentHeader> {
    Some(ComponentHeader::SoftwareInventory {
        name: String::from(ascii(field)?),
    })
}

/// Returns `field` as `&str` if it is entirely ASCII and exactly the SKU
/// field length, so that the byte slices in the callers are on char boundaries.
fn ascii(field: &[u8]) -> Option<&str> {
    if field.len() != SKU_FIELD.len() || !field.is_ascii() {
        return None;
    }
    core::str::from_utf8(field).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    /// A 20-byte header with `version` at 4..6 and `field` at 10..20.
    fn header(version: u16, field: &[u8; 10]) -> Vec<u8> {
        let mut p = vec![0u8; 20];
        p[VERSION].copy_from_slice(&version.to_le_bytes());
        p[SKU_FIELD].copy_from_slice(field);
        p
    }

    fn firmware_of(version: u16, sku: &str, hw_id: u16) -> ComponentHeader {
        ComponentHeader::Firmware {
            version,
            sku: sku.into(),
            hw_id,
        }
    }

    #[test]
    fn firmware_sku_and_version() {
        let p = header(615, b"006B320400");
        assert_eq!(
            ComponentHeader::parse(&p),
            firmware_of(615, "006-B3204-00", 3204)
        );
    }

    #[test]
    fn firmware_sku_from_second_fixture() {
        let p = header(1804, b"006B307800");
        assert_eq!(
            ComponentHeader::parse(&p),
            firmware_of(1804, "006-B3078-00", 3078)
        );
    }

    #[test]
    fn bytes_past_the_header_are_ignored() {
        let mut p = header(615, b"006B320400");
        p.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(
            ComponentHeader::parse(&p),
            firmware_of(615, "006-B3204-00", 3204)
        );
    }

    #[test]
    fn software_inventory_name() {
        let mut p = vec![0u8; 0x42];
        p[SKU_FIELD].copy_from_slice(b"SW_I0001  ");
        assert_eq!(
            ComponentHeader::parse(&p),
            ComponentHeader::SoftwareInventory {
                name: "SW_I0001  ".into()
            }
        );
    }

    #[test]
    fn short_payloads_are_unknown() {
        assert_eq!(ComponentHeader::parse(&[]), ComponentHeader::Unknown);
        // Bytes 10..14 are present but the SKU field is not complete.
        let mut p = vec![0u8; 19];
        p[10..14].copy_from_slice(b"006B");
        assert_eq!(ComponentHeader::parse(&p), ComponentHeader::Unknown);
    }

    #[test]
    fn every_prefix_length_is_safe() {
        let full = header(615, b"006B320400");
        for cut in 0..=full.len() {
            let _ = ComponentHeader::parse(&full[..cut]);
        }
        let mut inv = [0u8; 40];
        inv[SKU_FIELD].copy_from_slice(b"SW_I0001  ");
        for cut in 0..=inv.len() {
            let _ = ComponentHeader::parse(&inv[..cut]);
        }
    }

    #[test]
    fn unknown_marker_is_unknown() {
        let p = header(615, b"XXXX320400");
        assert_eq!(ComponentHeader::parse(&p), ComponentHeader::Unknown);
    }

    #[test]
    fn non_digit_hw_id_is_unknown() {
        let p = header(615, b"006BABCD00");
        assert_eq!(ComponentHeader::parse(&p), ComponentHeader::Unknown);
    }

    #[test]
    fn non_ascii_field_is_unknown() {
        let p = header(615, b"006B3\xff0400");
        assert_eq!(ComponentHeader::parse(&p), ComponentHeader::Unknown);
    }

    #[test]
    fn of_only_decodes_component_records() {
        let rec = Record::new(COMPONENT_TYPE, header(615, b"006B320400")).unwrap();
        assert_eq!(
            ComponentHeader::of(&rec),
            Some(firmware_of(615, "006-B3204-00", 3204))
        );
        let other = Record::new(0x0505, header(615, b"006B320400")).unwrap();
        assert_eq!(ComponentHeader::of(&other), None);
    }
}
