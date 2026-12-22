//! The build identity of the running engine (MEDULLA-OBSERVE-R009.1).
//!
//! `build.rs` embeds the git SHA, the enabled feature list and the profile; the
//! version is [`crate::VERSION`]. The executable's build id is read once, when
//! [`BUILD_INFO`] is first used: the ELF GNU build-id note of the running
//! executable on Linux, and `None` on a target whose binary format is not read here.

use std::io::{Read, Seek, SeekFrom};
use std::sync::LazyLock;

/// Bytes of one note segment at most; the notes of an executable take a few hundred.
const NOTES_MAX: u64 = 1024 * 1024;

/// What a deployed engine says about the binary it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
    /// The engine release version.
    pub version: &'static str,
    /// The commit the binary was built from, or `unknown` outside a checkout.
    pub git_sha: &'static str,
    /// The executable's build id as lowercase hex, when the binary carries one.
    pub build_id: Option<String>,
    /// The cargo profile the binary was built with.
    pub profile: &'static str,
    /// The enabled cargo features, ascending.
    pub features: Vec<&'static str>,
}

/// The build identity, read once at first use.
pub static BUILD_INFO: LazyLock<BuildInfo> = LazyLock::new(BuildInfo::current);

impl BuildInfo {
    fn current() -> Self {
        let features = env!("MEDULLA_BUILD_FEATURES");
        Self {
            version: crate::VERSION,
            git_sha: env!("MEDULLA_BUILD_GIT_SHA"),
            build_id: std::fs::File::open("/proc/self/exe")
                .ok()
                .and_then(|mut image| elf_build_id(&mut image)),
            profile: env!("MEDULLA_BUILD_PROFILE"),
            features: features
                .split(',')
                .filter(|name| !name.is_empty())
                .collect(),
        }
    }
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// `len` bytes of `image` from `offset`.
fn read_at(image: &mut (impl Read + Seek), offset: u64, len: usize) -> Option<Vec<u8>> {
    image.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = vec![0; len];
    image.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// The GNU build id of a little-endian ELF64 image, as lowercase hex. Only the headers and the
/// notes are read: the image is as large as the engine, and this runs at every start.
///
/// Walks the program headers for `PT_NOTE` segments and takes the `NT_GNU_BUILD_ID` note
/// owned by `GNU`. Any structure that does not parse answers `None`.
pub fn elf_build_id(image: &mut (impl Read + Seek)) -> Option<String> {
    const HEADER_LEN: usize = 0x40;
    const PROGRAM_HEADER_LEN: usize = 0x38;
    const PT_NOTE: u32 = 4;
    const NT_GNU_BUILD_ID: u32 = 3;
    let head = read_at(image, 0, HEADER_LEN)?;
    if head.get(..4)? != b"\x7fELF" || *head.get(4)? != 2 || *head.get(5)? != 1 {
        return None;
    }
    let ph_offset = read_u64(&head, 0x20)?;
    let ph_size = u64::from(read_u16(&head, 0x36)?);
    let ph_count = u64::from(read_u16(&head, 0x38)?);
    for index in 0..ph_count {
        let at = ph_offset.checked_add(index.checked_mul(ph_size)?)?;
        let header = read_at(image, at, PROGRAM_HEADER_LEN)?;
        if read_u32(&header, 0)? != PT_NOTE {
            continue;
        }
        let size = read_u64(&header, 0x20)?;
        if size > NOTES_MAX {
            return None;
        }
        let notes = read_at(image, read_u64(&header, 0x08)?, usize::try_from(size).ok()?)?;
        let mut at = 0;
        while at + 12 <= notes.len() {
            let name_len = usize::try_from(read_u32(&notes, at)?).ok()?;
            let desc_len = usize::try_from(read_u32(&notes, at + 4)?).ok()?;
            let kind = read_u32(&notes, at + 8)?;
            let name_at = at + 12;
            let desc_at = name_at.checked_add(name_len.checked_add(3)? & !3)?;
            let next = desc_at.checked_add(desc_len.checked_add(3)? & !3)?;
            if kind == NT_GNU_BUILD_ID && notes.get(name_at..name_at + name_len)? == b"GNU\0" {
                let id = notes.get(desc_at..desc_at + desc_len)?;
                return Some(id.iter().map(|byte| format!("{byte:02x}")).collect());
            }
            at = next;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader that counts the bytes it hands out.
    struct Counted<R> {
        inner: R,
        bytes: usize,
    }

    impl<R: Read> Read for Counted<R> {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let read = self.inner.read(into)?;
            self.bytes += read;
            Ok(read)
        }
    }

    impl<R: Seek> Seek for Counted<R> {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(to)
        }
    }

    // spec: MEDULLA-OBSERVE-R009.1
    // Proves the build identity carries the version, the git SHA, the profile and an ascending
    // feature list.
    #[test]
    fn build_info_has_version_sha_and_features() {
        let info = &*BUILD_INFO;
        assert_eq!(info.version, crate::VERSION);
        assert!(!info.git_sha.is_empty());
        assert!(
            info.git_sha == "unknown" || info.git_sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "the sha is a commit or `unknown`: {}",
            info.git_sha
        );
        assert!(matches!(info.profile, "debug" | "release") || !info.profile.is_empty());
        assert!(
            info.features.windows(2).all(|pair| pair[0] < pair[1]),
            "features ascend"
        );
    }

    // spec: MEDULLA-OBSERVE-R009.1
    // Proves the executable's GNU build id is read from the note and a foreign image reads none.
    #[test]
    fn elf_build_id_reads_the_gnu_note_and_refuses_other_images() {
        // A minimal ELF64 header with one PT_NOTE program header and one build-id note.
        let note = {
            let mut note = Vec::new();
            note.extend(4_u32.to_le_bytes());
            note.extend(4_u32.to_le_bytes());
            note.extend(3_u32.to_le_bytes());
            note.extend(b"GNU\0");
            note.extend([0xde, 0xad, 0xbe, 0xef]);
            note
        };
        let mut image = vec![0_u8; 0x40 + 0x38];
        image[..4].copy_from_slice(b"\x7fELF");
        image[4] = 2;
        image[5] = 1;
        image[0x20..0x28].copy_from_slice(&0x40_u64.to_le_bytes());
        image[0x36..0x38].copy_from_slice(&0x38_u16.to_le_bytes());
        image[0x38..0x3a].copy_from_slice(&1_u16.to_le_bytes());
        let note_at = image.len() as u64;
        image[0x40..0x44].copy_from_slice(&4_u32.to_le_bytes());
        image[0x48..0x50].copy_from_slice(&note_at.to_le_bytes());
        image[0x60..0x68].copy_from_slice(&(note.len() as u64).to_le_bytes());
        image.extend(&note);
        let read = |image: &[u8]| elf_build_id(&mut std::io::Cursor::new(image));
        assert_eq!(read(&image).as_deref(), Some("deadbeef"));
        assert_eq!(read(b"MZ not an elf"), None);
        assert_eq!(read(&image[..0x30]), None);

        // The rest of the image is not read, however large it is.
        image.resize(8 * 1024 * 1024, 0);
        let mut counted = Counted {
            inner: std::io::Cursor::new(image),
            bytes: 0,
        };
        assert_eq!(elf_build_id(&mut counted).as_deref(), Some("deadbeef"));
        assert!(counted.bytes < 1024, "{} bytes read", counted.bytes);
    }
}
