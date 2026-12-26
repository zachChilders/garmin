//! Recipe files: the `.rcp` INI format of the Python reference
//! (`grmn/gcd.py`, `dump_to_files` and `from_recipe`).
//!
//! [`dump`] turns a parsed GCD into recipe text plus the binary payloads it
//! names. [`compile`] turns recipe text back into a GCD, reading each
//! `from_file` path through a caller-supplied reader. [`compile_file`] reads
//! the recipe and its binaries from disk, relative to the working directory,
//! as the Python reference does.
//!
//! This module needs the `std` feature, because compiling reads files.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use std::fs;
use std::io;
use std::path::Path;

use crate::checksum::Checksum;
use crate::descriptor::{
    self, Descriptor, Value, Width, FID_BINARY_LEN, FID_BLOCK_TYPE, TYPE_FIELD_LIST, TYPE_VALUES,
};
use crate::record::{Error as RecordError, Gcd, Record, MAX_PAYLOAD_LEN, SIGNATURE};

const GCD_DUMP: &str = "GCD_DUMP";
const DUMP_BY: &str = "grmn-gcd";
const DUMP_VER: &str = "1";

/// Largest binary payload per record, as in the Python reference.
pub const MAX_BLOCK_LEN: usize = 0xff00;

const TYPE_RECTIFIER: u16 = 0x0001;
const TYPE_PADDING: u16 = 0x0002;
const TYPE_COPYRIGHT: u16 = 0x0005;

/// Errors from reading or writing recipes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A line is not a comment, section header, key, or continuation.
    Syntax { line: usize },
    /// A key appears before any section header.
    OutsideSection { line: usize },
    /// A section name appears twice.
    DuplicateSection { name: String },
    /// A key appears twice in one section.
    DuplicateKey { section: String, key: String },
    /// The recipe has no `[GCD_DUMP]` section.
    MissingSection { name: String },
    /// A required key is absent.
    MissingKey { section: String, key: String },
    /// `dump_by` or `dump_ver` in `[GCD_DUMP]` has an unexpected value.
    NotARecipe { key: String, found: String },
    /// A value is not a valid number, hex string, or fits its field.
    BadValue { section: String, key: String },
    /// A record could not be built.
    Record(RecordError),
    /// A descriptor could not be built or decoded.
    Descriptor(descriptor::Error),
    /// A file could not be read.
    Io { path: String, message: String },
}

impl From<RecordError> for Error {
    fn from(e: RecordError) -> Self {
        Error::Record(e)
    }
}

impl From<descriptor::Error> for Error {
    fn from(e: descriptor::Error) -> Self {
        Error::Descriptor(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Syntax { line } => write!(f, "line {line}: not a key, section, or comment"),
            Error::OutsideSection { line } => write!(f, "line {line}: key before any section"),
            Error::DuplicateSection { name } => write!(f, "section [{name}] appears twice"),
            Error::DuplicateKey { section, key } => {
                write!(f, "key {key} appears twice in [{section}]")
            }
            Error::MissingSection { name } => write!(f, "recipe has no [{name}] section"),
            Error::MissingKey { section, key } => write!(f, "[{section}] has no {key}"),
            Error::NotARecipe { key, found } => {
                write!(f, "recipe {key} is {found:?}, not the expected value")
            }
            Error::BadValue { section, key } => write!(f, "[{section}] {key} is not valid"),
            Error::Record(e) => write!(f, "{e}"),
            Error::Descriptor(e) => write!(f, "{e}"),
            Error::Io { path, message } => write!(f, "cannot read {path}: {message}"),
        }
    }
}

/// The output of [`dump`]: recipe text and the binary files it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dump {
    /// The recipe text (`.rcp`).
    pub recipe: String,
    /// Binary payloads named by `from_file`, as `(path, bytes)`.
    pub files: Vec<(String, Vec<u8>)>,
}

