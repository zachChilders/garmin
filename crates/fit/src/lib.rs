//! Encoder and decoder for Garmin FIT activity files. `no_std` with `alloc`.
//!
//! UNVERIFIED ON HARDWARE. This is host-only logic. Nothing here has been run
//! on a watch, and the files it writes have not been read by a FIT tool
//! outside this crate's tests.
//!
//! # Supported messages
//!
//! | Message | Global no. | Fields written |
//! |---|---|---|
//! | file_id | 0 | type, manufacturer, product, serial_number, time_created |
//! | record | 20 | timestamp, position_lat, position_long, distance, speed, heart_rate |
//! | lap | 19 | timestamp, start_time, total_elapsed_time, total_timer_time, total_distance |
//! | session | 18 | timestamp, start_time, sport, total_elapsed_time, total_timer_time, total_distance |
//! | activity | 34 | timestamp, total_timer_time, num_sessions, type, event, event_type, local_timestamp |
//!
//! Field numbers, base types and enum values follow the public FIT profile,
//! as written from memory for this crate. They have not been checked against
//! the official FIT SDK in this environment, so cross-check them before relying
//! on a file in a real tool.
//!
//! # Units
//!
//! Values are passed as the raw integers the file stores, already scaled. For
//! example `distance` is in centimetres (scale 100) and `speed` in millimetres
//! per second (scale 1000). Times are seconds since 1989-12-31 00:00 UTC, except
//! `total_*_ms` fields, which are milliseconds (scale 1000).
//!
//! # Invalid values
//!
//! An `Option` field that is `None` is written as the FIT "invalid" value for
//! its base type (for example `0x7fffffff` for `sint32`).

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

/// Length of the file header that carries a header CRC.
pub const HEADER_LEN: usize = 14;
/// Protocol version 2.0, the value the encoder writes.
const PROTOCOL_VERSION: u8 = 0x20;
/// Profile version the encoder writes (21.32, stored as 2132).
const PROFILE_VERSION: u16 = 2132;

// Global message numbers.
const MESG_FILE_ID: u16 = 0;
const MESG_LAP: u16 = 19;
const MESG_SESSION: u16 = 18;
const MESG_RECORD: u16 = 20;
const MESG_ACTIVITY: u16 = 34;

// Local message types the encoder uses, one per message kind.
const LOCAL_FILE_ID: u8 = 0;
const LOCAL_RECORD: u8 = 1;
const LOCAL_LAP: u8 = 2;
const LOCAL_SESSION: u8 = 3;
const LOCAL_ACTIVITY: u8 = 4;

// Base type codes (FIT profile).
const BT_ENUM: u8 = 0x00;
const BT_UINT8: u8 = 0x02;
const BT_SINT32: u8 = 0x85;
const BT_UINT16: u8 = 0x84;
const BT_UINT32: u8 = 0x86;
const BT_UINT32Z: u8 = 0x8C;

// Invalid values per base type.
const INVALID_UINT8: u8 = 0xFF;
const INVALID_UINT16: u16 = 0xFFFF;
const INVALID_UINT32: u32 = 0xFFFF_FFFF;
const INVALID_SINT32: i32 = 0x7FFF_FFFF;

// Field numbers.
const FID_TIMESTAMP: u8 = 253;

/// Sport value for running in the FIT profile.
pub const SPORT_RUNNING: u8 = 1;
/// Event value for "activity" in the FIT profile.
pub const EVENT_ACTIVITY: u8 = 26;
/// Event type value for "stop" in the FIT profile.
pub const EVENT_TYPE_STOP: u8 = 1;

/// CRC-16 nibble table from the FIT SDK.
const CRC_TABLE: [u16; 16] = [
    0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800, 0xB401,
    0x5000, 0x9C01, 0x8801, 0x4400,
];

/// Feeds one byte into a running FIT CRC-16 (the CRC-16/ARC algorithm).
pub fn crc16_update(crc: u16, byte: u8) -> u16 {
    let mut tmp = CRC_TABLE[usize::from(crc & 0xF)];
    let mut crc = (crc >> 4) & 0x0FFF;
    crc = crc ^ tmp ^ CRC_TABLE[usize::from(byte & 0xF)];
    tmp = CRC_TABLE[usize::from(crc & 0xF)];
    crc = (crc >> 4) & 0x0FFF;
    crc ^ tmp ^ CRC_TABLE[usize::from((byte >> 4) & 0xF)]
}

