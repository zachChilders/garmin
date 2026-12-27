//! FAT volume layer over a block device. `no_std` with `alloc`.
//!
//! UNVERIFIED ON HARDWARE. Host-tested against an in-memory device. Nothing
//! here has run against the watch's flash.
//!
//! # Why FAT
//!
//! The FAT choice is from the RE notes, not a guess. `docs/re/subsystems.md`
//! lists strings from the main image: `FAT Sector`, `Dir Sector`, `FS errors
//! fixed` and `tfs_fat_chkdsk failed`. The watch checks and repairs a FAT
//! volume, so the stock layout is FAT. littlefs would not match it. The volume
//! layout in `docs/re/flash-map.md` is still unknown, so this crate only
//! parses what is on the device. It does not assume where the device is.
//!
//! # Scope
//!
//! - [`BlockDevice`]: sector reads and writes. [`RamDisk`] is the in-memory device.
//! - [`Volume::mount`]: parses the boot sector and classifies the volume as
//!   FAT12, FAT16 or FAT32 by its cluster count, as the Microsoft specification
//!   defines it. It rejects a FAT too small for the cluster count, and a FAT32
//!   volume that has fixed root entries.
//! - [`Volume::list_root`], [`Volume::read_file`] and the cluster-chain walk:
//!   read-only. Chains that loop or leave the data area are [`Error::BadChain`].
//!
//! File create and write are not written yet. They are follow-up work.

#![no_std]

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

/// Bytes in a sector, as the FAT boot sector stores it when valid.
pub const SECTOR_SIZE: usize = 512;

/// Why a device or volume could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A sector number is past the end of the device.
    OutOfRange { sector: u32 },
    /// The buffer length is not a whole number of sectors.
    BadBufferLength,
    /// The boot sector does not end with `0x55 0xAA`.
    BadSignature,
    /// A field of the boot sector is zero or inconsistent.
    BadBootSector(&'static str),
    /// A cluster chain loops, leaves the data area, or is shorter than the file.
    BadChain,
    /// The entry is a directory, not a file.
    IsDirectory,
}

/// Sector-addressed storage.
pub trait BlockDevice {
    /// Bytes per sector. Always [`SECTOR_SIZE`] for the devices in this crate.
    fn sector_size(&self) -> usize;
    /// Total sectors on the device.
    fn sector_count(&self) -> u32;
    /// Reads `buf.len() / sector_size()` sectors starting at `lba`.
    fn read(&self, lba: u32, buf: &mut [u8]) -> Result<(), Error>;
    /// Writes `data.len() / sector_size()` sectors starting at `lba`.
    fn write(&mut self, lba: u32, data: &[u8]) -> Result<(), Error>;
}

/// An in-memory device, for host tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RamDisk {
    data: Vec<u8>,
}

impl RamDisk {
    /// A zeroed device of `sectors` sectors.
    pub fn new(sectors: u32) -> Self {
        RamDisk {
            data: vec![0; sectors as usize * SECTOR_SIZE],
        }
    }

    /// A device holding `image`. Its length must be a whole number of sectors.
    pub fn from_image(image: Vec<u8>) -> Result<Self, Error> {
        if !image.len().is_multiple_of(SECTOR_SIZE) {
            return Err(Error::BadBufferLength);
        }
        Ok(RamDisk { data: image })
    }

    /// The raw bytes, for tests and inspection.
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    fn span(&self, lba: u32, len: usize) -> Result<core::ops::Range<usize>, Error> {
        if !len.is_multiple_of(SECTOR_SIZE) {
            return Err(Error::BadBufferLength);
        }
        let start = lba as usize * SECTOR_SIZE;
        let end = start
            .checked_add(len)
            .ok_or(Error::OutOfRange { sector: lba })?;
        if end > self.data.len() {
            return Err(Error::OutOfRange { sector: lba });
        }
        Ok(start..end)
    }
}

impl BlockDevice for RamDisk {
    fn sector_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn sector_count(&self) -> u32 {
        (self.data.len() / SECTOR_SIZE) as u32
    }

    fn read(&self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        let range = self.span(lba, buf.len())?;
        buf.copy_from_slice(&self.data[range]);
        Ok(())
    }

    fn write(&mut self, lba: u32, data: &[u8]) -> Result<(), Error> {
        let range = self.span(lba, data.len())?;
        self.data[range].copy_from_slice(data);
        Ok(())
    }
}

