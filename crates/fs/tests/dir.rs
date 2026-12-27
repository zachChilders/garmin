//! Directory listing and file reads over an in-memory FAT12 volume.
//! UNVERIFIED ON HARDWARE: these use a synthetic image, not the watch's flash.

use fs::{parse_entries, DirEntry, Error, RamDisk, Volume, SECTOR_SIZE};

/// A FAT12 image: one sector per cluster, one reserved sector, two FATs of
/// one sector each, 16 root entries. The root is at sector 3 and the data
/// area starts at sector 4.
fn blank(total: u16) -> Vec<u8> {
    let mut image = vec![0u8; total as usize * SECTOR_SIZE];
    image[11..13].copy_from_slice(&512u16.to_le_bytes());
    image[13] = 1;
    image[14..16].copy_from_slice(&1u16.to_le_bytes());
    image[16] = 2;
    image[17..19].copy_from_slice(&16u16.to_le_bytes());
    image[19..21].copy_from_slice(&total.to_le_bytes());
    image[22..24].copy_from_slice(&1u16.to_le_bytes());
    image[510] = 0x55;
    image[511] = 0xAA;
    image
}

/// Writes a root entry at index `i`.
fn root_entry(image: &mut [u8], i: usize, name: &[u8; 11], attr: u8, cluster: u16, size: u32) {
    let at = 3 * SECTOR_SIZE + 32 * i;
    image[at..at + 11].copy_from_slice(name);
    image[at + 11] = attr;
    image[at + 26..at + 28].copy_from_slice(&cluster.to_le_bytes());
    image[at + 28..at + 32].copy_from_slice(&size.to_le_bytes());
}

/// Marks cluster 2 as the end of its chain in the first FAT (FAT12 packing).
fn end_cluster_2(image: &mut [u8]) {
    let fat = SECTOR_SIZE;
    image[fat + 3] = 0xFF;
    image[fat + 4] = (image[fat + 4] & 0xF0) | 0x0F;
}

fn hello_image() -> Vec<u8> {
    let mut image = blank(64);
    root_entry(&mut image, 0, b"HELLO   TXT", 0x20, 2, 5);
    end_cluster_2(&mut image);
    image[4 * SECTOR_SIZE..4 * SECTOR_SIZE + 5].copy_from_slice(b"hello");
    image
}

#[test]
fn root_listing_finds_the_file() {
    let vol = Volume::mount(RamDisk::from_image(hello_image()).unwrap()).unwrap();
    let entries = vol.list_root().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "HELLO.TXT");
    assert_eq!(entries[0].first_cluster, 2);
    assert_eq!(entries[0].size, 5);
    assert!(!entries[0].is_dir());
}

#[test]
fn read_file_returns_the_recorded_bytes() {
    let vol = Volume::mount(RamDisk::from_image(hello_image()).unwrap()).unwrap();
    let entry = vol.list_root().unwrap().remove(0);
    assert_eq!(vol.read_file(&entry).unwrap(), b"hello");
}

#[test]
fn a_chain_that_loops_is_an_error() {
    let mut image = hello_image();
    // Point cluster 2 at itself: FAT12 value 2.
    image[SECTOR_SIZE + 3] = 0x02;
    image[SECTOR_SIZE + 4] &= 0xF0;
    let vol = Volume::mount(RamDisk::from_image(image).unwrap()).unwrap();
    let entry = DirEntry {
        name: "X".into(),
        attr: 0,
        first_cluster: 2,
        size: 5,
    };
    assert_eq!(vol.read_file(&entry), Err(Error::BadChain));
}

#[test]
fn a_size_past_the_chain_is_an_error() {
    let mut image = blank(64);
    root_entry(&mut image, 0, b"BIG     BIN", 0x20, 2, 4000);
    end_cluster_2(&mut image);
    let vol = Volume::mount(RamDisk::from_image(image).unwrap()).unwrap();
    let entry = vol.list_root().unwrap().remove(0);
    assert_eq!(vol.read_file(&entry), Err(Error::BadChain));
}

