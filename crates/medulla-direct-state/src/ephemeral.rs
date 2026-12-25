//! Files with copies of rows that only the process that made them reads: the read projection of a
//! SQL statement and the intermediate results a query moves out of memory
//! (MEDULLA-DURABLE-KERNEL-R959).
//!
//! Such a file loses its name as soon as it is open, so nothing else can open it and its content
//! ends with the process, however that ends. It is made in a directory of the engine's own beside
//! the store. The moment between the making of a file and the loss of its name is covered at the
//! next start, by [`serve_from`].

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// The directory below the data directory. A backup passes over names that begin with a dot.
pub const EPHEMERAL_DIR: &str = ".ephemeral";

/// What the files of this kind are called in a general temporary directory, before the process id.
const NAMES_IN_THE_TEMPORARY_DIRECTORY: [&str; 5] = [
    "medulla-ephemeral-",
    "medulla_root_sql_tables_",
    "medulla_root_sql_overlay_",
    "medulla-plan-spill-",
    "medulla-query-sql-spill-",
];

static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Make the files of this process below `data_dir`, and remove what earlier processes left there
/// and in the general temporary directory. The caller holds the lock of `data_dir`, so no other
/// process uses it. Returns how many files were removed.
pub fn serve_from(data_dir: &Path) -> io::Result<usize> {
    let directory = data_dir.join(EPHEMERAL_DIR);
    make_private_directory(&directory)?;
    let mut removed = 0;
    for entry in std::fs::read_dir(&directory)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    removed += remove_left_in(&std::env::temp_dir(), &directory);
    // A second start in one process, as tests do, keeps the first directory.
    let _ = DIRECTORY.set(directory);
    Ok(removed)
}

/// A directory that only its owner enters. A link in its place is refused.
fn make_private_directory(directory: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(directory) {
        Ok(found) if !found.is_dir() => {
            return Err(io::Error::other(format!(
                "{} is no directory",
                directory.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => std::fs::create_dir(directory)?,
        Err(error) => return Err(error),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    crate::durable_directory::restrict_to_owner(directory, true)?;
    Ok(())
}

/// The process id in the name of a file of this kind, `None` for every other name.
#[cfg(target_os = "linux")]
fn process_of(name: &str) -> Option<u32> {
    let rest = NAMES_IN_THE_TEMPORARY_DIRECTORY
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))?;
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..digits].parse().ok()
}

/// Remove the files of this kind that ended processes of the same user left in `temporary`. Only
/// regular files, never a link. A file that is locked is open in a process that this one can not
/// see, for example in another container. A file with the id of this process is of an earlier one:
/// this process has made none yet, and in a container every start has the same id.
#[cfg(target_os = "linux")]
fn remove_left_in(temporary: &Path, own: &Path) -> usize {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let (Ok(entries), Ok(own)) = (std::fs::read_dir(temporary), std::fs::metadata(own)) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Some(process) = entry.file_name().to_str().and_then(process_of) else {
            continue;
        };
        if process != std::process::id() && Path::new(&format!("/proc/{process}")).exists() {
            continue;
        }
        let path = entry.path();
        let ours = std::fs::symlink_metadata(&path)
            .is_ok_and(|found| found.is_file() && found.uid() == own.uid());
        if !ours {
            continue;
        }
        let no_link = i32::try_from(rustix::fs::OFlags::NOFOLLOW.bits()).unwrap_or(0);
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(no_link)
            .open(&path)
        else {
            continue;
        };
        if file.try_lock().is_ok() && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Without a way to see whether a process has ended, nothing outside the own directory is removed.
#[cfg(not(target_os = "linux"))]
fn remove_left_in(_temporary: &Path, _own: &Path) -> usize {
    0
}

/// A path for a new file of this kind: below the data directory once [`serve_from`] named it, else
/// in the general temporary directory.
pub fn new_path(extension: &str) -> PathBuf {
    let number = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let name = format!(
        "medulla-ephemeral-{}-{number}.{extension}",
        std::process::id()
    );
    match DIRECTORY.get() {
        Some(directory) => directory.join(name),
        None => std::env::temp_dir().join(name),
    }
}

/// Make the file `path` for reading and writing. An existing entry is refused, and only the owner
/// may open the file.
pub fn make_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(windows)]
    if let Err(error) = crate::durable_directory::restrict_to_owner(path, false) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(file)
}

/// An open file without a name.
#[derive(Debug)]
pub struct UnnamedFile {
    file: File,
    /// The name, on a platform that keeps it while the file is open. It goes with this value.
    name: Option<PathBuf>,
}

impl UnnamedFile {
    /// A new, empty file.
    pub fn new(extension: &str) -> io::Result<Self> {
        let path = new_path(extension);
        make_private_file(&path).map(|file| Self::of(file, &path))
    }

    /// Take the name `path` from the open file `file`.
    pub fn of(file: File, path: &Path) -> Self {
        let name = std::fs::remove_file(path)
            .is_err()
            .then(|| path.to_path_buf());
        Self { file, name }
    }

    /// Write the whole content to `destination`, whatever else reads or writes the file.
    pub fn copy_to(&self, destination: &mut impl Write) -> io::Result<()> {
        let mut block = vec![0_u8; 1024 * 1024];
        let mut offset = 0;
        loop {
            let read = match self.read_at(&mut block, offset) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                read => read?,
            };
            if read == 0 {
                return Ok(());
            }
            destination.write_all(&block[..read])?;
            offset += read as u64;
        }
    }

    #[cfg(unix)]
    fn read_at(&self, block: &mut [u8], offset: u64) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(&self.file, block, offset)
    }

    #[cfg(windows)]
    fn read_at(&self, block: &mut [u8], offset: u64) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(&self.file, block, offset)
    }
}

