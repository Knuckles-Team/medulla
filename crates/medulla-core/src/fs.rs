//! Secure create-new files used for private transient and durable records.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

pub use medulla_direct_state::ephemeral;

/// Create a new writable file without following an existing final path.
/// The new file is private from creation, before callers write data: mode 0600 on Unix, an
/// owner-only ACL on Windows.
pub fn create_private_new_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    // Windows has no creation mode: restrict the empty file to its owner before the caller
    // writes anything, and remove it if that cannot be done.
    #[cfg(windows)]
    if let Err(error) = medulla_direct_state::durable_directory::restrict_to_owner(path, false) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_file_is_private_and_cannot_replace_an_existing_entry() {
        let path = std::env::temp_dir().join(format!(
            "medulla-core-private-new-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file = create_private_new_file(&path).unwrap();
        assert_eq!(
            create_private_new_file(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        drop(file);
        std::fs::remove_file(path).unwrap();
    }
}
