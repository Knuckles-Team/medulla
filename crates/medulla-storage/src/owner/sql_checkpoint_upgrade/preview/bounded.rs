//! Cap all native preview I/O, including allocator recovery and Drop writes.

use super::*;

#[derive(Debug)]
pub struct BoundedPreviewBackend {
    pub inner: FileBackend,
    pub reservation: File,
    maximum: u64,
    pub poison: Arc<AtomicBool>,
}

impl BoundedPreviewBackend {
    pub fn new(
        inner: FileBackend,
        reservation: File,
        maximum: u64,
        poison: Arc<AtomicBool>,
    ) -> Self {
        Self {
            inner,
            reservation,
            maximum,
            poison,
        }
    }

    pub fn record<T>(&self, result: io::Result<T>) -> io::Result<T> {
        if result.is_err() {
            self.poison.store(true, Ordering::Release);
        }
        result
    }

    fn check_end(&self, offset: u64, count: u64) -> io::Result<()> {
        let valid = !self.poison.load(Ordering::Acquire)
            && offset
                .checked_add(count)
                .is_some_and(|end| end <= self.maximum);
        self.record(if valid {
            Ok(())
        } else {
            Err(io::Error::other(
                "SQL checkpoint preview I/O exceeds its budget or is poisoned",
            ))
        })
    }
}

impl StorageBackend for BoundedPreviewBackend {
    fn len(&self) -> io::Result<u64> {
        let size = self.record(self.inner.len())?;
        self.check_end(0, size)?;
        Ok(size)
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        self.check_end(offset, out.len() as u64)?;
        self.record(self.inner.read(offset, out))
    }

    fn set_len(&self, size: u64) -> io::Result<()> {
        self.check_end(0, size)?;
        let old = self.len()?;
        self.record(self.inner.set_len(size))?;
        if size < old {
            self.record(reserve(&self.reservation, self.maximum))?;
        }
        Ok(())
    }

    fn sync_data(&self) -> io::Result<()> {
        self.record(self.inner.sync_data())
    }

    fn write(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.check_end(offset, data.len() as u64)?;
        self.record(self.inner.write(offset, data))
    }

    fn close(&self) -> io::Result<()> {
        self.record(self.inner.close())
    }
}