/// FAT variant, from the cluster count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatType {
    Fat12,
    Fat16,
    Fat32,
}

/// The fields of the boot sector this crate uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub fat_type: FatType,
    pub bytes_per_sector: u16,
    pub sectors_per_cluster: u8,
    pub reserved_sectors: u16,
    pub fat_count: u8,
    pub root_entries: u16,
    pub sectors_per_fat: u32,
    pub total_sectors: u32,
    /// First cluster of the root directory (FAT32 only; 2 otherwise).
    pub root_cluster: u32,
    pub data_clusters: u32,
}

impl Layout {
    /// First sector of the FAT area.
    pub fn fat_start(&self) -> u32 {
        u32::from(self.reserved_sectors)
    }

    /// First sector of the fixed root directory (FAT12 and FAT16). On FAT32
    /// the root is a cluster chain and this value is not used.
    pub fn root_dir_start(&self) -> u32 {
        self.fat_start() + u32::from(self.fat_count) * self.sectors_per_fat
    }

    /// Sectors used by the fixed root directory (zero on FAT32).
    pub fn root_dir_sectors(&self) -> u32 {
        let entry = 32u32;
        let bytes = u32::from(self.root_entries) * entry;
        bytes.div_ceil(u32::from(self.bytes_per_sector))
    }

    /// First sector of the data area, where cluster 2 starts.
    pub fn data_start(&self) -> u32 {
        self.root_dir_start() + self.root_dir_sectors()
    }
}

/// A mounted FAT volume: the parsed layout over a device.
#[derive(Debug)]
pub struct Volume<D: BlockDevice> {
    device: D,
    layout: Layout,
}

impl<D: BlockDevice> Volume<D> {
    /// Parses the boot sector of `device` and classifies the volume.
    pub fn mount(device: D) -> Result<Self, Error> {
        let mut boot = [0u8; SECTOR_SIZE];
        device.read(0, &mut boot)?;
        let layout = parse_boot_sector(&boot, device.sector_count())?;
        Ok(Volume { device, layout })
    }

    /// The parsed layout.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The underlying device.
    pub fn device(&self) -> &D {
        &self.device
    }
}

const ATTR_VOLUME: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_LONG_NAME: u8 = 0x0F;

/// One directory entry. `name` is the 8.3 name, as `NAME.EXT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub attr: u8,
    pub first_cluster: u32,
    pub size: u32,
}

impl DirEntry {
    /// True for a subdirectory.
    pub fn is_dir(&self) -> bool {
        self.attr & ATTR_DIRECTORY != 0
    }
}

impl<D: BlockDevice> Volume<D> {
    fn sector_buf(&self, lba: u32) -> Result<[u8; SECTOR_SIZE], Error> {
        let mut buf = [0u8; SECTOR_SIZE];
        self.device.read(lba, &mut buf)?;
        Ok(buf)
    }

    /// One byte of the first FAT, at byte offset `off` within the FAT. An
    /// offset past the end of the FAT is `BadChain`: the cluster is out of range.
    fn fat_byte(&self, off: u64) -> Result<u8, Error> {
        let bps = u64::from(self.layout.bytes_per_sector);
        let fat_bytes = u64::from(self.layout.sectors_per_fat) * bps;
        if off >= fat_bytes {
            return Err(Error::BadChain);
        }
        let sector = u64::from(self.layout.fat_start()) + off / bps;
        let sector = u32::try_from(sector).map_err(|_| Error::BadChain)?;
        let buf = self.sector_buf(sector)?;
        Ok(buf[(off % bps) as usize])
    }

    /// The FAT entry for `cluster`: the next cluster in its chain, or an
    /// end-of-chain value. Read from the first FAT copy. Offsets are computed
    /// in `u64`, so a large cluster number is an error, not an overflow.
    pub fn fat_entry(&self, cluster: u32) -> Result<u32, Error> {
        let c = u64::from(cluster);
        match self.layout.fat_type {
            FatType::Fat12 => {
                let off = c + c / 2;
                let v = u16::from_le_bytes([self.fat_byte(off)?, self.fat_byte(off + 1)?]);
                Ok(u32::from(if cluster & 1 == 1 {
                    v >> 4
                } else {
                    v & 0x0FFF
                }))
            }
            FatType::Fat16 => {
                let off = c * 2;
                Ok(u32::from(u16::from_le_bytes([
                    self.fat_byte(off)?,
                    self.fat_byte(off + 1)?,
                ])))
            }
            FatType::Fat32 => {
                let off = c * 4;
                let mut b = [0u8; 4];
                for (i, byte) in b.iter_mut().enumerate() {
                    *byte = self.fat_byte(off + i as u64)?;
                }
                Ok(u32::from_le_bytes(b) & 0x0FFF_FFFF)
            }
        }
    }

