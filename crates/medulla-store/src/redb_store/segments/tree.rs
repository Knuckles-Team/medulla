//! One sorted map of a graph, in sealed blocks (MEDULLA-FEDERATED-QUERY-R768.7).
//!
//! A part is a run of neighbouring blocks. A write leaves one sealed piece at every part it
//! touches, a read merges the pieces with the blocks, and the write that brings a part to its
//! bound folds the pieces of that part into its blocks, in its own transaction. So no write pays
//! for more than one part, and nothing waits for work behind it. The first keys of blocks and
//! parts stand in sealed directories; a key of a table is a number and shows nothing of a row.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use medulla_kernel::lock_recovery::LockRecovery as _;

use super::pack::{damaged, each, put_number, seek, take_number, Fault, Pack};
use super::tables::{Pages, PagesMut};
use super::Cipher;

/// What a write changes: a new value for a key, or its end.
pub(super) type Changes = BTreeMap<Vec<u8>, Option<Vec<u8>>>;

/// The most bytes a block is cut to; one may grow to twice as many before it is.
const BLOCK_BYTES: usize = 4 << 10;
/// As [`BLOCK_BYTES`] for the rows themselves, which are read one by one.
const ROW_BLOCK_BYTES: usize = 16 << 10;
/// From here on a write folds a part it touches, the fullest one; at twice as many it has to.
const PIECES: u32 = 32;
const PIECE_BYTES: u32 = 32 << 10;
/// The most blocks of a part, and the most entries of a directory above the parts.
const FAN_OUT: usize = 128;
/// The opened blocks one reader or writer keeps at most.
const OPENED_BYTES: usize = 4 << 20;

type Directory = Vec<(Vec<u8>, u64)>;

impl Opened {
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Where the tree begins.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Root {
    node: u64,
    /// The directories between the root and a part; without one the root is the only part.
    above: u64,
    next: u64,
}

/// The pieces that wait at a part.
#[derive(Clone, Copy, Default)]
struct Waiting {
    pieces: u32,
    bytes: u32,
    next: u64,
}

/// The way to the part that holds a key.
struct Route {
    /// The directories from the root down.
    path: Vec<u64>,
    part: u64,
    /// The first key of the next part.
    until: Option<Vec<u8>>,
}

/// The blocks and pieces one reader or one open write has opened.
#[derive(Default)]
pub(super) struct Opened {
    /// Where the tree begins, once it was asked for; `Some(None)` for a graph without a row.
    root: Option<Option<Root>>,
    bytes: usize,
    blocks: HashMap<u64, Arc<Vec<u8>>>,
    pieces: HashMap<u64, Arc<Pieces>>,
}

/// After so many keys the pieces of a part are brought into one order, which costs about as much
/// as to look for these keys in each piece.
const KEYS_ONE_BY_ONE: u32 = 16;

/// The opened pieces of a part, the oldest first.
#[derive(Default)]
struct Pieces {
    each: Vec<Vec<u8>>,
    asked: AtomicU32,
    merged: OnceLock<Changes>,
}

impl Pieces {
    /// What the pieces say of `key`: nothing, its end, or its value.
    fn get(&self, key: &[u8]) -> Result<Option<Option<Vec<u8>>>, Fault> {
        if self.merged.get().is_some() || self.asked.fetch_add(1, Relaxed) >= KEYS_ONE_BY_ONE {
            return Ok(self.merged()?.get(key).cloned());
        }
        for piece in self.each.iter().rev() {
            if let Some((change, true)) = seek(piece, key)?.found {
                return Ok(Some(change_of(change)?.map(<[u8]>::to_vec)));
            }
        }
        Ok(None)
    }

    /// The pieces as one change.
    fn merged(&self) -> Result<&Changes, Fault> {
        if let Some(merged) = self.merged.get() {
            return Ok(merged);
        }
        let mut merged = Changes::new();
        for piece in &self.each {
            each(piece, |(key, change)| {
                merged.insert(key.to_vec(), change_of(change)?.map(<[u8]>::to_vec));
                Ok(true)
            })?;
        }
        Ok(self.merged.get_or_init(|| merged))
    }
}

/// The new value in an entry of a piece, or `None` for the end of its key.
fn change_of(stored: &[u8]) -> Result<Option<&[u8]>, Fault> {
    match stored.split_first() {
        Some((1, value)) => Ok(Some(value)),
        Some((0, [])) => Ok(None),
        _ => Err(damaged()),
    }
}

pub(super) struct Tree<'t, P> {
    pub(super) pages: P,
    pub(super) cipher: &'t Cipher,
    pub(super) opened: &'t Mutex<Opened>,
}

