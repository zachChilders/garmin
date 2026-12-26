//! `gcd`: inspect, validate, dump and compile Garmin GCD update files.
//!
//! Exit status: 0 on success, 1 when `validate` finds a bad checksum, and 2
//! for any other error (unreadable or malformed input, failed writes).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use gcd::{recipe, Checksum, ComponentHeader, Gcd, Record, SIGNATURE};

/// Exit status when `validate` finds a bad checksum.
const EXIT_INVALID: u8 = 1;
/// Exit status for any other error.
const EXIT_ERROR: u8 = 2;

/// Record type of a type-1 checksum fixer.
const TYPE_RECTIFIER: u16 = 0x0001;
/// Record type of a binary component.
const TYPE_COMPONENT: u16 = 0x0401;
/// Bytes in a record header: `u16` type plus `u16` length.
const HEADER_LEN: usize = 4;

/// Inspect and build Garmin GCD update files.
#[derive(Parser)]
#[command(name = "gcd", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the records of a GCD file. Runs of the same type are collapsed.
    Struct {
        /// The GCD file to read.
        gcd: PathBuf,
        /// Print every record instead of collapsing runs.
        #[arg(long)]
        verbose: bool,
    },
    /// Check every type-1 checksum fixer. Exits 1 if any fixer is wrong.
    Validate {
        /// The GCD file to check.
        gcd: PathBuf,
    },
    /// Dump a GCD to `<outbase>.rcp` plus one `.bin` file per binary group.
    ///
    /// Existing files with the same names are overwritten.
    Dump {
        /// The GCD file to read.
        gcd: PathBuf,
        /// Base name for the output files, for example `out/fw`.
        outbase: String,
    },
    /// Build a GCD from a recipe. Binary paths are read relative to the
    /// working directory, as in the Python reference.
    Compile {
        /// The recipe (`.rcp`) to read.
        rcp: PathBuf,
        /// The GCD file to write.
        out: PathBuf,
    },
    /// Replace binary regions of a template GCD and write the result.
    ///
    /// Headers and descriptors are copied from the template. In each replaced
    /// region only the binary length (0x2015) changes, plus the version
    /// (0x100d) when `--version` is given.
    Pack {
        /// The stock GCD to take headers and descriptors from.
        #[arg(long)]
        template: PathBuf,
        /// A region to replace, as BLOCK=FILE, for example 0x02bd=fw.bin.
        /// Repeat the option for more regions.
        #[arg(long = "region", value_name = "BLOCK=FILE", required = true)]
        regions: Vec<String>,
        /// Version to write to field 0x100d of the replaced regions.
        #[arg(long, value_name = "N", value_parser = parse_u16)]
        version: Option<u16>,
        /// The GCD file to write.
        #[arg(short, long)]
        out: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Struct { gcd, verbose } => cmd_struct(&gcd, verbose).map(|()| ExitCode::SUCCESS),
        Command::Validate { gcd } => cmd_validate(&gcd).map(|ok| {
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(EXIT_INVALID)
            }
        }),
        Command::Dump { gcd, outbase } => cmd_dump(&gcd, &outbase).map(|()| ExitCode::SUCCESS),
        Command::Compile { rcp, out } => cmd_compile(&rcp, &out).map(|()| ExitCode::SUCCESS),
        Command::Pack {
            template,
            regions,
            version,
            out,
        } => cmd_pack(&template, &regions, version, &out).map(|()| ExitCode::SUCCESS),
    };
    result.unwrap_or_else(|message| {
        eprintln!("gcd: {message}");
        ExitCode::from(EXIT_ERROR)
    })
}

/// Reads and parses a GCD file. Warns on stderr about trailing bytes.
fn load(path: &Path) -> Result<Gcd, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let gcd = gcd::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if !gcd.trailing().is_empty() {
        eprintln!(
            "warning: {}: {} trailing bytes after the end record",
            path.display(),
            gcd.trailing().len()
        );
    }
    Ok(gcd)
}

fn write(path: &Path, data: impl AsRef<[u8]>) -> Result<(), String> {
    fs::write(path, data).map_err(|e| format!("{}: {e}", path.display()))
}

/// Byte offset of each record's header, counting from the start of the file.
fn offsets(records: &[Record]) -> Vec<usize> {
    let mut at = SIGNATURE.len();
    records
        .iter()
        .map(|r| {
            let here = at;
            at += HEADER_LEN + r.payload().len();
            here
        })
        .collect()
}