/// Dumps `gcd` to recipe text and binary files.
///
/// Binary files are named `{basename}_{block type:04x}_{index:x}.bin`, where
/// `index` is the position of the first binary record. `source` is written as
/// `original_filename`. Trailing bytes after the end record are not dumped.
///
/// A field list and its values become one binary group when the binary
/// records of its block type follow them directly. Any other record is
/// dumped as its type plus its payload, so [`compile`] rebuilds it exactly.
pub fn dump(gcd: &Gcd, basename: &str, source: &str) -> Result<Dump, Error> {
    let records = gcd.records();
    let mut recipe = format!(
        "[{GCD_DUMP}]\ndump_by = {DUMP_BY}\ndump_ver = {DUMP_VER}\noriginal_filename = {source}\n\n\
         # [BLOCK_nn] headers are just for parsing/grouping purposes.\n\
         # Lengths are informational only, they will be calculated upon reassembly.\n"
    );
    let mut files = Vec::new();

    let mut i = 0;
    while i < records.len() {
        if let Some(run) = binary_run(records, i)? {
            let first = i + 2;
            let path = format!("{basename}_{:04x}_{first:x}.bin", run.block);
            let data: Vec<u8> = records[first..run.end]
                .iter()
                .flat_map(|r| r.payload().iter().copied())
                .collect();
            recipe.push_str(&format!("\n[BLOCK_{i}]\nfrom_file = {path}\n"));
            for field in run.descriptor.fields() {
                recipe.push_str(&format!(
                    "0x{:04x} = {}\n",
                    field.id(),
                    value_text(field.value())
                ));
            }
            files.push((path, data));
            i = run.end;
        } else {
            write_generic(&mut recipe, i, &records[i]);
            i += 1;
        }
    }
    Ok(Dump { recipe, files })
}

/// Compiles recipe text into a GCD.
///
/// Each `from_file` path is read with `read`. Checksums are fixed in a final
/// pass, so the result is always valid.
pub fn compile<F>(text: &str, mut read: F) -> Result<Gcd, Error>
where
    F: FnMut(&str) -> io::Result<Vec<u8>>,
{
    let sections = parse_ini(text)?;
    let header = sections
        .iter()
        .find(|s| s.name == GCD_DUMP)
        .ok_or_else(|| Error::MissingSection {
            name: GCD_DUMP.to_string(),
        })?;
    check_header(header, "dump_by", DUMP_BY)?;
    check_header(header, "dump_ver", DUMP_VER)?;

    let mut records = Vec::new();
    for section in &sections {
        if section.name == GCD_DUMP {
            continue;
        }
        if section.get("from_file").is_some() {
            binary_group(section, &mut read, &mut records)?;
        } else {
            records.push(generic_record(section)?);
        }
    }
    Ok(Gcd::from_records(fix_checksums(records)?))
}