/// FIT CRC-16 of `bytes`.
pub fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, &b| crc16_update(crc, b))
}

/// Builds the 14-byte file header for a body of `data_size` bytes. The header
/// CRC covers its first 12 bytes.
pub fn header(data_size: u32) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[0] = HEADER_LEN as u8;
    h[1] = PROTOCOL_VERSION;
    h[2..4].copy_from_slice(&PROFILE_VERSION.to_le_bytes());
    h[4..8].copy_from_slice(&data_size.to_le_bytes());
    h[8..12].copy_from_slice(b".FIT");
    let crc = crc16(&h[..12]);
    h[12..14].copy_from_slice(&crc.to_le_bytes());
    h
}

/// One field in a definition message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldDef {
    number: u8,
    size: u8,
    base_type: u8,
}

const fn f(number: u8, size: u8, base_type: u8) -> FieldDef {
    FieldDef {
        number,
        size,
        base_type,
    }
}

/// A `file_id` message. Fields are the raw stored values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId {
    pub file_type: u8,
    pub manufacturer: u16,
    pub product: u16,
    pub serial_number: u32,
    pub time_created: u32,
}

/// A `record` message: one sample along the activity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub timestamp: u32,
    /// Latitude in semicircles.
    pub position_lat: Option<i32>,
    /// Longitude in semicircles.
    pub position_long: Option<i32>,
    /// Distance in centimetres.
    pub distance_cm: Option<u32>,
    /// Speed in millimetres per second.
    pub speed_mm_s: Option<u16>,
    /// Heart rate in beats per minute.
    pub heart_rate: Option<u8>,
}

/// A `lap` message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lap {
    pub timestamp: u32,
    pub start_time: u32,
    pub total_elapsed_ms: u32,
    pub total_timer_ms: u32,
    pub total_distance_cm: u32,
}

/// A `session` message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub timestamp: u32,
    pub start_time: u32,
    pub sport: u8,
    pub total_elapsed_ms: u32,
    pub total_timer_ms: u32,
    pub total_distance_cm: u32,
}

/// An `activity` message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    pub timestamp: u32,
    pub total_timer_ms: u32,
    pub num_sessions: u16,
    /// Activity type enum (0 is "generic").
    pub activity_type: u8,
    pub event: u8,
    pub event_type: u8,
    pub local_timestamp: u32,
}

/// Builds a FIT file in memory. Definition messages are written once per
/// local message type and reused while the layout stays the same.
#[derive(Debug, Default)]
pub struct Encoder {
    body: Vec<u8>,
    defined: [Option<(u16, Vec<FieldDef>)>; 16],
}

impl Encoder {
    /// An empty file.
    pub fn new() -> Self {
        Self::default()
    }

    fn message(&mut self, local: u8, global: u16, fields: &[FieldDef], values: &[u8]) {
        let same = matches!(
            &self.defined[usize::from(local)],
            Some((g, f)) if *g == global && f.as_slice() == fields
        );
        if !same {
            self.body.push(0x40 | local);
            self.body.push(0); // reserved
            self.body.push(0); // little-endian
            self.body.extend_from_slice(&global.to_le_bytes());
            self.body.push(fields.len() as u8);
            for field in fields {
                self.body
                    .extend_from_slice(&[field.number, field.size, field.base_type]);
            }
            self.defined[usize::from(local)] = Some((global, fields.to_vec()));
        }
        self.body.push(local);
        self.body.extend_from_slice(values);
    }

    /// Writes a `file_id` message.
    pub fn file_id(&mut self, id: FileId) {
        let fields = [
            f(0, 1, BT_ENUM),
            f(1, 2, BT_UINT16),
            f(2, 2, BT_UINT16),
            f(3, 4, BT_UINT32Z),
            f(4, 4, BT_UINT32),
        ];
        let mut v = Vec::new();
        v.push(id.file_type);
        v.extend_from_slice(&id.manufacturer.to_le_bytes());
        v.extend_from_slice(&id.product.to_le_bytes());
        v.extend_from_slice(&id.serial_number.to_le_bytes());
        v.extend_from_slice(&id.time_created.to_le_bytes());
        self.message(LOCAL_FILE_ID, MESG_FILE_ID, &fields, &v);
    }

