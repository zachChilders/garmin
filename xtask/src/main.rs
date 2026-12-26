//! Build helpers for the firmware image and GCD packaging.
//!
//! `pack <elf>` flattens the loadable segments of a firmware ELF into a raw
//! image, packs it as region 0x02bd into the FR245 1370 template from
//! `$GCD_FIXTURES_DIR`, and writes `target/GUPDATE.GCD`. It does not flash
//! anything or touch a mounted volume.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use object::read::elf::{ElfFile, FileHeader, ProgramHeader};
use object::{elf, Endianness, File as ObjectFile};

/// The stock file whose headers and descriptors the image is packed with.
const TEMPLATE_NAME: &str = "Forerunner245_1370.gcd";
/// Block type of the main application region.
const MAIN_REGION: u16 = 0x02bd;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [command, elf] if command == "pack" => match pack(Path::new(elf)) {
            Ok(out) => {
                println!("wrote {}", out.display());
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("xtask: {message}");
                ExitCode::from(2)
            }
        },
        _ => {
            eprintln!("usage: cargo run -p xtask -- pack <elf>");
            ExitCode::from(2)
        }
    }
}

/// Packs the ELF at `elf` into `target/GUPDATE.GCD` and returns that path.
fn pack(elf: &Path) -> Result<PathBuf, String> {
    let fixtures = env::var_os("GCD_FIXTURES_DIR").ok_or("GCD_FIXTURES_DIR is not set")?;
    let template_path = PathBuf::from(fixtures).join(TEMPLATE_NAME);
    let template_bytes =
        fs::read(&template_path).map_err(|e| format!("{}: {e}", template_path.display()))?;
    let template =
        gcd::parse(&template_bytes).map_err(|e| format!("{}: {e}", template_path.display()))?;

    let elf_bytes = fs::read(elf).map_err(|e| format!("{}: {e}", elf.display()))?;
    let image = flatten(&elf_bytes)?;

    let packed =
        gcd::pack::pack(&template, &[(MAIN_REGION, &image)], None).map_err(|e| e.to_string())?;

    let dir = output_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let out = dir.join("GUPDATE.GCD");
    fs::write(&out, packed.to_bytes()).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out)
}

/// The `target` directory of this workspace.
fn output_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("target")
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
        let elf = elf32(&[(0x1000, &[1, 2]), (0x1004, &[3])]);
        assert_eq!(flatten(&elf).unwrap(), [1, 2, 0, 0, 3]);
    }

    #[test]
    fn image_starts_at_the_lowest_load_address() {
        let elf = elf32(&[(0x0800_0000, &[9, 8, 7])]);
        assert_eq!(flatten(&elf).unwrap(), [9, 8, 7]);
    }

    #[test]
    fn a_file_with_no_loadable_segments_is_an_error() {
        assert!(flatten(&elf32(&[])).is_err());
    }

    #[test]
    fn non_elf_input_is_an_error() {
        assert!(flatten(b"not an elf file at all").is_err());
    }
}