/// Compiles the recipe at `path`. Binary paths are read as written, relative
/// to the working directory.
pub fn compile_file(path: impl AsRef<Path>) -> Result<Gcd, Error> {
    let path = path.as_ref();
    let text = fs::read_to_string(path).map_err(|e| Error::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    compile(&text, |p| fs::read(p))
}

// ---- Reading -------------------------------------------------------------

struct Section {
    name: String,
    /// Keys are lowercase, in file order.
    params: Vec<(String, String)>,
}

impl Section {
    fn get(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.as_str() == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Parses INI text the way Python's `configparser` does for recipes: `#` and
/// `;` start comments, `=` or `:` splits keys, keys are lowercased, and an
/// indented line continues the previous value.
fn parse_ini(text: &str) -> Result<Vec<Section>, Error> {
    let mut sections: Vec<Section> = Vec::new();
    // Where the last key sits, so that indented lines can continue its value.
    let mut last: Option<(usize, usize)> = None;

    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if raw.starts_with([' ', '\t']) {
            let (s, p) = last.ok_or(Error::Syntax { line })?;
            let value = &mut sections[s].params[p].1;
            value.push('\n');
            value.push_str(trimmed);
            continue;
        }
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            if sections.iter().any(|s| s.name == name) {
                return Err(Error::DuplicateSection {
                    name: name.to_string(),
                });
            }
            sections.push(Section {
                name: name.to_string(),
                params: Vec::new(),
            });
            last = None;
            continue;
        }

        let split = trimmed.find(['=', ':']).ok_or(Error::Syntax { line })?;
        let section_index = sections
            .len()
            .checked_sub(1)
            .ok_or(Error::OutsideSection { line })?;
        let key = trimmed[..split].trim().to_lowercase();
        let value = trimmed[split + 1..].trim().to_string();
        let section = &mut sections[section_index];
        if section.params.iter().any(|(k, _)| *k == key) {
            return Err(Error::DuplicateKey {
                section: section.name.clone(),
                key,
            });
        }
        section.params.push((key, value));
        last = Some((section_index, section.params.len() - 1));
    }
    Ok(sections)
}

fn check_header(section: &Section, key: &str, expected: &str) -> Result<(), Error> {
    let found = section.get(key).ok_or_else(|| missing(section, key))?;
    if found == expected {
        Ok(())
    } else {
        Err(Error::NotARecipe {
            key: key.to_string(),
            found: found.to_string(),
        })
    }
}

fn missing(section: &Section, key: &str) -> Error {
    Error::MissingKey {
        section: section.name.clone(),
        key: key.to_string(),
    }
}

fn bad(section: &Section, key: &str) -> Error {
    Error::BadValue {
        section: section.name.clone(),
        key: key.to_string(),
    }
}

/// A `from_file` section: a field list, its values, and the binary records
/// read from the file. The file is split into records of at most
/// [`MAX_BLOCK_LEN`] bytes, and a file whose length is an exact multiple of
/// that gets a trailing empty record, as in the Python reference.
fn binary_group<F>(section: &Section, read: &mut F, out: &mut Vec<Record>) -> Result<(), Error>
where
    F: FnMut(&str) -> io::Result<Vec<u8>>,
{
    let path = section
        .get("from_file")
        .ok_or_else(|| missing(section, "from_file"))?;
    let data = read(path).map_err(|e| Error::Io {
        path: path.to_string(),
        message: e.to_string(),
    })?;

    let mut fids = Vec::new();
    let mut payload = Vec::new();
    for (key, value) in &section.params {
        if key == "from_file" || !key.starts_with("0x") {
            continue;
        }
        let id = parse_int(key)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| bad(section, key))?;
        let width = descriptor::width(id).ok_or(descriptor::Error::UnknownField { id })?;
        let bytes = if id == FID_BINARY_LEN {
            encode_int(data.len() as u64, width).ok_or_else(|| bad(section, key))?
        } else {
            encode_field(section, key, value, width)?
        };
        fids.push(id);
        payload.extend_from_slice(&bytes);
    }

    let descriptor = Descriptor::from_values(&fids, &payload)?;
    let block = descriptor
        .block_type()
        .ok_or(descriptor::Error::MissingField { id: FID_BLOCK_TYPE })?;
    out.push(Record::new(
        TYPE_FIELD_LIST,
        descriptor.field_list_payload(),
    )?);
    out.push(Record::new(TYPE_VALUES, descriptor.values_payload())?);

    let mut pos = 0;
    loop {
        let end = (pos + MAX_BLOCK_LEN).min(data.len());
        out.push(Record::new(block, data[pos..end].to_vec())?);
        let n = end - pos;
        pos = end;
        if n < MAX_BLOCK_LEN {
            break;
        }
    }
    Ok(())
}

/// Encodes a field value from the recipe. Numeric values must be `0x` hex,
/// and `Raw31` values must be exactly 31 bytes of hex.
fn encode_field(section: &Section, key: &str, value: &str, width: Width) -> Result<Vec<u8>, Error> {
    match width {
        Width::Raw31 => parse_hex(value)
            .filter(|b| b.len() == width.size())
            .ok_or_else(|| bad(section, key)),
        Width::Zero => Err(bad(section, key)),
        _ => {
            let hex = value.strip_prefix("0x").ok_or_else(|| bad(section, key))?;
            let n = u64::from_str_radix(hex, 16).map_err(|_| bad(section, key))?;
            encode_int(n, width).ok_or_else(|| bad(section, key))
        }
    }
}