    fn is_end_of_chain(&self, value: u32) -> bool {
        match self.layout.fat_type {
            FatType::Fat12 => value >= 0xFF8,
            FatType::Fat16 => value >= 0xFFF8,
            FatType::Fat32 => value >= 0x0FFF_FFF8,
        }
    }

    /// The data clusters of the chain that starts at `first`, in order. A
    /// chain that loops, or that points outside the data area, is an error.
    pub fn chain(&self, first: u32) -> Result<Vec<u32>, Error> {
        let max = self.layout.data_clusters + 2;
        let mut out = Vec::new();
        let mut cluster = first;
        loop {
            if !(2..max).contains(&cluster) {
                return Err(Error::BadChain);
            }
            if out.len() as u32 >= self.layout.data_clusters {
                return Err(Error::BadChain);
            }
            out.push(cluster);
            let next = self.fat_entry(cluster)?;
            if self.is_end_of_chain(next) {
                return Ok(out);
            }
            cluster = next;
        }
    }

    fn cluster_lba(&self, cluster: u32) -> u32 {
        self.layout.data_start() + (cluster - 2) * u32::from(self.layout.sectors_per_cluster)
    }

    /// The bytes of `clusters`, concatenated.
    fn read_clusters(&self, clusters: &[u32]) -> Result<Vec<u8>, Error> {
        let spc = usize::from(self.layout.sectors_per_cluster);
        let per = spc * SECTOR_SIZE;
        let mut out = vec![0u8; clusters.len() * per];
        for (i, &cluster) in clusters.iter().enumerate() {
            self.device
                .read(self.cluster_lba(cluster), &mut out[i * per..(i + 1) * per])?;
        }
        Ok(out)
    }

    /// The entries of the root directory.
    pub fn list_root(&self) -> Result<Vec<DirEntry>, Error> {
        let bytes = match self.layout.fat_type {
            FatType::Fat32 => {
                let chain = self.chain(self.layout.root_cluster)?;
                self.read_clusters(&chain)?
            }
            _ => {
                let sectors = self.layout.root_dir_sectors() as usize;
                let mut buf = vec![0u8; sectors * SECTOR_SIZE];
                for i in 0..sectors {
                    self.device.read(
                        self.layout.root_dir_start() + i as u32,
                        &mut buf[i * SECTOR_SIZE..(i + 1) * SECTOR_SIZE],
                    )?;
                }
                buf
            }
        };
        Ok(parse_entries(&bytes))
    }

    /// The bytes of a file, cut to its recorded size.
    pub fn read_file(&self, entry: &DirEntry) -> Result<Vec<u8>, Error> {
        if entry.is_dir() {
            return Err(Error::IsDirectory);
        }
        if entry.size == 0 {
            return Ok(Vec::new());
        }
        let chain = self.chain(entry.first_cluster)?;
        let mut data = self.read_clusters(&chain)?;
        let size = entry.size as usize;
        if data.len() < size {
            return Err(Error::BadChain);
        }
        data.truncate(size);
        Ok(data)
    }
}

