//! Parser for GPS receiver output: NMEA 0183 `RMC` and `GGA` sentences.
//! `no_std`, no allocation. Parsing never panics.
//!
//! UNVERIFIED ON HARDWARE. This is host-only logic, tested with synthetic
//! sentences. Nothing here has been run against the watch's GPS receiver.
//!
//! # Protocol choice
//!
//! The GPS receiver's output format is not confirmed. The RE notes (R3,
//! `docs/re/subsystems.md`) show a GPS log header with time to fix, latitude,
//! longitude, altitude and satellite count, which matches NMEA `GGA` fields.
//! No binary-protocol strings were found, and no NMEA strings were found
//! either. So NMEA 0183 is an assumption. Confirm it on the owner-run checkpoint
//! before relying on this parser.
//!
//! # Units
//!
//! - Position: micro-degrees (1e-6 degree). South and west are negative.
//! - Altitude: millimetres.
//! - Speed: milli-knots. Course: centi-degrees.
//! - HDOP: milli.
//! - Time: hour, minute, second, and milliseconds (fraction truncated to 3 digits).
//! - Date: two-digit years 80 to 99 are 1980 to 1999; 00 to 79 are 2000 to 2079.
//!
//! # Sentences
//!
//! | Type | Fields used |
//! |---|---|
//! | `RMC` | time, status (valid when `A`), position, speed, course, date |
//! | `GGA` | time, position, fix quality, satellites in use, HDOP, altitude |
//!
//! Other sentence types return [`Error::Unsupported`]. Checksums are checked on
//! every sentence.

#![no_std]

#[cfg(test)]
extern crate std;

/// A UTC time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millis: u16,
}

/// A UTC date. `year` is the full year (see the date rule above).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub day: u8,
    pub month: u8,
    pub year: u16,
}

/// A position in micro-degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub lat_udeg: i32,
    pub lon_udeg: i32,
}

/// An `RMC` sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rmc {
    pub time: Option<Time>,
    /// True when the receiver reports a valid fix (status `A`).
    pub valid: bool,
    pub position: Option<Position>,
    /// Speed over ground, in milli-knots.
    pub speed_mknots: Option<u32>,
    /// Course over ground, in centi-degrees.
    pub course_cdeg: Option<u32>,
    pub date: Option<Date>,
}

/// A `GGA` sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gga {
    pub time: Option<Time>,
    pub position: Option<Position>,
    /// Fix quality: 0 = no fix, 1 = GPS fix, 2 = DGPS fix, and so on.
    pub quality: u8,
    pub satellites: Option<u8>,
    /// Horizontal dilution of precision, in milli.
    pub hdop_milli: Option<u32>,
    /// Altitude above mean sea level, in millimetres.
    pub altitude_mm: Option<i32>,
}

/// A parsed sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sentence {
    Rmc(Rmc),
    Gga(Gga),
}

/// Why a sentence was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The line does not start with `$`.
    NoStart,
    /// The `*hh` checksum is missing or not two hex digits.
    NoChecksum,
    /// The checksum does not match the sentence body.
    BadChecksum,
    /// A sentence type this parser does not read.
    Unsupported,
    /// A field is malformed. The index counts fields after the sentence type, from 0.
    BadField(usize),
    /// More fields than the parser can hold.
    TooManyFields,
}

const MAX_FIELDS: usize = 20;

/// Parses one NMEA sentence. A trailing `\r\n` is ignored.
pub fn parse(input: &[u8]) -> Result<Sentence, Error> {
    let line = trim_eol(input);
    if line.first() != Some(&b'$') {
        return Err(Error::NoStart);
    }
    let star = line
        .iter()
        .rposition(|&b| b == b'*')
        .ok_or(Error::NoChecksum)?;
    let want = match line.get(star + 1..) {
        Some(&[hi, lo]) => hex_pair(hi, lo).ok_or(Error::NoChecksum)?,
        _ => return Err(Error::NoChecksum),
    };
    let body = &line[1..star];
    let got = body.iter().fold(0u8, |acc, &b| acc ^ b);
    if got != want {
        return Err(Error::BadChecksum);
    }
    let text = core::str::from_utf8(body).map_err(|_| Error::BadField(0))?;
    if !text.is_ascii() {
        return Err(Error::BadField(0));
    }

    let mut parts = text.split(',');
    let head = parts.next().ok_or(Error::Unsupported)?;
    let mut fields: [&str; MAX_FIELDS] = [""; MAX_FIELDS];
    let mut count = 0usize;
    for part in parts {
        if count == MAX_FIELDS {
            return Err(Error::TooManyFields);
        }
        fields[count] = part;
        count += 1;
    }
    let fields = &fields[..count];

    if head.len() != 5 {
        return Err(Error::Unsupported);
    }
    match &head[2..] {
        "RMC" => parse_rmc(fields).map(Sentence::Rmc),
        "GGA" => parse_gga(fields).map(Sentence::Gga),
        _ => Err(Error::Unsupported),
    }
}