impl<P: Pages> Tree<'_, P> {
    fn root(&self) -> Result<Option<Root>, Fault> {
        if let Some(root) = self.opened.lock_recovering("opened blocks").root {
            return Ok(root);
        }
        let root = match self.pages.head(0)? {
            Some(stored) => {
                let mut bytes = &stored[..];
                let (node, above) = (take_number(&mut bytes)?, take_number(&mut bytes)?);
                let next = take_number(&mut bytes)?;
                Some(Root { node, above, next })
            }
            None => None,
        };
        self.opened.lock_recovering("opened blocks").root = Some(root);
        Ok(root)
    }

    fn waiting(&self, part: u64) -> Result<Waiting, Fault> {
        let Some(stored) = self.pages.head(part)? else {
            return Ok(Waiting::default());
        };
        let mut bytes = &stored[..];
        let mut small = || u32::try_from(take_number(&mut bytes)?).map_err(|_| damaged());
        let (pieces, held) = (small()?, small()?);
        Ok(Waiting {
            pieces,
            bytes: held,
            next: take_number(&mut bytes)?,
        })
    }

    fn block(&self, id: u64) -> Result<Arc<Vec<u8>>, Fault> {
        if let Some(block) = self.opened.lock_recovering("opened blocks").blocks.get(&id) {
            return Ok(Arc::clone(block));
        }
        let stored = self.pages.block(id)?.ok_or_else(damaged)?;
        let block = Arc::new(self.cipher.open(&stored)?);
        let mut opened = self.opened.lock_recovering("opened blocks");
        opened.bytes += block.len();
        if opened.bytes > OPENED_BYTES {
            let root = opened.root;
            *opened = Opened::default();
            opened.root = root;
            opened.bytes = block.len();
        }
        opened.blocks.insert(id, Arc::clone(&block));
        Ok(block)
    }

    fn pieces(&self, part: u64) -> Result<Arc<Pieces>, Fault> {
        let opened = self.opened.lock_recovering("opened blocks");
        if let Some(pieces) = opened.pieces.get(&part) {
            return Ok(Arc::clone(pieces));
        }
        drop(opened);
        let mut pieces = Pieces::default();
        self.pages.pieces(part, |stored| {
            pieces.each.push(self.cipher.open(stored)?);
            Ok(())
        })?;
        let pieces = Arc::new(pieces);
        let mut opened = self.opened.lock_recovering("opened blocks");
        opened.bytes += pieces.each.iter().map(Vec::len).sum::<usize>();
        opened.pieces.insert(part, Arc::clone(&pieces));
        Ok(pieces)
    }

    fn directory(&self, id: u64) -> Result<Directory, Fault> {
        let mut directory = Directory::new();
        each(&*self.block(id)?, |(first, mut child)| {
            directory.push((first.to_vec(), take_number(&mut child)?));
            Ok(true)
        })?;
        Ok(directory)
    }

    /// The child that holds `key`, and the first key of the one after it.
    fn child(&self, id: u64, key: &[u8]) -> Result<(Option<u64>, Option<Vec<u8>>), Fault> {
        let block = self.block(id)?;
        let mut sought = seek(&block, key)?;
        if sought.found.is_none() {
            // The first child holds the keys below its first one too.
            let Some(first) = sought.next else {
                return Ok((None, None));
            };
            sought = seek(&block, &first)?;
        }
        let child = sought.found.map(|(mut child, _)| take_number(&mut child));
        Ok((child.transpose()?, sought.next))
    }

    fn route(&self, root: Root, key: &[u8]) -> Result<Route, Fault> {
        let mut route = Route {
            path: Vec::new(),
            part: root.node,
            until: None,
        };
        for _ in 0..root.above {
            let (child, until) = self.child(route.part, key)?;
            route.path.push(route.part);
            route.part = child.ok_or_else(damaged)?;
            route.until = until.or(route.until);
        }
        Ok(route)
    }

    pub(super) fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Fault> {
        let Some(root) = self.root()? else {
            return Ok(None);
        };
        let part = self.route(root, key)?.part;
        if let Some(value) = self.pieces(part)?.get(key)? {
            return Ok(value);
        }
        let (Some(block), _) = self.child(part, key)? else {
            return Ok(None);
        };
        let block = self.block(block)?;
        let found = seek(&block, key)?.found;
        Ok(found
            .filter(|(_, whole)| *whole)
            .map(|(value, _)| value.to_vec()))
    }

    /// Show the entries from `from` up to `until` in the order of their keys, `over` before what is
    /// stored, until `show` answers `false`.
    pub(super) fn scan(
        &self,
        from: &[u8],
        until: &[u8],
        over: &Changes,
        show: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<(), Fault> {
        let mut at = from.to_vec();
        let root = self.root()?;
        while at.as_slice() < until {
            let route = root.map(|root| self.route(root, &at)).transpose()?;
            let part = route.as_ref().map(|route| route.part);
            let end = route.and_then(|route| route.until);
            let end = end.filter(|end| end.as_slice() < until);
            let end = end.unwrap_or_else(|| until.to_vec());
            if !self.scan_part(part, &at, &end, over, show)? {
                return Ok(());
            }
            at = end;
        }
        Ok(())
    }

    fn scan_part(
        &self,
        part: Option<u64>,
        from: &[u8],
        until: &[u8],
        over: &Changes,
        show: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<bool, Fault> {
        type Bounds<'b> = (std::ops::Bound<&'b [u8]>, std::ops::Bound<&'b [u8]>);
        use std::ops::Bound::{Excluded, Included};
        let bounds: Bounds<'_> = (Included(from), Excluded(until));
        let pieces = part.map(|part| self.pieces(part)).transpose()?;
        let mut changed: BTreeMap<&[u8], Option<&[u8]>> = BTreeMap::new();
        let pieces = pieces.as_ref().map(|pieces| pieces.merged()).transpose()?;
        let layers = pieces.into_iter().chain([over]);
        for layer in layers {
            let entries = layer.range::<[u8], _>(bounds);
            changed.extend(entries.map(|(key, value)| (key.as_slice(), value.as_deref())));
        }
        let mut changed = changed.into_iter().peekable();
        let mut merge = |key: Option<&[u8]>, stored: &[u8]| -> Result<bool, Fault> {
            while let Some((new, value)) = changed.next_if(|(new, _)| key.is_none_or(|k| *new < k))
            {
                if let Some(value) = value {
                    if !show(new, value)? {
                        return Ok(false);
                    }
                }
            }
            let Some(key) = key else { return Ok(true) };
            match changed.next_if(|(new, _)| *new == key) {
                Some((_, None)) => Ok(true),
                Some((_, Some(value))) => show(key, value),
                None => show(key, stored),
            }
        };
        let first = part.map(|part| self.child(part, from)).transpose()?;
        let (mut block, mut next) = first.unwrap_or_default();
        while let Some(id) = block.take() {
            let mut stopped = false;
            each(&*self.block(id)?, |(key, value)| {
                if key < from {
                    return Ok(true);
                }
                if key >= until {
                    return Ok(false);
                }
                stopped = !merge(Some(key), value)?;
                Ok(!stopped)
            })?;
            if stopped {
                return Ok(false);
            }
            if let (Some(part), Some(first)) = (part, next.filter(|first| first.as_slice() < until))
            {
                (block, next) = self.child(part, &first)?;
            } else {
                break;
            }
        }
        merge(None, &[])
    }
}

impl<P: PagesMut> Tree<'_, P> {
    /// Store a change. An `erased` one reaches the blocks at once: no piece and no block keeps
    /// what it takes away.
    pub(super) fn write(&mut self, changes: Changes, erased: bool) -> Result<(), Fault> {
        let mut root = match self.root()? {
            Some(root) => root,
            None if changes.is_empty() => return Ok(()),
            None => self.begin()?,
        };
        let mut left = changes;
        let mut fullest: Option<(u32, Vec<u8>)> = None;
        while let Some(first) = left.keys().next().cloned() {
            let route = self.route(root, &first)?;
            let rest = route.until.as_ref().map(|until| left.split_off(until));
            let here = std::mem::replace(&mut left, rest.unwrap_or_default());
            let mut piece = Pack::default();
            let mut value = Vec::new();
            for (key, change) in &here {
                value.clear();
                value.push(u8::from(change.is_some()));
                value.extend_from_slice(change.as_deref().unwrap_or_default());
                piece.add(key, &value);
            }
            let mut waiting = self.waiting(route.part)?;
            let bytes = u32::try_from(piece.len()).unwrap_or(u32::MAX);
            waiting.pieces += 1;
            waiting.bytes = waiting.bytes.saturating_add(bytes);
            if erased || waiting.pieces > 2 * PIECES || waiting.bytes > 2 * PIECE_BYTES {
                let ended = here.iter().filter(|(_, value)| erased && value.is_none());
                let ended: BTreeSet<Vec<u8>> = ended.map(|(key, _)| key.clone()).collect();
                let path = route.path.clone();
                let part = route.part;
                self.fold(&mut root, route, here)?;
                self.forget_first_keys(path, part, &ended)?;
                continue;
            }
            let piece = self.cipher.seal(&piece.into_bytes());
            self.pages.put_piece(route.part, waiting.next, &piece)?;
            waiting.next += 1;
            self.put_waiting(route.part, waiting)?;
            self.forget_pieces(route.part);
            let full = waiting.pieces >= PIECES || waiting.bytes >= PIECE_BYTES;
            if full
                && fullest
                    .as_ref()
                    .is_none_or(|(most, _)| *most < waiting.bytes)
            {
                fullest = Some((waiting.bytes, first));
            }
        }
        if let Some((_, key)) = fullest {
            let route = self.route(root, &key)?;
            self.fold(&mut root, route, Changes::new())?;
        }
        self.put_root(root)
    }

    /// Fold every part that has pieces, so that no replaced value is left in one.
    pub(super) fn fold_all(&mut self) -> Result<(), Fault> {
        let Some(mut root) = self.root()? else {
            return Ok(());
        };
        let mut at = Some(Vec::new());
        while let Some(key) = at {
            let route = self.route(root, &key)?;
            at = route.until.clone();
            if self.waiting(route.part)?.pieces > 0 {
                self.fold(&mut root, route, Changes::new())?;
            }
        }
        self.put_root(root)
    }

    fn begin(&mut self) -> Result<Root, Fault> {
        let root = Root {
            node: 1,
            above: 0,
            next: 2,
        };
        self.put_directory(root.node, &Directory::new())?;
        Ok(root)
    }

    /// Bring the pieces of a part and `changes` into its blocks.
    fn fold(&mut self, root: &mut Root, route: Route, changes: Changes) -> Result<(), Fault> {
        let mut all = self.pieces(route.part)?.merged()?.clone();
        all.extend(changes);
        let before = self.directory(route.part)?;
        let mut after = Directory::with_capacity(before.len() + 1);
        for (at, (first, block)) in before.iter().enumerate() {
            let next = before.get(at + 1).map(|(next, _)| next);
            let rest = next.map(|next| all.split_off(next)).unwrap_or_default();
            let here = std::mem::replace(&mut all, rest);
            if here.is_empty() {
                after.push((first.clone(), *block));
                continue;
            }
            let block = (first.clone(), *block);
            self.merge_block(root, Some(block), here, &mut after)?;
        }
        if before.is_empty() {
            self.merge_block(root, None, all, &mut after)?;
        }
        self.pages.drop_pieces(route.part)?;
        self.forget_pieces(route.part);
        let waiting = Waiting::default();
        self.put_waiting(route.part, waiting)?;
        self.put_split(root, route.path, route.part, after)
    }

    /// Write one block with `changes`, or the blocks it is cut into, or none.
    fn merge_block(
        &mut self,
        root: &mut Root,
        old: Option<(Vec<u8>, u64)>,
        changes: Changes,
        after: &mut Directory,
    ) -> Result<(), Fault> {
        let mut entries: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
        if let Some((_, block)) = &old {
            each(&*self.block(*block)?, |(key, value)| {
                if !changes.contains_key(key) {
                    entries.insert(key.to_vec(), value.to_vec());
                }
                Ok(true)
            })?;
        }
        for (key, value) in changes {
            if let Some(value) = value {
                entries.insert(key, value);
            }
        }
        let size = |(key, value): (&Vec<u8>, &Vec<u8>)| key.len().min(12) + value.len() + 3;
        let whole: usize = entries.iter().map(size).sum();
        let limit = |key: &[u8]| match key.first() {
            Some(&super::keys::ROW) => ROW_BLOCK_BYTES,
            _ => BLOCK_BYTES,
        };
        let cut = entries
            .keys()
            .next()
            .is_some_and(|key| whole > 2 * limit(key));
        let mut kept = old;
        let mut pack = Pack::default();
        let mut first: Option<Vec<u8>> = None;
        let mut full = Vec::new();
        for (key, value) in &entries {
            if cut
                && first
                    .as_ref()
                    .is_some_and(|first| pack.len() >= limit(first))
            {
                let done = std::mem::take(&mut pack);
                full.push((first.take().unwrap_or_default(), done.into_bytes()));
            }
            first.get_or_insert_with(|| key.clone());
            pack.add(key, value);
        }
        if let Some(first) = first {
            full.push((first, pack.into_bytes()));
        }
        for (first, bytes) in full {
            let id = kept.take().map(|(_, id)| id);
            let id = id.unwrap_or_else(|| root.take_number());
            self.put_block(id, bytes)?;
            after.push((first, id));
        }
        if let Some((_, id)) = kept {
            self.pages.drop_block(id)?;
            self.forget_block(id);
        }
        Ok(())
    }

    /// Write a directory, or the ones it is cut into, which the directory above then names.
    fn put_split(
        &mut self,
        root: &mut Root,
        mut path: Vec<u64>,
        id: u64,
        entries: Directory,
    ) -> Result<(), Fault> {
        if entries.len() <= FAN_OUT {
            return self.put_directory(id, &entries);
        }
        let mut more = Directory::new();
        for (at, piece) in entries.chunks(FAN_OUT / 2).enumerate() {
            let id = if at == 0 { id } else { root.take_number() };
            self.put_directory(id, piece)?;
            if at > 0 {
                more.push((piece[0].0.clone(), id));
            }
        }
        let Some(above) = path.pop() else {
            more.insert(0, (Vec::new(), id));
            let top = root.take_number();
            root.node = top;
            root.above += 1;
            return self.put_split(root, path, top, more);
        };
        let mut entries = self.directory(above)?;
        let at = entries.partition_point(|(first, _)| *first <= more[0].0);
        entries.splice(at..at, more);
        self.put_split(root, path, above, entries)
    }

    /// Take erased keys out of the directories above a part, where a part may begin with one.
    fn forget_first_keys(
        &mut self,
        path: Vec<u64>,
        part: u64,
        erased: &BTreeSet<Vec<u8>>,
    ) -> Result<(), Fault> {
        let mut below = part;
        for above in path.into_iter().rev() {
            let mut first = self
                .directory(below)?
                .first()
                .map(|(first, _)| first.clone());
            let mut entries = self.directory(above)?;
            let at = entries.iter().position(|(_, child)| *child == below);
            below = above;
            let Some(at) = at.filter(|at| erased.contains(&entries[*at].0)) else {
                continue;
            };
            first = first.or_else(|| entries.get(at + 1).map(|(next, _)| next.clone()));
            match first {
                Some(first) => entries[at].0 = first,
                // The last one, and nothing is in it: its keys go to the one before.
                None if at > 0 => drop(entries.remove(at)),
                None => entries[at].0.clear(),
            }
            self.put_directory(above, &entries)?;
        }
        Ok(())
    }

    fn put_directory(&mut self, id: u64, entries: &[(Vec<u8>, u64)]) -> Result<(), Fault> {
        let mut pack = Pack::default();
        let mut child = Vec::new();
        for (first, id) in entries {
            child.clear();
            put_number(&mut child, *id);
            pack.add(first, &child);
        }
        self.put_block(id, pack.into_bytes())
    }

    fn put_block(&mut self, id: u64, bytes: Vec<u8>) -> Result<(), Fault> {
        let sealed = self.cipher.seal(&bytes);
        self.forget_block(id);
        self.pages.put_block(id, &sealed)
    }

    fn put_waiting(&mut self, part: u64, waiting: Waiting) -> Result<(), Fault> {
        let mut head = Vec::with_capacity(12);
        put_number(&mut head, waiting.pieces.into());
        put_number(&mut head, waiting.bytes.into());
        put_number(&mut head, waiting.next);
        self.pages.put_head(part, &head)
    }

    fn put_root(&mut self, root: Root) -> Result<(), Fault> {
        let mut opened = self.opened.lock_recovering("opened blocks");
        if opened.root.replace(Some(root)) == Some(Some(root)) {
            return Ok(());
        }
        drop(opened);
        let mut head = Vec::with_capacity(12);
        for number in [root.node, root.above, root.next] {
            put_number(&mut head, number);
        }
        self.pages.put_head(0, &head)
    }

    fn forget_block(&mut self, id: u64) {
        let mut opened = self.opened.lock_recovering("opened blocks");
        opened.blocks.remove(&id);
    }

    fn forget_pieces(&mut self, part: u64) {
        let mut opened = self.opened.lock_recovering("opened blocks");
        opened.pieces.remove(&part);
    }
}

impl Root {
    fn take_number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }
}