impl Drop for UnnamedFile {
    fn drop(&mut self) {
        if let Some(name) = &self.name {
            let _ = std::fs::remove_file(name);
        }
    }
}

impl Read for UnnamedFile {
    fn read(&mut self, block: &mut [u8]) -> io::Result<usize> {
        self.file.read(block)
    }
}

impl Write for UnnamedFile {
    fn write(&mut self, block: &[u8]) -> io::Result<usize> {
        self.file.write(block)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for UnnamedFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_file_has_no_name_and_keeps_its_content() {
        use std::os::unix::fs::MetadataExt;
        let mut file = UnnamedFile::new("test").unwrap();
        assert!(file.name.is_none());
        let found = file.file.metadata().unwrap();
        assert_eq!((found.nlink(), found.mode() & 0o777), (0, 0o600));
        let content: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
        file.write_all(&content).unwrap();
        let mut copy = Vec::new();
        file.copy_to(&mut copy).unwrap();
        assert_eq!(copy, content);
        file.rewind().unwrap();
        let mut read = Vec::new();
        file.read_to_end(&mut read).unwrap();
        assert_eq!(read, content);
    }

    #[test]
    fn a_new_file_never_replaces_an_entry() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("taken");
        std::fs::write(&path, b"kept").unwrap();
        let refused = make_private_file(&path).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"kept");
    }

    #[cfg(unix)]
    #[test]
    fn the_directory_is_private_and_no_link() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().join(EPHEMERAL_DIR);
        make_private_directory(&directory).unwrap();
        make_private_directory(&directory).unwrap();
        let mode = std::fs::metadata(&directory).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(&directory, &link).unwrap();
        assert!(make_private_directory(&link).is_err());
    }

    /// Of the files in the temporary directory only the own ones of ended processes go.
    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_files_of_ended_processes_are_removed() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        // No process has an id above the largest one a kernel gives.
        let ended = u32::MAX;
        let own = std::process::id();
        let gone = [
            at(&format!("medulla_root_sql_tables_{ended}_17_0.redb")),
            at(&format!("medulla_root_sql_overlay_{ended}_3.redb")),
            at(&format!("medulla-plan-spill-{ended}-0.mp")),
            at(&format!("medulla-query-sql-spill-{ended}-0.arrow")),
            at(&format!("medulla-ephemeral-{own}-9.redb")),
        ];
        let open = at(&format!("medulla_root_sql_tables_{ended}_17_1.redb"));
        let target = at("target");
        let kept = [
            at("medulla_root_sql_tables_1_17_0.redb"),
            at(&format!("other-{ended}-0.redb")),
            at("medulla-plan-spill-.mp"),
            target.clone(),
            open.clone(),
        ];
        for path in gone.iter().chain(&kept) {
            std::fs::write(path, b"rows").unwrap();
        }
        let link = at(&format!("medulla-plan-spill-{ended}-1.mp"));
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let holder = File::open(&open).unwrap();
        holder.lock().unwrap();

        assert_eq!(remove_left_in(folder.path(), folder.path()), gone.len());
        assert!(gone.iter().all(|path| !path.exists()));
        assert!(kept.iter().all(|path| path.exists()));
        assert!(link.is_symlink());
    }
}