fn parse_rmc(f: &[&str]) -> Result<Rmc, Error> {
    let valid = match get(f, 1) {
        "A" => true,
        "V" | "" => false,
        _ => return Err(Error::BadField(1)),
    };
    Ok(Rmc {
        time: time_field(get(f, 0), 0)?,
        valid,
        position: position_fields(f, 2, 3, 4, 5)?,
        speed_mknots: decimal_field(get(f, 6), 3, 6)?.map(to_u32).transpose()?,
        course_cdeg: decimal_field(get(f, 7), 2, 7)?.map(to_u32).transpose()?,
        date: date_field(get(f, 8), 8)?,
    })
}

fn parse_gga(f: &[&str]) -> Result<Gga, Error> {
    let quality = match get(f, 5) {
        "" => 0,
        q => q
            .parse::<u8>()
            .ok()
            .filter(|&v| v <= 8)
            .ok_or(Error::BadField(5))?,
    };
    let satellites = match get(f, 6) {
        "" => None,
        s => Some(s.parse::<u8>().map_err(|_| Error::BadField(6))?),
    };
    Ok(Gga {
        time: time_field(get(f, 0), 0)?,
        position: position_fields(f, 1, 2, 3, 4)?,
        quality,
        satellites,
        hdop_milli: decimal_field(get(f, 7), 3, 7)?.map(to_u32).transpose()?,
        altitude_mm: signed_decimal_field(get(f, 8), 3, 8)?
            .map(|v| i32::try_from(v).map_err(|_| Error::BadField(8)))
            .transpose()?,
    })
}

/// The field at `i`, or `""` when the sentence is short.
fn get<'a>(f: &[&'a str], i: usize) -> &'a str {
    f.get(i).copied().unwrap_or("")
}

fn to_u32(v: i64) -> Result<u32, Error> {
    u32::try_from(v).map_err(|_| Error::BadField(0))
}

/// Parses `hhmmss[.fff]`. An empty field gives `None`.
fn time_field(s: &str, index: usize) -> Result<Option<Time>, Error> {
    if s.is_empty() {
        return Ok(None);
    }
    let (hms, frac) = s.split_once('.').unwrap_or((s, ""));
    let b = hms.as_bytes();
    if b.len() != 6 || !b.iter().all(u8::is_ascii_digit) {
        return Err(Error::BadField(index));
    }
    let two = |i: usize| (b[i] - b'0') * 10 + (b[i + 1] - b'0');
    let (hour, minute, second) = (two(0), two(2), two(4));
    if hour > 23 || minute > 59 || second > 60 {
        return Err(Error::BadField(index));
    }
    let millis = fraction_millis(frac).ok_or(Error::BadField(index))?;
    Ok(Some(Time {
        hour,
        minute,
        second,
        millis,
    }))
}

/// The first three digits of a fraction, as milliseconds. Empty means zero.
fn fraction_millis(frac: &str) -> Option<u16> {
    let mut value: u16 = 0;
    let mut scale: u16 = 100;
    for b in frac.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        if scale > 0 {
            value += u16::from(b - b'0') * scale;
            scale /= 10;
        }
    }
    Some(value)
}