#[test]
fn directories_are_listed_but_not_read_as_files() {
    let mut image = blank(64);
    root_entry(&mut image, 0, b"SUBDIR     ", 0x10, 2, 0);
    end_cluster_2(&mut image);
    let vol = Volume::mount(RamDisk::from_image(image).unwrap()).unwrap();
    let entry = vol.list_root().unwrap().remove(0);
    assert!(entry.is_dir());
    assert_eq!(entry.name, "SUBDIR");
    assert_eq!(vol.read_file(&entry), Err(Error::IsDirectory));
}

#[test]
fn deleted_long_name_and_label_entries_are_skipped() {
    let mut bytes = vec![0u8; 4 * 32];
    bytes[0..11].copy_from_slice(b"GONE    TXT");
    bytes[0] = 0xE5; // deleted
    bytes[32] = 0x41; // a long-name sequence byte, not the end marker
    bytes[32 + 11] = 0x0F; // long-name piece
    bytes[64..75].copy_from_slice(b"LABEL      ");
    bytes[64 + 11] = 0x08; // volume label
    bytes[96..107].copy_from_slice(b"KEEP    BIN");
    bytes[96 + 11] = 0x20;
    let names: Vec<String> = parse_entries(&bytes).into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["KEEP.BIN"]);
}

#[test]
fn entries_after_the_end_marker_are_ignored() {
    let mut bytes = vec![0u8; 3 * 32];
    bytes[0..11].copy_from_slice(b"FIRST   TXT");
    bytes[11] = 0x20;
    // entry 1 stays zero: the end marker
    bytes[64..75].copy_from_slice(b"AFTER   TXT");
    bytes[64 + 11] = 0x20;
    let names: Vec<String> = parse_entries(&bytes).into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["FIRST.TXT"]);
}

#[test]
fn a_huge_fat_size_is_an_error_not_an_overflow() {
    let mut image = blank(64);
    image[22..24].copy_from_slice(&0u16.to_le_bytes());
    image[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Volume::mount(RamDisk::from_image(image).unwrap()).is_err());
}

#[test]
fn a_huge_cluster_number_is_an_error_not_an_overflow() {
    let vol = Volume::mount(RamDisk::from_image(hello_image()).unwrap()).unwrap();
    assert_eq!(vol.fat_entry(u32::MAX), Err(Error::BadChain));
    let entry = DirEntry {
        name: "HUGE".into(),
        attr: 0,
        first_cluster: u32::MAX,
        size: 5,
    };
    assert_eq!(vol.read_file(&entry), Err(Error::BadChain));
}

#[test]
fn a_fat_too_small_for_its_clusters_is_rejected() {
    // 4196 data clusters need far more FAT than one sector holds.
    let image = blank(4200);
    assert!(Volume::mount(RamDisk::from_image(image).unwrap()).is_err());
}

/// A FAT32 image: 70000 sectors, 600 sectors per FAT, root cluster 2.
fn fat32_image(root_entries: u16) -> Vec<u8> {
    let total: u32 = 70_000;
    let mut image = vec![0u8; total as usize * SECTOR_SIZE];
    image[11..13].copy_from_slice(&512u16.to_le_bytes());
    image[13] = 1;
    image[14..16].copy_from_slice(&32u16.to_le_bytes());
    image[16] = 2;
    image[17..19].copy_from_slice(&root_entries.to_le_bytes());
    image[19..21].copy_from_slice(&0u16.to_le_bytes());
    image[22..24].copy_from_slice(&0u16.to_le_bytes());
    image[32..36].copy_from_slice(&total.to_le_bytes());
    image[36..40].copy_from_slice(&600u32.to_le_bytes());
    image[44..48].copy_from_slice(&2u32.to_le_bytes());
    image[510] = 0x55;
    image[511] = 0xAA;
    image
}

#[test]
fn a_fat32_volume_mounts_with_no_fixed_root_entries() {
    let vol = Volume::mount(RamDisk::from_image(fat32_image(0)).unwrap()).unwrap();
    assert_eq!(vol.layout().fat_type, fs::FatType::Fat32);
    assert_eq!(vol.layout().root_cluster, 2);
}

#[test]
fn a_fat32_volume_with_fixed_root_entries_is_rejected() {
    let disk = RamDisk::from_image(fat32_image(16)).unwrap();
    assert!(Volume::mount(disk).is_err());
}