    /// Writes a `record` message.
    pub fn record(&mut self, r: Record) {
        let fields = [
            f(FID_TIMESTAMP, 4, BT_UINT32),
            f(0, 4, BT_SINT32),
            f(1, 4, BT_SINT32),
            f(5, 4, BT_UINT32),
            f(6, 2, BT_UINT16),
            f(3, 1, BT_UINT8),
        ];
        let mut v = Vec::new();
        v.extend_from_slice(&r.timestamp.to_le_bytes());
        v.extend_from_slice(&r.position_lat.unwrap_or(INVALID_SINT32).to_le_bytes());
        v.extend_from_slice(&r.position_long.unwrap_or(INVALID_SINT32).to_le_bytes());
        v.extend_from_slice(&r.distance_cm.unwrap_or(INVALID_UINT32).to_le_bytes());
        v.extend_from_slice(&r.speed_mm_s.unwrap_or(INVALID_UINT16).to_le_bytes());
        v.push(r.heart_rate.unwrap_or(INVALID_UINT8));
        self.message(LOCAL_RECORD, MESG_RECORD, &fields, &v);
    }

    /// Writes a `lap` message.
    pub fn lap(&mut self, l: Lap) {
        let fields = [
            f(FID_TIMESTAMP, 4, BT_UINT32),
            f(2, 4, BT_UINT32),
            f(7, 4, BT_UINT32),
            f(8, 4, BT_UINT32),
            f(9, 4, BT_UINT32),
        ];
        let mut v = Vec::new();
        v.extend_from_slice(&l.timestamp.to_le_bytes());
        v.extend_from_slice(&l.start_time.to_le_bytes());
        v.extend_from_slice(&l.total_elapsed_ms.to_le_bytes());
        v.extend_from_slice(&l.total_timer_ms.to_le_bytes());
        v.extend_from_slice(&l.total_distance_cm.to_le_bytes());
        self.message(LOCAL_LAP, MESG_LAP, &fields, &v);
    }

    /// Writes a `session` message.
    pub fn session(&mut self, s: Session) {
        let fields = [
            f(FID_TIMESTAMP, 4, BT_UINT32),
            f(2, 4, BT_UINT32),
            f(5, 1, BT_ENUM),
            f(7, 4, BT_UINT32),
            f(8, 4, BT_UINT32),
            f(9, 4, BT_UINT32),
        ];
        let mut v = Vec::new();
        v.extend_from_slice(&s.timestamp.to_le_bytes());
        v.extend_from_slice(&s.start_time.to_le_bytes());
        v.push(s.sport);
        v.extend_from_slice(&s.total_elapsed_ms.to_le_bytes());
        v.extend_from_slice(&s.total_timer_ms.to_le_bytes());
        v.extend_from_slice(&s.total_distance_cm.to_le_bytes());
        self.message(LOCAL_SESSION, MESG_SESSION, &fields, &v);
    }

    /// Writes an `activity` message.
    pub fn activity(&mut self, a: Activity) {
        let fields = [
            f(FID_TIMESTAMP, 4, BT_UINT32),
            f(0, 4, BT_UINT32),
            f(1, 2, BT_UINT16),
            f(2, 1, BT_ENUM),
            f(3, 1, BT_ENUM),
            f(4, 1, BT_ENUM),
            f(5, 4, BT_UINT32),
        ];
        let mut v = Vec::new();
        v.extend_from_slice(&a.timestamp.to_le_bytes());
        v.extend_from_slice(&a.total_timer_ms.to_le_bytes());
        v.extend_from_slice(&a.num_sessions.to_le_bytes());
        v.push(a.activity_type);
        v.push(a.event);
        v.push(a.event_type);
        v.extend_from_slice(&a.local_timestamp.to_le_bytes());
        self.message(LOCAL_ACTIVITY, MESG_ACTIVITY, &fields, &v);
    }

    /// Returns the complete file: header, body, and the file CRC.
    pub fn finish(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.body.len() + 2);
        out.extend_from_slice(&header(self.body.len() as u32));
        out.extend_from_slice(&self.body);
        let crc = crc16(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }
}

/// Why a file could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Input ends before the header, body or file CRC.
    Truncated,
    /// Header size is not 12 or 14.
    BadHeaderSize(u8),
    /// Bytes 8..12 are not `.FIT`.
    BadSignature,
    /// The header CRC is nonzero and does not match.
    BadHeaderCrc,
    /// The file CRC does not match.
    BadFileCrc,
    /// A data message uses a local type with no definition before it.
    UndefinedLocal(u8),
    /// A feature this decoder does not read: compressed timestamps,
    /// developer fields, or big-endian definitions.
    Unsupported,
    /// A definition message is malformed.
    BadDefinition,
}

