//! The segments of a staged commit in one file, in order, each a length-prefixed frame
//! (MEDULLA-DURABLE-KERNEL-R879.3). They are read twice, for the digest and for the commit, and
//! are never in memory together.

use std::fs::File;
use std::io::{BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::PathBuf;

use medulla_kernel::graph_delta::StagedDeltaSource;

/// Create a file only the user of the server reads, in a directory of the same kind.
pub fn create_private(path: &std::path::Path) -> std::io::Result<File> {
    let mut directory = std::fs::DirBuilder::new();
    let mut file = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        directory.mode(0o700);
        file.mode(0o600);
    }
    if let Some(parent) = path.parent() {
        directory.recursive(true).create(parent)?;
    }
    file.write(true).create(true).truncate(true).open(path)
}

/// A file of segments; it is removed when this is dropped.
pub struct SegmentSpill {
    path: PathBuf,
    file: BufWriter<File>,
    bytes: u64,
}

impl SegmentSpill {
    /// Start an empty file at `path`.
    pub fn create(path: PathBuf) -> Result<Self, String> {
        let file = create_private(&path).map_err(|error| error.to_string())?;
        Ok(Self {
            path,
            file: BufWriter::new(file),
            bytes: 0,
        })
    }

    /// Append one segment.
    pub fn push(&mut self, segment: &[u8]) -> Result<(), String> {
        self.file
            .write_all(&(segment.len() as u64).to_le_bytes())
            .and_then(|()| self.file.write_all(segment))
            .map_err(|error| error.to_string())?;
        self.bytes += segment.len() as u64;
        Ok(())
    }

    /// Bytes of the segments held.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Make every segment readable.
    pub fn finish(&mut self) -> Result<(), String> {
        self.file.flush().map_err(|error| error.to_string())
    }

    /// Read the segments from the first one.
    pub fn open(&self) -> Result<SpillReader, String> {
        let file = File::open(&self.path).map_err(|error| error.to_string())?;
        Ok(SpillReader(BufReader::new(file)))
    }
}

impl Drop for SegmentSpill {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Reads the segments of a [`SegmentSpill`] one at a time.
pub struct SpillReader(BufReader<File>);

impl StagedDeltaSource for SpillReader {
    fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String> {
        let mut length = [0_u8; 8];
        match self.0.read_exact(&mut length) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error.to_string()),
        }
        let mut frame = vec![0_u8; u64::from_le_bytes(length) as usize];
        self.0
            .read_exact(&mut frame)
            .map_err(|error| error.to_string())?;
        Ok(Some(frame))
    }

    fn max_total_bytes(&self) -> u64 {
        u64::MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R747.6
    #[test]
    fn a_spill_reads_back_in_order_is_private_and_goes_when_it_is_dropped() {
        let directory =
            std::env::temp_dir().join(format!("medulla-segment-spill-{}", std::process::id()));
        let path = directory.join("staging/rows.spill");
        let mut spill = SegmentSpill::create(path.clone()).unwrap();
        for segment in [&b"one"[..], b"", b"three"] {
            spill.push(segment).unwrap();
        }
        spill.finish().unwrap();
        assert_eq!(spill.bytes(), 8);
        for _ in 0..2 {
            let mut reader = spill.open().unwrap();
            let mut read = Vec::new();
            while let Some(segment) = reader.next_segment().unwrap() {
                read.push(segment);
            }
            assert_eq!(read, [b"one".to_vec(), Vec::new(), b"three".to_vec()]);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &std::path::Path| path.metadata().unwrap().permissions().mode();
            assert_eq!(mode(&path) & 0o777, 0o600);
            assert_eq!(mode(path.parent().unwrap()) & 0o777, 0o700);
        }
        drop(spill);
        assert!(!path.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
