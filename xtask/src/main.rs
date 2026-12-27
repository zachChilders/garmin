//! Build helpers for the firmware image and GCD packaging.
//!
//! `pack <elf>` flattens the loadable segments of a firmware ELF into a raw
//! image, packs it as region 0x02bd into the FR245 1370 template from
//! `$GCD_FIXTURES_DIR`, and writes `target/GUPDATE.GCD`.
//!
//! `build-update` does the same for the `fw` crate, building it first. It
//! refuses to run unless `FR245_I_UNDERSTAND=1` is set, and it prints a
//! warning that the output must not be flashed yet. Nothing here flashes a
//! device or touches a mounted volume.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};

use object::read::elf::{ElfFile, FileHeader, ProgramHeader};
use object::{elf, Endianness, File as ObjectFile};

mod fcf;

/// The stock file whose headers and descriptors the image is packed with.
const TEMPLATE_NAME: &str = "Forerunner245_1370.gcd";
/// Block type of the main application region.
const MAIN_REGION: u16 = 0x02bd;
/// Physical load base of the 0x02bd image (C1, #43). The first 0x3000 bytes are the
/// bootloader, which this update does not replace. Keep in step with crates/fw/memory.x.
const IMAGE_BASE: u32 = 0x3000;

/// Rust target for the firmware (see docs/re/cpu-target.md).
const FW_TARGET: &str = "thumbv7em-none-eabihf";
/// Environment variable that must be `1` before `build-update` will run.
const GATE_VAR: &str = "FR245_I_UNDERSTAND";
const USAGE: &str = "usage:\n  cargo run -p xtask -- pack <elf> [--out PATH]\n  \
    cargo run -p xtask -- build-update [--elf PATH] [--out PATH]";

/// Options shared by `pack` and `build-update`.
#[derive(Default, Debug, PartialEq, Eq)]
struct Options {
    elf: Option<PathBuf>,
    out: Option<PathBuf>,
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.split_first() {
        Some((command, rest)) if command == "pack" => parse_options(rest).and_then(|opts| {
            let elf = opts.elf.clone().ok_or("pack needs an ELF path")?;
            pack_to(&elf, &opts.out_or_default())
        }),
        Some((command, rest)) if command == "build-update" => {
            parse_options(rest).and_then(build_update)
        }
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(out) => {
            println!("wrote {}", out.display());
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::from(2)
        }
    }
}

impl Options {
    fn out_or_default(&self) -> PathBuf {
        self.out.clone().unwrap_or_else(default_out)
    }
}

/// Parses `[ELF] [--elf PATH] [--out PATH]`. A bare first argument is the ELF.
fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut it = args.iter().peekable();
    if let Some(first) = it.peek() {
        if !first.starts_with("--") {
            opts.elf = Some(PathBuf::from(*first));
            it.next();
        }
    }
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--elf" => {
                let path = it.next().ok_or("--elf needs a path")?;
                opts.elf = Some(PathBuf::from(path));
            }
            "--out" => {
                let path = it.next().ok_or("--out needs a path")?;
                opts.out = Some(PathBuf::from(path));
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}")),
        }
    }
    Ok(opts)
}

/// Refuses to continue unless the gate variable is exactly `1`.
fn check_gate(value: Option<&str>) -> Result<(), String> {
    if value == Some("1") {
        Ok(())
    } else {
        Err(format!(
            "refusing to build an update: set {GATE_VAR}=1 after reading the warning"
        ))
    }
}

/// Prints the bold warning that the image must not be flashed yet.
fn print_warning() {
    const BOLD: &str = "\x1b[1m";
    const RESET: &str = "\x1b[0m";
    eprintln!("{BOLD}WARNING: GUPDATE.GCD is an unverified firmware image.{RESET}");
    eprintln!("{BOLD}It must NOT be flashed until Phase 0 confirms there is no{RESET}");
    eprintln!("{BOLD}integrity check and a recovery path (docs/plan.md).{RESET}");
}

/// Builds `fw` for the watch target and packs it into the update file.
///
/// The warning prints first, so it appears even when the gate refuses.
fn build_update(opts: Options) -> Result<PathBuf, String> {
    print_warning();
    check_gate(env::var(GATE_VAR).ok().as_deref())?;
    let out = checked_out(&opts.out_or_default())?;
    let elf = match &opts.elf {
        Some(path) => path.clone(),
        None => build_fw()?,
    };
    pack_to(&elf, &out)
}

/// The workspace root with `..` removed, so paths compare lexically.
fn canonical_root() -> PathBuf {
    fs::canonicalize(workspace_root()).unwrap_or_else(|_| workspace_root())
}

/// Checks that an output path is inside `target/`, the only place this tool
/// may write. Relative paths are taken from the workspace root. Symlinks in
/// the path are not resolved, so a symlink under `target/` could still point
/// elsewhere.
fn checked_out(out: &Path) -> Result<PathBuf, String> {
    let root = canonical_root();
    let target = root.join("target");
    let path = if out.is_absolute() {
        out.to_path_buf()
    } else {
        root.join(out)
    };
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!("output {} must not contain `..`", path.display()));
    }
    if path == target || !path.starts_with(&target) {
        return Err(format!(
            "output must be inside {} (got {})",
            target.display(),
            path.display()
        ));
    }
    Ok(path)
}

