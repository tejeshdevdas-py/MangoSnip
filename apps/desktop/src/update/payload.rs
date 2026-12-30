const MAX_EXE: usize = 64 * 1024 * 1024;

pub(super) fn unpack(package: Vec<u8>) -> Result<Vec<u8>, String> {
    executable(package, std::env::consts::OS, std::env::consts::ARCH)
        .ok_or_else(|| "This update is invalid or incompatible with this computer.".into())
}

// Check the target even after verifying the release digest. An incorrectly
// packaged build can still match its checksum.
fn executable(package: Vec<u8>, os: &str, arch: &str) -> Option<Vec<u8>> {
    match (os, arch) {
        ("windows", "x86_64") => {
            if package.len() > MAX_EXE || !package.starts_with(b"MZ") {
                return None;
            }
            let offset = u32::from_le_bytes(package.get(60..64)?.try_into().ok()?) as usize;
            let pe = package.get(offset..)?.get(..26)?;
            let flags = u16::from_le_bytes([pe[22], pe[23]]);
            // Require a PE32+ x64 executable and reject DLLs.
            let valid = offset >= 64
                && pe.starts_with(b"PE\0\0\x64\x86")
                && flags & 0x2002 == 2
                && pe[24..26] == [0x0b, 0x02];
            valid.then_some(package)
        }
        #[cfg(any(unix, test))]
        ("linux", "x86_64") => {
            let elf = archive(&package)?;
            // Linux builds can be ordinary executables or PIE.
            let valid = elf.len() >= 64
                && elf.starts_with(b"\x7fELF\x02\x01\x01")
                && matches!(elf[16..20], [2 | 3, 0, 62, 0]);
            valid.then_some(elf)
        }
        #[cfg(any(unix, test))]
        ("macos", "aarch64") => {
            let macho = archive(&package)?;
            let valid = macho.len() >= 32
                && macho.starts_with(b"\xcf\xfa\xed\xfe\x0c\0\0\x01")
                && macho[12..16] == 2u32.to_le_bytes(); // MH_EXECUTE
            valid.then_some(macho)
        }
        _ => None,
    }
}

#[cfg(any(unix, test))]
fn archive(package: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;

    let mut gzip = flate2::bufread::GzDecoder::new(package);
    let bytes = {
        let mut tar = tar::Archive::new(&mut gzip);
        // Inspect the first raw header before processing any extension or path.
        let mut file = tar.entries().ok()?.raw(true).next()?.ok()?;
        if !file.header().entry_type().is_file()
            || file.path_bytes().as_ref() != b"mangosnip"
            || file.link_name_bytes().is_some()
            || file.header().mode().ok()? & 0o111 == 0
            || !(1..=MAX_EXE as u64).contains(&file.size())
        {
            return None;
        }
        let mut bytes = vec![0; file.size() as usize];
        file.read_exact(&mut bytes).ok()?;
        bytes
    };

    // Only zero padding and at least two tar end blocks may follow. Read
    // through the gzip checksum, bounding the padding as well as the file.
    const MAX_PADDING: usize = 64 * 1024;
    let mut padding = Vec::new();
    gzip.by_ref()
        .take(MAX_PADDING as u64 + 1)
        .read_to_end(&mut padding)
        .ok()?;
    let valid = (1024..=MAX_PADDING).contains(&padding.len())
        && (bytes.len() + padding.len()).is_multiple_of(512)
        && padding.iter().all(|&b| b == 0)
        && gzip.get_ref().is_empty();
    valid.then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use tar::{Builder, EntryType, Header};

    #[test]
    fn archive_limits_are_checked_before_reading_the_body() {
        for (size, mode) in [(MAX_EXE + 1, 0o755), (32, 0o644)] {
            let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
            let mut header = Header::new_ustar();
            header.set_path("mangosnip").unwrap();
            header.set_mode(mode);
            header.set_size(size as u64);
            header.set_cksum();
            tar.append(&header, &[0; 32][..]).unwrap();
            assert!(archive(&tar.into_inner().unwrap().finish().unwrap()).is_none());
        }
    }

    #[test]
    fn windows_requires_an_x64_executable() {
        let mut pe = vec![0; 512];
        pe[..2].copy_from_slice(b"MZ");
        pe[60] = 64;
        pe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        pe[86] = 2;
        pe[88..90].copy_from_slice(&[0x0b, 0x02]);
        let decode = |bytes| executable(bytes, "windows", "x86_64");
        assert_eq!(decode(pe.clone()), Some(pe.clone()));
        assert!(decode(pe[..80].to_vec()).is_none());
        pe[87] = 0x20;
        assert!(decode(pe.clone()).is_none());
        pe[87] = 0;
        pe[68] = 0;
        assert!(decode(pe.clone()).is_none());
        pe[60..64].fill(0xff);
        assert!(decode(pe).is_none());
    }

    fn package(bytes: &[u8], name: &[u8], kind: EntryType, copies: usize) -> Vec<u8> {
        let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let mut header = Header::new_ustar();
        header.as_mut_bytes()[..name.len()].copy_from_slice(name);
        header.set_entry_type(kind);
        header.set_size(bytes.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        for _ in 0..copies {
            tar.append(&header, bytes).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn unix_requires_the_matching_executable() {
        let mut elf = vec![0; 65];
        elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        elf[16..20].copy_from_slice(&[3, 0, 62, 0]);
        let mut mac = vec![0; 64];
        mac[..8].copy_from_slice(b"\xcf\xfa\xed\xfe\x0c\0\0\x01");
        mac[12] = 2;
        for (mut bytes, os, arch, cpu) in
            [(elf, "linux", "x86_64", 18), (mac, "macos", "aarch64", 4)]
        {
            let decode =
                |b: &[u8]| executable(package(b, b"mangosnip", EntryType::Regular, 1), os, arch);
            assert_eq!(decode(&bytes).unwrap(), bytes);
            bytes[cpu] = 0;
            assert!(decode(&bytes).is_none());
        }
    }

    #[test]
    fn rejects_other_paths_links_extra_entries_and_corruption() {
        for (name, kind, copies) in [
            ("../mangosnip", EntryType::Regular, 1),
            ("mangosnip-server", EntryType::Regular, 1),
            ("mangosnip", EntryType::Symlink, 1),
            ("mangosnip", EntryType::Link, 1),
            ("mangosnip", EntryType::Regular, 2),
        ] {
            assert!(archive(&package(b"test", name.as_bytes(), kind, copies)).is_none());
        }
        let mut valid = package(b"test", b"mangosnip", EntryType::Regular, 1);
        assert!(archive(&[valid.as_slice(), &valid].concat()).is_none());
        assert!(archive(&valid[..valid.len() - 1]).is_none());
        let crc = valid.len() - 8;
        valid[crc] ^= 1;
        assert!(archive(&valid).is_none());
    }
}