/// Little-endian bytes of `n`, if it fits `width`.
fn encode_int(n: u64, width: Width) -> Option<Vec<u8>> {
    match width {
        Width::U8 => u8::try_from(n).ok().map(|v| vec![v]),
        Width::U16 => u16::try_from(n).ok().map(|v| v.to_le_bytes().to_vec()),
        Width::U32 => u32::try_from(n).ok().map(|v| v.to_le_bytes().to_vec()),
        Width::Raw31 | Width::Zero => None,
    }
}

/// A record given by its `type` and payload keys.
fn generic_record(section: &Section) -> Result<Record, Error> {
    let kind_text = section
        .get("type")
        .ok_or_else(|| missing(section, "type"))?;
    let kind = parse_int(kind_text)
        .and_then(|n| u16::try_from(n).ok())
        .ok_or_else(|| bad(section, "type"))?;

    let payload = match kind {
        // Rectifiers are one byte, filled in by the checksum pass.
        TYPE_RECTIFIER => vec![0],
        TYPE_PADDING => match (section.get("value"), section.get("length")) {
            (Some(_), _) => hex_field(section, "value")?,
            (None, Some(length)) => {
                let n = parse_int(length)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| n <= MAX_PAYLOAD_LEN)
                    .ok_or_else(|| bad(section, "length"))?;
                vec![0; n]
            }
            (None, None) => Vec::new(),
        },
        TYPE_COPYRIGHT => match section.get("text") {
            Some(text) => text.as_bytes().to_vec(),
            None => optional_hex(section)?,
        },
        _ => optional_hex(section)?,
    };
    Record::new(kind, payload).map_err(Error::from)
}

fn hex_field(section: &Section, key: &str) -> Result<Vec<u8>, Error> {
    let text = section.get(key).ok_or_else(|| missing(section, key))?;
    parse_hex(text).ok_or_else(|| bad(section, key))
}

fn optional_hex(section: &Section) -> Result<Vec<u8>, Error> {
    if section.get("value").is_some() {
        hex_field(section, "value")
    } else {
        Ok(Vec::new())
    }
}

/// Recomputes every rectifier so that the running sum is 0 mod 256 after it.
fn fix_checksums(records: Vec<Record>) -> Result<Vec<Record>, RecordError> {
    let mut sum = Checksum::new();
    sum.add(&SIGNATURE);
    let mut out = Vec::with_capacity(records.len());
    for record in records {
        if record.kind() == TYPE_RECTIFIER {
            sum.add(&[0x01, 0x00, 0x01, 0x00]);
            let fixer = sum.fixer();
            sum.add(&[fixer]);
            out.push(Record::new(TYPE_RECTIFIER, vec![fixer])?);
        } else {
            // Every payload is at most 0xffff bytes, so the length fits in a u16.
            let len = record.payload().len() as u16;
            sum.add(&record.kind().to_le_bytes());
            sum.add(&len.to_le_bytes());
            sum.add(record.payload());
            out.push(record);
        }
    }
    Ok(out)
}

/// Parses an integer as Python's `int(s, 0)` does for the forms recipes use:
/// `0x` hex or decimal.
fn parse_int(s: &str) -> Option<u64> {
    match s.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// Hex digits, with spaces ignored, as `binascii.unhexlify` reads them.
fn parse_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.bytes().filter(|&b| b != b' ').collect();
    let (pairs, rest) = digits.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|&[hi, lo]| Some((nibble(hi)? << 4) | nibble(lo)?))
        .collect()
}

fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ---- Writing -------------------------------------------------------------

/// A field list and its binary records, found at one position in the file.
struct Run {
    descriptor: Descriptor,
    block: u16,
    /// Index one past the last binary record.
    end: usize,
}