/// Parses 32-byte directory entries. Stops at the first entry that starts with
/// `0x00`; skips deleted entries, long-name entries and volume labels.
pub fn parse_entries(bytes: &[u8]) -> Vec<DirEntry> {
    let mut out = Vec::new();
    for entry in bytes.as_chunks::<32>().0.iter() {
        if entry[0] == 0x00 {
            break;
        }
        let attr = entry[11];
        if entry[0] == 0xE5 || attr == ATTR_LONG_NAME || attr & ATTR_VOLUME != 0 {
            continue;
        }
        let base = String::from_utf8_lossy(&entry[0..8]).trim_end().to_string();
        let ext = String::from_utf8_lossy(&entry[8..11])
            .trim_end()
            .to_string();
        let name = if ext.is_empty() {
            base
        } else {
            alloc::format!("{base}.{ext}")
        };
        let cluster = (u32::from(u16_at(entry, 20)) << 16) | u32::from(u16_at(entry, 26));
        out.push(DirEntry {
            name,
            attr,
            first_cluster: cluster,
            size: u32_at(entry, 28),
        });
    }
    out
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Parses and checks a boot sector. Follows the field offsets and the
/// cluster-count rule in the Microsoft FAT specification.
pub fn parse_boot_sector(boot: &[u8; SECTOR_SIZE], device_sectors: u32) -> Result<Layout, Error> {
    if boot[510] != 0x55 || boot[511] != 0xAA {
        return Err(Error::BadSignature);
    }
    let bytes_per_sector = u16_at(boot, 11);
    let sectors_per_cluster = boot[13];
    let reserved_sectors = u16_at(boot, 14);
    let fat_count = boot[16];
    let root_entries = u16_at(boot, 17);
    let total16 = u16_at(boot, 19);
    let sectors_per_fat16 = u16_at(boot, 22);
    let total32 = u32_at(boot, 32);
    let sectors_per_fat32 = u32_at(boot, 36);
    let root_cluster32 = u32_at(boot, 44);

    if bytes_per_sector as usize != SECTOR_SIZE {
        return Err(Error::BadBootSector("bytes per sector is not 512"));
    }
    if sectors_per_cluster == 0 || !sectors_per_cluster.is_power_of_two() {
        return Err(Error::BadBootSector(
            "sectors per cluster is not a power of two",
        ));
    }
    if reserved_sectors == 0 {
        return Err(Error::BadBootSector("no reserved sectors"));
    }
    if fat_count == 0 {
        return Err(Error::BadBootSector("no FAT copies"));
    }
    let total_sectors = if total16 != 0 {
        u32::from(total16)
    } else {
        total32
    };
    if total_sectors == 0 {
        return Err(Error::BadBootSector("no sector count"));
    }
    if total_sectors > device_sectors {
        return Err(Error::BadBootSector("volume is larger than the device"));
    }
    let sectors_per_fat = if sectors_per_fat16 != 0 {
        u32::from(sectors_per_fat16)
    } else {
        sectors_per_fat32
    };
    if sectors_per_fat == 0 {
        return Err(Error::BadBootSector("no sectors per FAT"));
    }

    let mut layout = Layout {
        fat_type: FatType::Fat12,
        bytes_per_sector,
        sectors_per_cluster,
        reserved_sectors,
        fat_count,
        root_entries,
        sectors_per_fat,
        total_sectors,
        root_cluster: 2,
        data_clusters: 0,
    };
    let root_sectors = layout.root_dir_sectors();
    // Overhead is computed in u64, so a bogus FAT size cannot overflow.
    let overhead = u64::from(reserved_sectors)
        + u64::from(fat_count) * u64::from(sectors_per_fat)
        + u64::from(root_sectors);
    let total = u64::from(total_sectors);
    if overhead >= total {
        return Err(Error::BadBootSector("no room for data clusters"));
    }
    let data_clusters = (total - overhead) / u64::from(sectors_per_cluster);
    let data_clusters =
        u32::try_from(data_clusters).map_err(|_| Error::BadBootSector("too many clusters"))?;
    layout.data_clusters = data_clusters;
    layout.fat_type = if data_clusters < 4085 {
        FatType::Fat12
    } else if data_clusters < 65525 {
        FatType::Fat16
    } else {
        FatType::Fat32
    };
    // The first FAT must hold an entry for every cluster: the two reserved
    // entries plus the data clusters.
    let bits: u64 = match layout.fat_type {
        FatType::Fat12 => 12,
        FatType::Fat16 => 16,
        FatType::Fat32 => 32,
    };
    let fat_bits = u64::from(sectors_per_fat) * u64::from(bytes_per_sector) * 8;
    if (u64::from(data_clusters) + 2) * bits > fat_bits {
        return Err(Error::BadBootSector("FAT too small for the cluster count"));
    }
    if layout.fat_type == FatType::Fat32 {
        if root_entries != 0 {
            return Err(Error::BadBootSector("FAT32 with fixed root entries"));
        }
        if root_cluster32 < 2 {
            return Err(Error::BadBootSector("FAT32 root cluster below 2"));
        }
        layout.root_cluster = root_cluster32;
    } else if root_entries == 0 {
        return Err(Error::BadBootSector("FAT12/16 with no root entries"));
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A FAT12 volume: 512-byte sectors, one sector per cluster, one reserved
    /// sector, two FATs of one sector, 16 root entries, `total` sectors. The
    /// data area is laid out but not filled.
    fn fat12_image(total: u16) -> Vec<u8> {
        let mut image = vec![0u8; total as usize * SECTOR_SIZE];
        let boot = &mut image[..SECTOR_SIZE];
        boot[11..13].copy_from_slice(&512u16.to_le_bytes()); // bytes per sector
        boot[13] = 1; // sectors per cluster
        boot[14..16].copy_from_slice(&1u16.to_le_bytes()); // reserved sectors
        boot[16] = 2; // FAT copies
        boot[17..19].copy_from_slice(&16u16.to_le_bytes()); // root entries
        boot[19..21].copy_from_slice(&total.to_le_bytes()); // total sectors (16-bit)
        boot[22..24].copy_from_slice(&1u16.to_le_bytes()); // sectors per FAT
        boot[510] = 0x55;
        boot[511] = 0xAA;
        image
    }

    #[test]
    fn small_volume_is_fat12() {
        let disk = RamDisk::from_image(fat12_image(64)).unwrap();
        let vol = Volume::mount(disk).unwrap();
        let l = vol.layout();
        assert_eq!(l.fat_type, FatType::Fat12);
        assert_eq!(l.fat_start(), 1);
        assert_eq!(l.root_dir_start(), 3);
        assert_eq!(l.root_dir_sectors(), 1);
        assert_eq!(l.data_start(), 4);
        assert_eq!(l.data_clusters, 60);
    }

    #[test]
    fn cluster_count_decides_the_type() {
        // 1 reserved + 2 FATs x 16 sectors + 1 root sector = 34 overhead sectors.
        // Sixteen sectors of FAT hold 16 x 512 x 8 / 12 entries for FAT12 and
        // 16 x 512 / 2 entries for FAT16, enough for either count checked here.
        let fat16_like = |data: u32| {
            let total = data + 34;
            let mut image = fat12_image(total as u16);
            image[22..24].copy_from_slice(&16u16.to_le_bytes());
            RamDisk::from_image(image).unwrap()
        };
        assert_eq!(
            Volume::mount(fat16_like(4084)).unwrap().layout().fat_type,
            FatType::Fat12
        );
        assert_eq!(
            Volume::mount(fat16_like(4085)).unwrap().layout().fat_type,
            FatType::Fat16
        );
    }

    #[test]
    fn bad_signature_is_rejected() {
        let mut image = fat12_image(64);
        image[511] = 0;
        let disk = RamDisk::from_image(image).unwrap();
        assert_eq!(Volume::mount(disk).unwrap_err(), Error::BadSignature);
    }

    #[test]
    fn zero_fields_are_rejected_not_panicked() {
        for (at, value) in [(11usize, 0u16), (14, 0), (19, 0)] {
            let mut image = fat12_image(64);
            image[at..at + 2].copy_from_slice(&value.to_le_bytes());
            let disk = RamDisk::from_image(image).unwrap();
            assert!(Volume::mount(disk).is_err(), "zero at {at} was accepted");
        }
        let mut image = fat12_image(64);
        image[13] = 3; // not a power of two
        assert!(Volume::mount(RamDisk::from_image(image).unwrap()).is_err());
    }

    #[test]
    fn volume_larger_than_the_device_is_rejected() {
        let mut image = fat12_image(64);
        image.truncate(32 * SECTOR_SIZE);
        let disk = RamDisk::from_image(image).unwrap();
        assert!(matches!(Volume::mount(disk), Err(Error::BadBootSector(_))));
    }

    #[test]
    fn ramdisk_reads_and_writes_whole_sectors() {
        let mut disk = RamDisk::new(4);
        assert_eq!(disk.sector_count(), 4);
        let data = [0xA5u8; SECTOR_SIZE];
        disk.write(2, &data).unwrap();
        let mut back = [0u8; SECTOR_SIZE];
        disk.read(2, &mut back).unwrap();
        assert_eq!(back, data);
        assert_eq!(
            disk.read(4, &mut back),
            Err(Error::OutOfRange { sector: 4 })
        );
        assert_eq!(disk.write(0, &[0u8; 100]), Err(Error::BadBufferLength));
    }
}