/// Parses `ddmmyy`. An empty field gives `None`.
fn date_field(s: &str, index: usize) -> Result<Option<Date>, Error> {
    if s.is_empty() {
        return Ok(None);
    }
    let b = s.as_bytes();
    if b.len() != 6 || !b.iter().all(u8::is_ascii_digit) {
        return Err(Error::BadField(index));
    }
    let two = |i: usize| (b[i] - b'0') * 10 + (b[i + 1] - b'0');
    let (day, month, yy) = (two(0), two(2), two(4));
    if !(1..=31).contains(&day) || !(1..=12).contains(&month) {
        return Err(Error::BadField(index));
    }
    let year = if yy >= 80 {
        1900 + u16::from(yy)
    } else {
        2000 + u16::from(yy)
    };
    Ok(Some(Date { day, month, year }))
}

/// Latitude and longitude from four fields: value, hemisphere, value, hemisphere.
/// All four empty gives `None`. Any other partial combination is an error.
fn position_fields(
    f: &[&str],
    lat_index: usize,
    ns_index: usize,
    lon_index: usize,
    ew_index: usize,
) -> Result<Option<Position>, Error> {
    let (lat, ns, lon, ew) = (
        get(f, lat_index),
        get(f, ns_index),
        get(f, lon_index),
        get(f, ew_index),
    );
    if lat.is_empty() && lon.is_empty() && ns.is_empty() && ew.is_empty() {
        return Ok(None);
    }
    let lat_udeg = angle(lat, lat_index, ns, ns_index, b"NS", 90)?;
    let lon_udeg = angle(lon, lon_index, ew, ew_index, b"EW", 180)?;
    Ok(Some(Position { lat_udeg, lon_udeg }))
}

/// Converts `ddmm.mmmm` or `dddmm.mmmm` and a hemisphere to micro-degrees.
/// The split is by minutes: the last two digits before the dot are minutes.
/// Errors name the field that is wrong: the value's index or the hemisphere's.
fn angle(
    value: &str,
    value_index: usize,
    hemi: &str,
    hemi_index: usize,
    letters: &[u8; 2],
    max_deg: i64,
) -> Result<i32, Error> {
    let total = decimal(value, 4).ok_or(Error::BadField(value_index))?;
    let degrees = total / 1_000_000;
    let minutes_e4 = total % 1_000_000;
    // Minutes must be below 60 (600000 in 1e-4 units). Past the maximum
    // degree, only exactly the maximum with zero minutes is allowed.
    if minutes_e4 >= 600_000 || degrees > max_deg || (degrees == max_deg && minutes_e4 != 0) {
        return Err(Error::BadField(value_index));
    }
    let micro = degrees * 1_000_000 + minutes_e4 * 100 / 60;
    let sign = match hemi.as_bytes() {
        [h] if *h == letters[0] => 1,
        [h] if *h == letters[1] => -1,
        _ => return Err(Error::BadField(hemi_index)),
    };
    i32::try_from(micro * sign).map_err(|_| Error::BadField(value_index))
}

/// An optional decimal field that may start with `-` (for example altitude
/// below sea level). A lone `-` is an error.
fn signed_decimal_field(s: &str, places: u32, index: usize) -> Result<Option<i64>, Error> {
    match s.strip_prefix('-') {
        Some("") => Err(Error::BadField(index)),
        Some(rest) => Ok(decimal_field(rest, places, index)?.map(|v| -v)),
        None => decimal_field(s, places, index),
    }
}

/// An optional decimal field, scaled by `10^places`.
fn decimal_field(s: &str, places: u32, index: usize) -> Result<Option<i64>, Error> {
    if s.is_empty() {
        return Ok(None);
    }
    decimal(s, places).map(Some).ok_or(Error::BadField(index))
}

/// Parses an unsigned decimal, scaled by `10^places`. Digits past `places`
/// are checked but dropped. `None` for anything that is not digits and at
/// most one dot.
fn decimal(s: &str, places: u32) -> Option<i64> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for b in int.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(i64::from(b - b'0'))?;
    }
    let scale = 10i64.checked_pow(places)?;
    value = value.checked_mul(scale)?;
    let mut unit = scale / 10;
    for b in frac.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        if unit > 0 {
            value = value.checked_add(i64::from(b - b'0') * unit)?;
            unit /= 10;
        }
    }
    Some(value)
}