/// Describes one record on a single line, with extra detail for `0x0401`.
fn describe(record: &Record, offset: usize) -> String {
    let mut line = format!(
        "type 0x{:04x} at 0x{offset:x}, {} bytes",
        record.kind(),
        record.payload().len()
    );
    if record.kind() == TYPE_COMPONENT {
        match ComponentHeader::of(record) {
            Some(ComponentHeader::Firmware {
                version,
                sku,
                hw_id,
            }) => line.push_str(&format!(
                " - SKU {sku}, hw_id {hw_id} (0x{hw_id:04x}), version {version}"
            )),
            Some(ComponentHeader::SoftwareInventory { name }) => {
                line.push_str(&format!(" - software inventory {name}"));
            }
            Some(ComponentHeader::Unknown) | None => line.push_str(" - unknown header"),
        }
    }
    line
}

fn cmd_struct(path: &Path, verbose: bool) -> Result<(), String> {
    let gcd = load(path)?;
    let records = gcd.records();
    let offs = offsets(records);
    let mut i = 0;
    while i < records.len() {
        let kind = records[i].kind();
        let mut end = i + 1;
        if !verbose {
            while end < records.len() && records[end].kind() == kind {
                end += 1;
            }
        }
        if end - i == 1 {
            println!("#{i:03}: {}", describe(&records[i], offs[i]));
        } else {
            let bytes: usize = records[i..end].iter().map(|r| r.payload().len()).sum();
            println!(
                "#{i:03}: type 0x{kind:04x} at 0x{:x}, {} records, {bytes} payload bytes total",
                offs[i],
                end - i
            );
        }
        i = end;
    }
    Ok(())
}

/// Returns `Ok(true)` when every type-1 fixer is correct.
///
/// A fixer is correct when the byte sum of the file from its start, up to the
/// fixer's byte, is 0 mod 256. This is the rule the Python `validate` checks.
fn cmd_validate(path: &Path) -> Result<bool, String> {
    let gcd = load(path)?;
    let mut sum = Checksum::new();
    sum.add(&SIGNATURE);
    let mut all_ok = true;
    let offs = offsets(gcd.records());
    for (record, &offset) in gcd.records().iter().zip(&offs) {
        let payload = record.payload();
        sum.add(&record.kind().to_le_bytes());
        sum.add(&(payload.len() as u16).to_le_bytes());
        if record.kind() == TYPE_RECTIFIER {
            let expected = sum.fixer();
            let good = payload.len() == 1 && payload[0] == expected;
            let found = payload
                .first()
                .map_or_else(|| "--".into(), |b| format!("{b:02x}"));
            let state = if good { "OK" } else { "INVALID" };
            println!(
                "TLV0001 at 0x{:x}: {found} (expected: {expected:02x}) = {state}",
                offset + HEADER_LEN
            );
            all_ok &= good;
        }
        sum.add(payload);
    }
    if all_ok {
        println!("ALL CHECKSUMS VALID.");
    } else {
        println!("ONE OR MORE CHECKSUMS INVALID!");
    }
    Ok(all_ok)
}

fn cmd_dump(path: &Path, outbase: &str) -> Result<(), String> {
    let gcd = load(path)?;
    let dumped = recipe::dump(&gcd, outbase, &path.display().to_string())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    write(Path::new(&format!("{outbase}.rcp")), &dumped.recipe)?;
    for (file, data) in &dumped.files {
        write(Path::new(file), data)?;
    }
    Ok(())
}

fn cmd_compile(rcp: &Path, out: &Path) -> Result<(), String> {
    let gcd = recipe::compile_file(rcp).map_err(|e| format!("{}: {e}", rcp.display()))?;
    write(out, gcd.to_bytes())
}

fn cmd_pack(
    template: &Path,
    regions: &[String],
    version: Option<u16>,
    out: &Path,
) -> Result<(), String> {
    let stock = load(template)?;
    let mut files = Vec::new();
    for spec in regions {
        let (block, path) = spec
            .split_once('=')
            .ok_or_else(|| format!("--region {spec}: expected BLOCK=FILE"))?;
        let block = parse_u16(block).map_err(|e| format!("--region {spec}: {e}"))?;
        let data = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        files.push((block, data));
    }
    let slices: Vec<(u16, &[u8])> = files.iter().map(|(b, d)| (*b, d.as_slice())).collect();
    let packed = gcd::pack::pack(&stock, &slices, version).map_err(|e| e.to_string())?;
    write(out, packed.to_bytes())
}

/// Parses a 16-bit number given as `0x` hex or decimal.
fn parse_u16(text: &str) -> Result<u16, String> {
    let n = match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse::<u32>(),
    }
    .map_err(|e| format!("'{text}' is not a number: {e}"))?;
    u16::try_from(n).map_err(|_| format!("'{text}' does not fit in 16 bits"))
}