/// Runs `cargo build -p fw --release --target <FW_TARGET>` and returns the ELF.
fn build_fw() -> Result<PathBuf, String> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(workspace_root())
        .args(["build", "-p", "fw", "--release", "--target", FW_TARGET])
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err("building fw failed".into());
    }
    Ok(workspace_root()
        .join("target")
        .join(FW_TARGET)
        .join("release")
        .join("fw"))
}

/// Packs the ELF at `elf` into a GCD at `out` and returns `out`.
fn pack_to(elf: &Path, out: &Path) -> Result<PathBuf, String> {
    let out = checked_out(out)?;
    let fixtures = env::var_os("GCD_FIXTURES_DIR").ok_or("GCD_FIXTURES_DIR is not set")?;
    let template_path = PathBuf::from(fixtures).join(TEMPLATE_NAME);
    let template_bytes =
        fs::read(&template_path).map_err(|e| format!("{}: {e}", template_path.display()))?;
    let template =
        gcd::parse(&template_bytes).map_err(|e| format!("{}: {e}", template_path.display()))?;

    let elf_bytes = fs::read(elf).map_err(|e| format!("{}: {e}", elf.display()))?;
    let image = flatten(&elf_bytes)?;
    // Refuse before anything is written: an FSEC that secures the chip locks
    // out SWD permanently. The check runs at the image's real base. The 0x02bd
    // image starts at 0x3000 and does not cover the FCF at 0x400, so the check
    // reports NotCovered and nothing is refused. It applies only to an image
    // that covers the FCF, which is a bootloader image. The check mirrors tools/swd.
    if let fcf::Report::Unsecured { warnings, .. } = fcf::check_fcf(IMAGE_BASE, &image)? {
        for warning in warnings {
            eprintln!("warning: FCF: {warning}");
        }
    }

    let packed =
        gcd::pack::pack(&template, &[(MAIN_REGION, &image)], None).map_err(|e| e.to_string())?;

    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(&out, packed.to_bytes()).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out)
}

/// The workspace root: the parent of the `xtask` crate.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// `target/GUPDATE.GCD` under the workspace root.
fn default_out() -> PathBuf {
    canonical_root().join("target").join("GUPDATE.GCD")
}

/// Flattens the loadable segments of an ELF file into a raw image, as
/// `objcopy -O binary` does: each segment goes to its load address
/// (`p_paddr`), gaps are zero-filled, and memory that is not stored in the
/// file (`p_memsz` beyond `p_filesz`) is left out.
fn flatten(data: &[u8]) -> Result<Vec<u8>, String> {
    let file = ObjectFile::parse(data).map_err(|e| format!("not an ELF file: {e}"))?;
    let mut parts: Vec<(u64, &[u8])> = Vec::new();
    match &file {
        ObjectFile::Elf32(elf) => load_segments(elf, &mut parts)?,
        ObjectFile::Elf64(elf) => load_segments(elf, &mut parts)?,
        _ => return Err("not an ELF file".into()),
    }

    let base = parts
        .iter()
        .map(|(addr, _)| *addr)
        .min()
        .ok_or("the ELF file has no loadable segments")?;
    if base != u64::from(IMAGE_BASE) {
        return Err(format!(
            "the lowest load address is 0x{base:x}, but the 0x02bd region is linked at 0x{IMAGE_BASE:x}; refusing"
        ));
    }
    let end = parts
        .iter()
        .map(|(addr, bytes)| addr + bytes.len() as u64)
        .max()
        .unwrap_or(base);
    let len = usize::try_from(end - base).map_err(|_| "image is too large")?;
    let mut image = vec![0u8; len];
    for (addr, bytes) in parts {
        let at = (addr - base) as usize;
        image[at..at + bytes.len()].copy_from_slice(bytes);
    }
    Ok(image)
}