/// One field of a decoded data message: its number and raw little-endian bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub number: u8,
    pub data: Vec<u8>,
}

/// One decoded data message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub global: u16,
    pub fields: Vec<Field>,
}

impl Message {
    /// The raw bytes of field `number`, if present.
    pub fn field(&self, number: u8) -> Option<&[u8]> {
        self.fields
            .iter()
            .find(|f| f.number == number)
            .map(|f| f.data.as_slice())
    }
}

/// A decoded file: its data messages in order. Definitions are consumed.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct File {
    pub messages: Vec<Message>,
}

/// Decodes a FIT file, checking the header CRC (when nonzero) and the file CRC.
pub fn decode(bytes: &[u8]) -> Result<File, Error> {
    let first = bytes.first().ok_or(Error::Truncated)?;
    let header_len = match *first {
        12 | 14 => usize::from(*first),
        other => return Err(Error::BadHeaderSize(other)),
    };
    if bytes.len() < header_len {
        return Err(Error::Truncated);
    }
    if bytes.get(8..12) != Some(&b".FIT"[..]) {
        return Err(Error::BadSignature);
    }
    if header_len == HEADER_LEN {
        let stored = u16::from_le_bytes([bytes[12], bytes[13]]);
        if stored != 0 && stored != crc16(&bytes[..12]) {
            return Err(Error::BadHeaderCrc);
        }
    }
    let data_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let body_end = header_len.checked_add(data_size).ok_or(Error::Truncated)?;
    let file_end = body_end.checked_add(2).ok_or(Error::Truncated)?;
    let file_crc_bytes = bytes.get(body_end..file_end).ok_or(Error::Truncated)?;
    let stored = u16::from_le_bytes([file_crc_bytes[0], file_crc_bytes[1]]);
    if stored != crc16(&bytes[..body_end]) {
        return Err(Error::BadFileCrc);
    }

    let body = &bytes[header_len..body_end];
    let mut defs: [Option<(u16, Vec<FieldDef>)>; 16] = Default::default();
    let mut messages = Vec::new();
    let mut pos = 0usize;
    while pos < body.len() {
        let hdr = body[pos];
        if hdr & 0x80 != 0 || hdr & 0x20 != 0 {
            return Err(Error::Unsupported);
        }
        let local = usize::from(hdr & 0x0F);
        if hdr & 0x40 != 0 {
            let head = body.get(pos..pos + 6).ok_or(Error::BadDefinition)?;
            if head[2] != 0 {
                return Err(Error::Unsupported);
            }
            let global = u16::from_le_bytes([head[3], head[4]]);
            let count = usize::from(head[5]);
            let list = body
                .get(pos + 6..pos + 6 + 3 * count)
                .ok_or(Error::BadDefinition)?;
            let fields: Vec<FieldDef> = list
                .as_chunks::<3>()
                .0
                .iter()
                .map(|c| FieldDef {
                    number: c[0],
                    size: c[1],
                    base_type: c[2],
                })
                .collect();
            defs[local] = Some((global, fields));
            pos += 6 + 3 * count;
        } else {
            let (global, fields) = defs[local]
                .as_ref()
                .ok_or(Error::UndefinedLocal(local as u8))?;
            let total: usize = fields.iter().map(|f| usize::from(f.size)).sum();
            let data = body.get(pos + 1..pos + 1 + total).ok_or(Error::Truncated)?;
            let mut at = 0usize;
            let mut out = Vec::with_capacity(fields.len());
            for field in fields {
                let size = usize::from(field.size);
                out.push(Field {
                    number: field.number,
                    data: data[at..at + size].to_vec(),
                });
                at += size;
            }
            messages.push(Message {
                global: *global,
                fields: out,
            });
            pos += 1 + total;
        }
    }
    Ok(File { messages })
}

/// Reads an integer field as little-endian bytes.
pub fn read_u32(data: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(..4)?.try_into().ok()?))
}

