//! Sorted entries in one byte string. A key is stored as the length it shares with the key before
//! it and the rest, so entries of 13 bytes take 4 to 6.

use crate::redb_store::unreadable::UnsealFailure;

/// One entry of a pack.
pub(super) type Entry<'p> = (&'p [u8], &'p [u8]);

/// Write a number in 7-bit groups, the lowest first.
pub(super) fn put_number(out: &mut Vec<u8>, mut number: u64) {
    while number > 127 {
        out.push(number as u8 | 128);
        number >>= 7;
    }
    out.push(number as u8);
}

/// Take a number written by [`put_number`] from the front of `bytes`.
#[inline]
pub(super) fn take_number(bytes: &mut &[u8]) -> Result<u64, Fault> {
    if let Some((&first @ 0..=127, rest)) = bytes.split_first() {
        *bytes = rest;
        return Ok(u64::from(first));
    }
    let mut number = 0u64;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first().ok_or_else(damaged)?;
        *bytes = rest;
        number |= u64::from(first & 127) << shift;
        if *first < 128 {
            return Ok(number);
        }
    }
    Err(damaged())
}

/// Take `length` bytes from the front of `bytes`.
pub(super) fn take_bytes<'b>(bytes: &mut &'b [u8], length: u64) -> Result<&'b [u8], Fault> {
    let length = usize::try_from(length).map_err(|_| damaged())?;
    if length > bytes.len() {
        return Err(damaged());
    }
    let (taken, rest) = bytes.split_at(length);
    *bytes = rest;
    Ok(taken)
}

/// Why the stored rows could not be read.
#[derive(Debug)]
pub enum Fault {
    /// A block can not be opened.
    Unopened(UnsealFailure),
    Other(String),
}

impl From<String> for Fault {
    fn from(error: String) -> Self {
        Self::Other(error)
    }
}

impl From<Fault> for String {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Unopened(cause) => format!("{} ({})", unreadable(), cause.message()),
            Fault::Other(error) => error,
        }
    }
}

fn unreadable() -> String {
    let code = medulla_types_contract::contract::ServerErrorCode::StoredRowUnreadable.as_str();
    format!("{code}: a stored block of a graph can not be read")
}

pub(super) fn damaged() -> Fault {
    Fault::Unopened(UnsealFailure::Damaged)
}

/// Entries are added in the order of their keys.
#[derive(Default)]
pub(super) struct Pack {
    last: Vec<u8>,
    bytes: Vec<u8>,
}

impl Pack {
    pub(super) fn add(&mut self, key: &[u8], value: &[u8]) {
        let same = self.last.iter().zip(key).take_while(|(a, b)| a == b);
        let shared = same.count();
        put_number(&mut self.bytes, shared as u64);
        put_number(&mut self.bytes, (key.len() - shared) as u64);
        self.bytes.extend_from_slice(&key[shared..]);
        put_number(&mut self.bytes, value.len() as u64);
        self.bytes.extend_from_slice(value);
        self.last.truncate(shared);
        self.last.extend_from_slice(&key[shared..]);
    }

    pub(super) fn len(&self) -> usize {
        self.bytes.len()
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Show the entries of a pack in order until `show` answers `false`; answers whether it did not.
pub(super) fn each(
    mut bytes: &[u8],
    mut show: impl FnMut(Entry<'_>) -> Result<bool, Fault>,
) -> Result<bool, Fault> {
    let mut key = Vec::with_capacity(64);
    while !bytes.is_empty() {
        let shared = usize::try_from(take_number(&mut bytes)?).map_err(|_| damaged())?;
        if shared > key.len() {
            return Err(damaged());
        }
        let rest = take_number(&mut bytes)?;
        key.truncate(shared);
        key.extend_from_slice(take_bytes(&mut bytes, rest)?);
        let length = take_number(&mut bytes)?;
        let value = take_bytes(&mut bytes, length)?;
        if !show((&key, value))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Where a key stands in a pack.
pub(super) struct Sought<'p> {
    /// The value of the last entry whose key is not above the one looked for, and whether it is
    /// the entry of that very key.
    pub(super) found: Option<(&'p [u8], bool)>,
    /// The key of the entry after it.
    pub(super) next: Option<Vec<u8>>,
}

/// Look for `wanted` in a pack. Only the bytes in which a key can differ from it are compared, and
/// no key is put together on the way.
pub(super) fn seek<'p>(mut bytes: &'p [u8], wanted: &[u8]) -> Result<Sought<'p>, Fault> {
    let mut found = None;
    // How many bytes the entry before this one has in common with `wanted`; it is not above it.
    let mut same = 0;
    while !bytes.is_empty() {
        let shared = usize::try_from(take_number(&mut bytes)?).map_err(|_| damaged())?;
        let rest = take_number(&mut bytes)?;
        let rest = take_bytes(&mut bytes, rest)?;
        let length = take_number(&mut bytes)?;
        let value = take_bytes(&mut bytes, length)?;
        // An entry that shares more with the one before it is below `wanted` where that is.
        let above = if shared > same {
            if found.is_none() {
                return Err(damaged());
            }
            false
        } else if shared < same {
            true
        } else {
            let open = &wanted[same..];
            let equal = rest.iter().zip(open).take_while(|(a, b)| a == b).count();
            same += equal;
            rest.get(equal) > open.get(equal)
        };
        if above {
            let next = [&wanted[..shared], rest].concat();
            return Ok(Sought {
                found,
                next: Some(next),
            });
        }
        let whole = shared + rest.len() == wanted.len() && same == wanted.len();
        found = Some((value, whole));
    }
    Ok(Sought { found, next: None })
}