/// Collects `(load address, bytes)` for each loadable segment with file data.
fn load_segments<'data, Elf: FileHeader<Endian = Endianness>>(
    file: &ElfFile<'data, Elf>,
    parts: &mut Vec<(u64, &'data [u8])>,
) -> Result<(), String> {
    let endian = file.endian();
    for header in file.elf_program_headers() {
        if header.p_type(endian) != elf::PT_LOAD {
            continue;
        }
        let filesz: u64 = header.p_filesz(endian).into();
        if filesz == 0 {
            continue;
        }
        let addr: u64 = header.p_paddr(endian).into();
        let bytes = header
            .data(endian, file.data())
            .map_err(|()| "a loadable segment lies outside the file".to_string())?;
        parts.push((addr, bytes));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A little-endian ELF32 file with one `PT_LOAD` per `(paddr, bytes)`.
    /// Each segment's virtual address differs from its physical address, so
    /// tests can tell which one `flatten` uses.
    fn elf32(segments: &[(u32, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0x7f, b'E', b'L', b'F', 1, 1, 1, 0]);
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&2u16.to_le_bytes()); // e_type: executable
        out.extend_from_slice(&40u16.to_le_bytes()); // e_machine: ARM
        out.extend_from_slice(&1u32.to_le_bytes()); // e_version
        out.extend_from_slice(&0u32.to_le_bytes()); // e_entry
        out.extend_from_slice(&52u32.to_le_bytes()); // e_phoff
        out.extend_from_slice(&0u32.to_le_bytes()); // e_shoff
        out.extend_from_slice(&0u32.to_le_bytes()); // e_flags
        out.extend_from_slice(&52u16.to_le_bytes()); // e_ehsize
        out.extend_from_slice(&32u16.to_le_bytes()); // e_phentsize
        out.extend_from_slice(&(segments.len() as u16).to_le_bytes()); // e_phnum
        out.extend_from_slice(&40u16.to_le_bytes()); // e_shentsize
        out.extend_from_slice(&0u16.to_le_bytes()); // e_shnum
        out.extend_from_slice(&0u16.to_le_bytes()); // e_shstrndx

        let mut offset = 52 + 32 * segments.len() as u32;
        for (paddr, bytes) in segments {
            let len = bytes.len() as u32;
            out.extend_from_slice(&1u32.to_le_bytes()); // p_type: PT_LOAD
            out.extend_from_slice(&offset.to_le_bytes()); // p_offset
            out.extend_from_slice(&(paddr.wrapping_add(0x2000_0000)).to_le_bytes()); // p_vaddr
            out.extend_from_slice(&paddr.to_le_bytes()); // p_paddr
            out.extend_from_slice(&len.to_le_bytes()); // p_filesz
            out.extend_from_slice(&len.to_le_bytes()); // p_memsz
            out.extend_from_slice(&5u32.to_le_bytes()); // p_flags
            out.extend_from_slice(&4u32.to_le_bytes()); // p_align
            offset += len;
        }
        for (_, bytes) in segments {
            out.extend_from_slice(bytes);
        }
        out
    }

    #[test]
    fn segments_go_to_their_load_addresses_with_zero_gaps() {
        let elf = elf32(&[(0x3000, &[1, 2]), (0x3004, &[3])]);
        assert_eq!(flatten(&elf).unwrap(), [1, 2, 0, 0, 3]);
    }

    #[test]
    fn the_image_base_is_0x3000() {
        let elf = elf32(&[(0x3000, &[9, 8, 7])]);
        assert_eq!(flatten(&elf).unwrap(), [9, 8, 7]);
    }

    #[test]
    fn a_lowest_load_address_other_than_0x3000_is_refused() {
        let elf = elf32(&[(0, &[9, 8, 7])]);
        let err = flatten(&elf).unwrap_err();
        assert!(err.contains("linked at 0x3000"), "{err}");
        let elf = elf32(&[(0x0800_0000, &[9, 8, 7])]);
        assert!(flatten(&elf).is_err());
    }

    #[test]
    fn outputs_must_stay_inside_target() {
        assert!(checked_out(Path::new("target/x.gcd")).is_ok());
        assert!(checked_out(Path::new("target/sub/x.gcd")).is_ok());
        assert!(checked_out(Path::new("x.gcd")).is_err());
        assert!(checked_out(Path::new("target/../x.gcd")).is_err());
        assert!(checked_out(Path::new("/tmp/x.gcd")).is_err());
        assert!(checked_out(Path::new("target")).is_err());
        let inside = canonical_root().join("target").join("ok.gcd");
        assert!(checked_out(&inside).is_ok());
    }

    #[test]
    fn a_file_with_no_loadable_segments_is_an_error() {
        assert!(flatten(&elf32(&[])).is_err());
    }

    #[test]
    fn the_gate_needs_exactly_one() {
        assert!(check_gate(Some("1")).is_ok());
        assert!(check_gate(None).is_err());
        assert!(check_gate(Some("")).is_err());
        assert!(check_gate(Some("0")).is_err());
        assert!(check_gate(Some("yes")).is_err());
    }

    #[test]
    fn options_take_a_bare_elf_or_flags() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let bare = parse_options(&args(&["fw.elf", "--out", "o.gcd"])).unwrap();
        assert_eq!(bare.elf, Some(PathBuf::from("fw.elf")));
        assert_eq!(bare.out, Some(PathBuf::from("o.gcd")));

        let flags = parse_options(&args(&["--elf", "fw.elf"])).unwrap();
        assert_eq!(flags.elf, Some(PathBuf::from("fw.elf")));
        assert_eq!(flags.out, None);

        assert!(parse_options(&args(&["--elf"])).is_err());
        assert!(parse_options(&args(&["--bogus"])).is_err());
    }

    #[test]
    fn non_elf_input_is_an_error() {
        assert!(flatten(b"not an elf file at all").is_err());
    }
}