/// If `records[i]` is a field list, `records[i + 1]` its values, and the
/// records after them are binary records of its block type, returns the run.
fn binary_run(records: &[Record], i: usize) -> Result<Option<Run>, Error> {
    let (Some(list), Some(values)) = (records.get(i), records.get(i + 1)) else {
        return Ok(None);
    };
    if list.kind() != TYPE_FIELD_LIST || values.kind() != TYPE_VALUES {
        return Ok(None);
    }
    let fids = descriptor::parse_field_list(list.payload())?;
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

fn value_text(value: &Value) -> String {
    match value {
        Value::U8(v) => format!("0x{v:02x}"),
        Value::U16(v) => format!("0x{v:04x}"),
        Value::U32(v) => format!("0x{v:08x}"),
        Value::Raw31(bytes) => hex(bytes, false),
    }
}

fn hex(bytes: &[u8], spaced: bool) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if spaced && i > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Text that survives the INI round trip unchanged: valid UTF-8 with no line
/// breaks, no surrounding whitespace, and no `%` (which `configparser`
/// interpolates).
fn plain_text(payload: &[u8]) -> Option<&str> {
    let text = core::str::from_utf8(payload).ok()?;
    let safe = !text.contains(['\n', '\r', '%']) && text.trim() == text;
    safe.then_some(text)
}

fn write_generic(out: &mut String, index: usize, record: &Record) {
    let kind = record.kind();
    let payload = record.payload();
    out.push_str(&format!("\n[BLOCK_{index}]\ntype = 0x{kind:04x}\n"));
    if kind == TYPE_RECTIFIER {
        // The value is recomputed on compile.
    } else if kind == TYPE_PADDING && payload.iter().all(|&b| b == 0) {
        out.push_str(&format!("length = {}\n", payload.len()));
    } else if kind == TYPE_COPYRIGHT && plain_text(payload).is_some() {
        let text = plain_text(payload).unwrap_or_default();
        out.push_str(&format!("length = {}\ntext = {text}\n", payload.len()));
    } else {
        out.push_str(&format!(
            "length = {}\nvalue = {}\n",
            payload.len(),
            hex(payload, true)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptor::binaries;
    use alloc::string::ToString;
    use std::collections::HashMap;

    const OK_HEADER: &str = "[GCD_DUMP]\ndump_by = grmn-gcd\ndump_ver = 1\n";

    fn no_files(_: &str) -> io::Result<Vec<u8>> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no such file"))
    }

    /// A descriptor like the FR245 1370 main image: block 0x0505, length
    /// `len`, hw_id 0x0c04, version 0x055a.
    fn binary_body(path: &str) -> String {
        format!(
            "\n[BLOCK_0]\nfrom_file = {path}\n0x000b = 0x00\n0x000a = 0x00\n\
             0x100a = 0x0505\n0x2015 = 0x00000000\n0x1009 = 0x0c04\n\
             0x1014 = 0x00d2\n0x1015 = 0x0320\n0x100d = 0x055a\n"
        )
    }

    /// Checks every rectifier: after each one, the running sum is 0 mod 256.
    fn checksums_valid(bytes: &[u8]) -> bool {
        let mut sum: u8 = 0;
        for &b in &bytes[..SIGNATURE.len()] {
            sum = sum.wrapping_add(b);
        }
        let mut pos = SIGNATURE.len();
        while pos + 4 <= bytes.len() {
            let kind = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
            let len = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            if kind == 0xffff && len == 0 {
                return true;
            }
            for &b in &bytes[pos..pos + 4 + len] {
                sum = sum.wrapping_add(b);
            }
            if kind == TYPE_RECTIFIER && sum != 0 {
                return false;
            }
            pos += 4 + len;
        }
        false
    }

    #[test]
    fn parser_reads_sections_keys_and_continuations() {
        let text = "# comment\n[GCD_DUMP]\ndump_by = grmn-gcd\nDUMP_VER: 1\n\
                    [BLOCK_0]\ntext = first\n   second\n";
        let sections = parse_ini(text).unwrap();
        assert_eq!(sections[0].name, "GCD_DUMP");
        assert_eq!(sections[0].get("dump_ver"), Some("1"));
        assert_eq!(sections[1].get("text"), Some("first\nsecond"));
    }

    #[test]
    fn parser_rejects_duplicates_and_stray_lines() {
        assert!(matches!(
            parse_ini("[A]\nk = 1\nk = 2\n"),
            Err(Error::DuplicateKey { .. })
        ));
        assert!(matches!(
            parse_ini("[A]\n[A]\n"),
            Err(Error::DuplicateSection { .. })
        ));
        assert_eq!(
            parse_ini("k = 1\n").err(),
            Some(Error::OutsideSection { line: 1 })
        );
        assert_eq!(
            parse_ini("[A]\nnonsense\n").err(),
            Some(Error::Syntax { line: 2 })
        );
    }

    #[test]
    fn compile_checks_the_grmn_gcd_dump_header() {
        assert!(matches!(
            compile("[BLOCK_0]\ntype = 3\n", no_files),
            Err(Error::MissingSection { .. })
        ));
        assert!(matches!(
            compile("[GCD_DUMP]\ndump_ver = 1\n", no_files),
            Err(Error::MissingKey { .. })
        ));
        assert!(matches!(
            compile("[GCD_DUMP]\ndump_by = other\ndump_ver = 1\n", no_files),
            Err(Error::NotARecipe { .. })
        ));
        assert!(matches!(
            compile("[GCD_DUMP]\ndump_by = grmn-gcd\ndump_ver = 2\n", no_files),
            Err(Error::NotARecipe { .. })
        ));
    }

    #[test]
    fn generic_records_compile_and_checksums_are_fixed() {
        let body = "[BLOCK_0]\ntype = 0x0001\n\
                    [BLOCK_1]\ntype = 0x0003\nvalue = 41 42\n\
                    [BLOCK_2]\ntype = 0x0002\nlength = 3\n\
                    [BLOCK_3]\ntype = 0x0005\ntext = Copyright\n\
                    [BLOCK_4]\ntype = 0x0001\n";
        let gcd = compile(&format!("{OK_HEADER}{body}"), no_files).unwrap();
        let kinds: Vec<u16> = gcd.records().iter().map(|r| r.kind()).collect();
        assert_eq!(kinds, [1, 3, 2, 5, 1]);
        assert_eq!(gcd.records()[1].payload(), &[0x41, 0x42]);
        assert_eq!(gcd.records()[2].payload(), &[0, 0, 0]);
        assert_eq!(gcd.records()[3].payload(), b"Copyright");
        assert!(checksums_valid(&gcd.to_bytes()));
    }

    #[test]
    fn binary_group_splits_payload_and_sets_length() {
        let data = vec![0xa5u8; 2 * MAX_BLOCK_LEN + 5];
        let mut files = HashMap::new();
        files.insert("in.bin".to_string(), data.clone());
        let body = binary_body("in.bin");
        let gcd = compile(&format!("{OK_HEADER}{body}"), |p| {
            files
                .get(p)
                .cloned()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing"))
        })
        .unwrap();

        let sizes: Vec<usize> = gcd.records()[2..]
            .iter()
            .map(|r| r.payload().len())
            .collect();
        assert_eq!(sizes, [MAX_BLOCK_LEN, MAX_BLOCK_LEN, 5]);
        let found = binaries(&gcd).unwrap();
        assert_eq!(found[0].descriptor().binary_len(), Some(data.len() as u32));
        assert_eq!(found[0].payload(), data);
    }

    #[test]
    fn exact_multiple_gets_a_trailing_empty_record() {
        let data = vec![0x11u8; MAX_BLOCK_LEN];
        let body = binary_body("in.bin");
        let gcd = compile(&format!("{OK_HEADER}{body}"), |_| Ok(data.clone())).unwrap();
        let sizes: Vec<usize> = gcd.records()[2..]
            .iter()
            .map(|r| r.payload().len())
            .collect();
        assert_eq!(sizes, [MAX_BLOCK_LEN, 0]);
    }

    #[test]
    fn unknown_field_and_bad_values_are_errors() {
        let unknown = "[BLOCK_0]\nfrom_file = in.bin\n0x1234 = 0x00\n0x100a = 0x0505\n";
        assert_eq!(
            compile(&format!("{OK_HEADER}{unknown}"), |_| Ok(vec![])).err(),
            Some(Error::Descriptor(descriptor::Error::UnknownField {
                id: 0x1234
            }))
        );

        let overflow = "[BLOCK_0]\nfrom_file = in.bin\n0x000a = 0x100\n0x100a = 0x0505\n";
        assert!(matches!(
            compile(&format!("{OK_HEADER}{overflow}"), |_| Ok(vec![])),
            Err(Error::BadValue { .. })
        ));

        let no_block = "[BLOCK_0]\nfrom_file = in.bin\n0x1009 = 0x0c04\n";
        assert_eq!(
            compile(&format!("{OK_HEADER}{no_block}"), |_| Ok(vec![])).err(),
            Some(Error::Descriptor(descriptor::Error::MissingField {
                id: FID_BLOCK_TYPE
            }))
        );

        let no_type = "[BLOCK_0]\nvalue = 00\n";
        assert!(matches!(
            compile(&format!("{OK_HEADER}{no_type}"), no_files),
            Err(Error::MissingKey { .. })
        ));

        let bad_hex = "[BLOCK_0]\ntype = 0x0003\nvalue = 4z\n";
        assert!(matches!(
            compile(&format!("{OK_HEADER}{bad_hex}"), no_files),
            Err(Error::BadValue { .. })
        ));
    }

    #[test]
    fn missing_binary_file_is_an_io_error() {
        let body = binary_body("nowhere.bin");
        assert!(matches!(
            compile(&format!("{OK_HEADER}{body}"), no_files),
            Err(Error::Io { .. })
        ));
    }

    #[test]
    fn dump_then_compile_gives_the_same_bytes() {
        let body = binary_body("in.bin");
        let data: Vec<u8> = (0..(MAX_BLOCK_LEN + 300)).map(|i| i as u8).collect();
        let extra = "\n[BLOCK_9]\ntype = 0x0001\n[BLOCK_10]\ntype = 0x0002\nlength = 4\n\
                     [BLOCK_11]\ntype = 0x0003\nvalue = 00 ff 10\n\
                     [BLOCK_12]\ntype = 0x0005\ntext = 100%\n";
        let recipe = format!("{OK_HEADER}{body}{extra}");
        let source = compile(&recipe, |_| Ok(data.clone())).unwrap();
        let original = source.to_bytes();

        let dumped = dump(&source, "/base/x", "source.gcd").unwrap();
        assert_eq!(dumped.files.len(), 1);
        assert_eq!(dumped.files[0].0, "/base/x_0505_2.bin");
        let rebuilt = compile(&dumped.recipe, |p| {
            dumped
                .files
                .iter()
                .find(|(name, _)| name == p)
                .map(|(_, bytes)| bytes.clone())
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing"))
        })
        .unwrap();
        assert_eq!(rebuilt.to_bytes(), original);
    }

    #[test]
    fn field_list_without_binaries_is_dumped_as_a_generic_record() {
        // Field list [0x000b, 0x5003] followed by a value that no binary follows.
        let body = "[BLOCK_0]\ntype = 0x0006\nvalue = 0b 00 03 50\n\
                    [BLOCK_1]\ntype = 0x0007\nvalue = 00\n";
        let source = compile(&format!("{OK_HEADER}{body}"), no_files).unwrap();
        let dumped = dump(&source, "/base/x", "source.gcd").unwrap();
        assert!(dumped.files.is_empty());
        let rebuilt = compile(&dumped.recipe, no_files).unwrap();
        assert_eq!(rebuilt.to_bytes(), source.to_bytes());
    }
}