fn trim_eol(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && matches!(line[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    &line[..end]
}

fn hex_pair(hi: u8, lo: u8) -> Option<u8> {
    Some((hex_digit(hi)? << 4) | hex_digit(lo)?)
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// `$body*hh\r\n` with the checksum computed.
    fn sentence(body: &str) -> Vec<u8> {
        let sum = body.bytes().fold(0u8, |a, b| a ^ b);
        let mut out = Vec::new();
        out.push(b'$');
        out.extend_from_slice(body.as_bytes());
        out.push(b'*');
        let hex = b"0123456789ABCDEF";
        out.push(hex[usize::from(sum >> 4)]);
        out.push(hex[usize::from(sum & 0xF)]);
        out.extend_from_slice(b"\r\n");
        out
    }

    /// Public example sentences (NMEA 0183 documentation), not receiver output.
    const GGA: &str = "GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,";
    const RMC: &str = "GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W";

    fn gga(line: &[u8]) -> Gga {
        match parse(line) {
            Ok(Sentence::Gga(g)) => g,
            other => panic!("expected GGA, got {other:?}"),
        }
    }

    fn rmc(line: &[u8]) -> Rmc {
        match parse(line) {
            Ok(Sentence::Rmc(r)) => r,
            other => panic!("expected RMC, got {other:?}"),
        }
    }

    #[test]
    fn checksum_of_the_public_gga_example_is_47() {
        let sum = GGA.bytes().fold(0u8, |a, b| a ^ b);
        assert_eq!(sum, 0x47);
    }

    #[test]
    fn parses_gga() {
        let g = gga(&sentence(GGA));
        assert_eq!(
            g.time,
            Some(Time {
                hour: 12,
                minute: 35,
                second: 19,
                millis: 0
            })
        );
        assert_eq!(
            g.position,
            Some(Position {
                lat_udeg: 48_117_300,
                lon_udeg: 11_516_666
            })
        );
        assert_eq!(g.quality, 1);
        assert_eq!(g.satellites, Some(8));
        assert_eq!(g.hdop_milli, Some(900));
        assert_eq!(g.altitude_mm, Some(545_400));
    }

    #[test]
    fn parses_rmc() {
        let r = rmc(&sentence(RMC));
        assert!(r.valid);
        assert_eq!(
            r.position,
            Some(Position {
                lat_udeg: 48_117_300,
                lon_udeg: 11_516_666
            })
        );
        assert_eq!(r.speed_mknots, Some(22_400));
        assert_eq!(r.course_cdeg, Some(8_440));
        assert_eq!(
            r.date,
            Some(Date {
                day: 23,
                month: 3,
                year: 1994
            })
        );
    }

    #[test]
    fn void_status_is_not_valid() {
        let r = rmc(&sentence("GPRMC,123519,V,,,,,,,,,"));
        assert!(!r.valid);
        assert_eq!(r.position, None);
        assert_eq!(r.speed_mknots, None);
    }

    #[test]
    fn south_and_west_are_negative() {
        let g = gga(&sentence(
            "GPGGA,000000,3345.500,S,15112.250,W,2,05,1.2,10.0,M,0.0,M,,",
        ));
        let p = g.position.unwrap();
        assert!(p.lat_udeg < 0 && p.lon_udeg < 0);
        // 33 degrees 45.500 minutes: 45.5 / 60 of a degree, in micro-degrees.
        assert_eq!(p.lat_udeg, -(33 * 1_000_000 + 455_000 * 100 / 60));
    }

    #[test]
    fn bad_checksum_is_rejected() {
        let mut bytes = sentence(GGA);
        let star = bytes.iter().rposition(|&b| b == b'*').unwrap();
        bytes[star + 1] = b'0';
        bytes[star + 2] = b'0';
        assert_eq!(parse(&bytes), Err(Error::BadChecksum));
    }

    #[test]
    fn missing_or_bad_checksum_and_start() {
        assert_eq!(parse(b"$GPGGA,1,2"), Err(Error::NoChecksum));
        assert_eq!(parse(b"$GPGGA,1*ZZ"), Err(Error::NoChecksum));
        assert_eq!(parse(b"GPGGA,1*00"), Err(Error::NoStart));
    }

    #[test]
    fn unknown_sentence_type_is_unsupported() {
        assert_eq!(parse(&sentence("GPGSV,1,1,00")), Err(Error::Unsupported));
    }

    #[test]
    fn malformed_fields_are_named_by_index() {
        let bad_lat = sentence("GPGGA,123519,48x7.038,N,01131.000,E,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&bad_lat), Err(Error::BadField(1)));
        let bad_ns = sentence("GPGGA,123519,4807.038,Q,01131.000,E,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&bad_ns), Err(Error::BadField(2)));
        let bad_quality = sentence("GPGGA,123519,4807.038,N,01131.000,E,9,08,0.9,545.4,M,,,");
        assert_eq!(parse(&bad_quality), Err(Error::BadField(5)));
    }

    #[test]
    fn latitude_out_of_range_is_rejected() {
        let s = sentence("GPGGA,123519,9100.000,N,01131.000,E,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&s), Err(Error::BadField(1)));
    }

    #[test]
    fn past_the_maximum_degree_is_rejected_but_the_maximum_is_not() {
        // 90 degrees 30 minutes is past the pole; exactly 90 degrees is allowed.
        let past = sentence("GPGGA,123519,9030.000,N,01131.000,E,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&past), Err(Error::BadField(1)));
        let at = sentence("GPGGA,123519,9000.000,N,01131.000,E,1,08,0.9,545.4,M,,,");
        assert!(parse(&at).is_ok());
        let lon_past = sentence("GPGGA,123519,4807.038,N,18030.000,E,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&lon_past), Err(Error::BadField(3)));
    }

    #[test]
    fn negative_altitude_is_parsed() {
        // Altitude below sea level, for example -12.3 m.
        let g = gga(&sentence(
            "GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,-12.3,M,46.9,M,,",
        ));
        assert_eq!(g.altitude_mm, Some(-12_300));
        let bare = sentence("GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,-,M,46.9,M,,");
        assert_eq!(parse(&bare), Err(Error::BadField(8)));
    }

    #[test]
    fn minutes_of_sixty_or_more_are_rejected() {
        let s = sentence("GPGGA,123519,4870.000,N,01131.000,E,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&s), Err(Error::BadField(1)));
        let s = sentence("GPGGA,123519,4807.038,N,01160.000,E,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&s), Err(Error::BadField(3)));
    }

    #[test]
    fn partial_position_is_rejected() {
        let s = sentence("GPGGA,123519,4807.038,,,,1,08,0.9,545.4,M,,,");
        assert_eq!(parse(&s), Err(Error::BadField(2)));
    }

    #[test]
    fn date_pivot_is_1980_to_2079() {
        assert_eq!(
            rmc(&sentence("GPRMC,,A,,,,,,,010100,,")).date,
            Some(Date {
                day: 1,
                month: 1,
                year: 2000
            })
        );
        assert_eq!(
            rmc(&sentence("GPRMC,,A,,,,,,,010182,,")).date,
            Some(Date {
                day: 1,
                month: 1,
                year: 1982
            })
        );
    }

    #[test]
    fn crlf_is_optional() {
        let with = sentence(GGA);
        assert!(parse(&with).is_ok());
        let without = &with[..with.len() - 2];
        assert!(parse(without).is_ok());
    }

    #[test]
    fn every_prefix_and_every_substituted_byte_parses_or_errors() {
        let full = sentence(RMC);
        for cut in 0..=full.len() {
            let _ = parse(&full[..cut]);
        }
        for i in 0..full.len() {
            for b in [0u8, b'$', b'*', b',', 0x80, 0xFF, b'9', b'A'] {
                let mut bad = full.clone();
                bad[i] = b;
                let _ = parse(&bad);
            }
        }
    }

    /// Substitutions with a recomputed checksum, so they reach the field
    /// parsers instead of failing at the checksum.
    #[test]
    fn substituted_fields_with_valid_checksums_never_panic() {
        for line in [RMC, GGA] {
            let body = line.as_bytes();
            for cut in 0..=body.len() {
                let text = core::str::from_utf8(&body[..cut]).unwrap();
                let _ = parse(&sentence(text));
            }
            for i in 0..body.len() {
                for &b in b"$*,.-9A x0" {
                    let mut v = body.to_vec();
                    v[i] = b;
                    let text = std::string::String::from_utf8(v).unwrap();
                    let _ = parse(&sentence(&text));
                }
            }
        }
    }

    #[test]
    fn long_field_list_is_rejected_not_panicked() {
        let body = std::format!("X{}", ",".repeat(60));
        let s = sentence(&body);
        assert_eq!(parse(&s), Err(Error::TooManyFields));
    }
}