/// Sample-file helper: an activity with one run, for tests and examples.
pub fn sample_run(records: &[Record]) -> Vec<u8> {
    let mut enc = Encoder::new();
    enc.file_id(FileId {
        file_type: 4,
        manufacturer: 1,
        product: 0,
        serial_number: 0,
        time_created: 0,
    });
    for r in records {
        enc.record(*r);
    }
    if let Some(last) = records.last() {
        enc.lap(Lap {
            timestamp: last.timestamp,
            start_time: records[0].timestamp,
            total_elapsed_ms: 0,
            total_timer_ms: 0,
            total_distance_cm: 0,
        });
        enc.session(Session {
            timestamp: last.timestamp,
            start_time: records[0].timestamp,
            sport: SPORT_RUNNING,
            total_elapsed_ms: 0,
            total_timer_ms: 0,
            total_distance_cm: 0,
        });
        enc.activity(Activity {
            timestamp: last.timestamp,
            total_timer_ms: 0,
            num_sessions: 1,
            activity_type: 0,
            event: EVENT_ACTIVITY,
            event_type: EVENT_TYPE_STOP,
            local_timestamp: last.timestamp,
        });
    }
    enc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bit-by-bit CRC-16/ARC, as an independent reference for the table code.
    fn crc16_bitwise(bytes: &[u8]) -> u16 {
        let mut crc: u16 = 0;
        for &b in bytes {
            crc ^= u16::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xA001
                } else {
                    crc >> 1
                };
            }
        }
        crc
    }

    #[test]
    fn crc_matches_the_standard_check_value() {
        // CRC-16/ARC of "123456789" is 0xBB3D.
        assert_eq!(crc16(b"123456789"), 0xBB3D);
    }

    #[test]
    fn table_crc_matches_the_bitwise_reference() {
        for b in 0..=255u8 {
            assert_eq!(crc16(&[b]), crc16_bitwise(&[b]), "byte {b:#x}");
        }
        let long: Vec<u8> = (0..500u32).map(|i| (i * 31 + 7) as u8).collect();
        assert_eq!(crc16(&long), crc16_bitwise(&long));
    }

    #[test]
    fn header_layout_and_crc() {
        let h = header(0x0102_0304);
        assert_eq!(h[0], 14);
        assert_eq!(h[1], 0x20);
        assert_eq!(u16::from_le_bytes([h[2], h[3]]), 2132);
        assert_eq!(u32::from_le_bytes([h[4], h[5], h[6], h[7]]), 0x0102_0304);
        assert_eq!(&h[8..12], b".FIT");
        let stored = u16::from_le_bytes([h[12], h[13]]);
        assert_eq!(stored, crc16_bitwise(&h[..12]));
    }

    #[test]
    fn empty_file_is_header_plus_crc() {
        let bytes = Encoder::new().finish();
        assert_eq!(bytes.len(), HEADER_LEN + 2);
        let decoded = decode(&bytes).unwrap();
        assert!(decoded.messages.is_empty());
    }

    #[test]
    fn file_id_round_trip() {
        let mut enc = Encoder::new();
        enc.file_id(FileId {
            file_type: 4,
            manufacturer: 0x0099,
            product: 0x0102,
            serial_number: 0xDEAD_BEEF,
            time_created: 123_456,
        });
        let bytes = enc.finish();
        let file = decode(&bytes).unwrap();
        assert_eq!(file.messages.len(), 1);
        let m = &file.messages[0];
        assert_eq!(m.global, MESG_FILE_ID);
        assert_eq!(m.field(0), Some(&[4][..]));
        assert_eq!(m.field(1), Some(&0x0099u16.to_le_bytes()[..]));
        assert_eq!(m.field(3), Some(&0xDEAD_BEEFu32.to_le_bytes()[..]));
        assert_eq!(read_u32(m.field(4).unwrap()), Some(123_456));
    }

    #[test]
    fn records_round_trip_with_invalid_values() {
        let records = [
            Record {
                timestamp: 1000,
                position_lat: Some(-12345),
                position_long: Some(67890),
                distance_cm: Some(500),
                speed_mm_s: Some(3000),
                heart_rate: Some(150),
            },
            Record {
                timestamp: 1001,
                ..Record::default()
            },
        ];
        let bytes = sample_run(&records);
        let file = decode(&bytes).unwrap();
        let recs: Vec<&Message> = file
            .messages
            .iter()
            .filter(|m| m.global == MESG_RECORD)
            .collect();
        assert_eq!(recs.len(), 2);
        assert_eq!(read_u32(recs[0].field(FID_TIMESTAMP).unwrap()), Some(1000));
        assert_eq!(recs[0].field(0).unwrap(), &(-12345i32).to_le_bytes()[..]);
        assert_eq!(recs[0].field(3), Some(&[150][..]));
        // The second record has no position, so its lat is the invalid value.
        assert_eq!(recs[1].field(0).unwrap(), &INVALID_SINT32.to_le_bytes()[..]);
        assert_eq!(recs[1].field(3), Some(&[INVALID_UINT8][..]));
    }

    #[test]
    fn definitions_are_written_once_per_layout() {
        let records: Vec<Record> = (0..10)
            .map(|i| Record {
                timestamp: i,
                ..Record::default()
            })
            .collect();
        let with_ten = sample_run(&records);
        let with_one = sample_run(&records[..1]);
        // Nine extra records add only data messages, 1 + 19 bytes each (header + body).
        assert_eq!(with_ten.len() - with_one.len(), 9 * (1 + 19));
    }

    #[test]
    fn lap_session_activity_round_trip() {
        let mut enc = Encoder::new();
        enc.lap(Lap {
            timestamp: 10,
            start_time: 5,
            total_elapsed_ms: 5000,
            total_timer_ms: 4800,
            total_distance_cm: 1200,
        });
        enc.session(Session {
            timestamp: 11,
            start_time: 5,
            sport: SPORT_RUNNING,
            total_elapsed_ms: 6000,
            total_timer_ms: 5800,
            total_distance_cm: 1500,
        });
        enc.activity(Activity {
            timestamp: 12,
            total_timer_ms: 5800,
            num_sessions: 1,
            activity_type: 0,
            event: EVENT_ACTIVITY,
            event_type: EVENT_TYPE_STOP,
            local_timestamp: 12,
        });
        let file = decode(&enc.finish()).unwrap();
        let globals: Vec<u16> = file.messages.iter().map(|m| m.global).collect();
        assert_eq!(globals, [MESG_LAP, MESG_SESSION, MESG_ACTIVITY]);
        assert_eq!(file.messages[1].field(5), Some(&[SPORT_RUNNING][..]));
        assert_eq!(read_u32(file.messages[0].field(9).unwrap()), Some(1200));
        assert_eq!(file.messages[2].field(3), Some(&[EVENT_ACTIVITY][..]));
    }

    #[test]
    fn corrupting_any_byte_is_caught() {
        let bytes = sample_run(&[Record {
            timestamp: 7,
            ..Record::default()
        }]);
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 0x01;
            assert!(decode(&bad).is_err(), "flip at {i} was not caught");
        }
    }

    #[test]
    fn every_prefix_fails_cleanly() {
        let bytes = sample_run(&[Record {
            timestamp: 7,
            ..Record::default()
        }]);
        for cut in 0..bytes.len() {
            assert!(decode(&bytes[..cut]).is_err(), "prefix {cut} decoded");
        }
        assert!(decode(&bytes).is_ok());
    }

    #[test]
    fn bad_signature_and_header_size_are_rejected() {
        let mut bytes = sample_run(&[]);
        bytes[8] = b'X';
        assert_eq!(decode(&bytes), Err(Error::BadSignature));
        let mut bytes = sample_run(&[]);
        bytes[0] = 9;
        assert_eq!(decode(&bytes), Err(Error::BadHeaderSize(9)));
    }

    #[test]
    fn undefined_local_type_is_rejected() {
        // Header (data size 1), then a data message for local type 5 with no definition.
        let mut out = header(1).to_vec();
        out.push(0x05);
        let crc = crc16(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&out), Err(Error::UndefinedLocal(5)));
    }

    #[test]
    fn developer_data_is_unsupported_not_a_panic() {
        let mut out = header(1).to_vec();
        out.push(0x20);
        let crc = crc16(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&out), Err(Error::Unsupported));
    }

    #[test]
    fn golden_file_id_vector() {
        // A file_id with type 4, manufacturer 1, product 2, serial 3, time 4.
        // Regression vector for this crate's layout; not from a Garmin device.
        let mut enc = Encoder::new();
        enc.file_id(FileId {
            file_type: 4,
            manufacturer: 1,
            product: 2,
            serial_number: 3,
            time_created: 4,
        });
        let bytes = enc.finish();
        let body = [
            0x40, 0x00, 0x00, 0x00, 0x00, 0x05, // definition, local 0, global 0, 5 fields
            0x00, 0x01, 0x00, // type: enum, 1 byte
            0x01, 0x02, 0x84, // manufacturer: uint16
            0x02, 0x02, 0x84, // product: uint16
            0x03, 0x04, 0x8C, // serial_number: uint32z
            0x04, 0x04, 0x86, // time_created: uint32
            0x00, 0x04, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
        ];
        assert_eq!(&bytes[HEADER_LEN..bytes.len() - 2], &body[..]);
        assert_eq!(decode(&bytes).unwrap().messages.len(), 1);
    }
}
