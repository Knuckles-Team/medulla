//! The three tables of the stored form. Their keys hold the name of the graph and numbers.

use medulla_storage::{ScopedOwnerTable, ScopedOwnerTableMut};

use super::pack::Fault;

/// Where the tree finds its blocks.
pub(super) trait Pages {
    fn block(&self, id: u64) -> Result<Option<Vec<u8>>, Fault>;
    fn head(&self, part: u64) -> Result<Option<Vec<u8>>, Fault>;
    /// Show the pieces of a part, the oldest first.
    fn pieces(&self, part: u64, show: impl FnMut(&[u8]) -> Result<(), Fault>) -> Result<(), Fault>;
}

/// Where the tree puts its blocks.
pub(super) trait PagesMut: Pages {
    fn put_block(&mut self, id: u64, sealed: &[u8]) -> Result<(), Fault>;
    fn drop_block(&mut self, id: u64) -> Result<(), Fault>;
    fn put_head(&mut self, part: u64, head: &[u8]) -> Result<(), Fault>;
    fn put_piece(&mut self, part: u64, number: u64, sealed: &[u8]) -> Result<(), Fault>;
    fn drop_pieces(&mut self, part: u64) -> Result<(), Fault>;
}

impl<P: Pages> Pages for &P {
    fn block(&self, id: u64) -> Result<Option<Vec<u8>>, Fault> {
        P::block(self, id)
    }

    fn head(&self, part: u64) -> Result<Option<Vec<u8>>, Fault> {
        P::head(self, part)
    }

    fn pieces(&self, part: u64, show: impl FnMut(&[u8]) -> Result<(), Fault>) -> Result<(), Fault> {
        P::pieces(self, part, show)
    }
}

impl<P: Pages> Pages for &mut P {
    fn block(&self, id: u64) -> Result<Option<Vec<u8>>, Fault> {
        P::block(self, id)
    }

    fn head(&self, part: u64) -> Result<Option<Vec<u8>>, Fault> {
        P::head(self, part)
    }

    fn pieces(&self, part: u64, show: impl FnMut(&[u8]) -> Result<(), Fault>) -> Result<(), Fault> {
        P::pieces(self, part, show)
    }
}

pub(super) type Bytes = &'static [u8];
pub(super) type Name = &'static str;

/// The tables of one graph as one read transaction sees them.
pub(super) struct ReadPages {
    pub(super) blocks: ScopedOwnerTable<(Name, u64), Bytes>,
    pub(super) heads: ScopedOwnerTable<(Name, u64), Bytes>,
    pub(super) pieces: ScopedOwnerTable<(Name, u64, u64), Bytes>,
}

/// The tables of one graph inside a write transaction.
pub(super) struct WritePages<'w> {
    pub(super) blocks: ScopedOwnerTableMut<'w, (Name, u64), Bytes>,
    pub(super) heads: ScopedOwnerTableMut<'w, (Name, u64), Bytes>,
    pub(super) pieces: ScopedOwnerTableMut<'w, (Name, u64, u64), Bytes>,
}

macro_rules! read_pages {
    ($($pages:ty),*) => { $(
        impl Pages for $pages {
            fn block(&self, id: u64) -> Result<Option<Vec<u8>>, Fault> {
                let found = self.blocks.get((self.blocks.scope_key(), id))?;
                Ok(found.map(|sealed| sealed.value().to_vec()))
            }

            fn head(&self, part: u64) -> Result<Option<Vec<u8>>, Fault> {
                let found = self.heads.get((self.heads.scope_key(), part))?;
                Ok(found.map(|head| head.value().to_vec()))
            }

            fn pieces(
                &self,
                part: u64,
                mut show: impl FnMut(&[u8]) -> Result<(), Fault>,
            ) -> Result<(), Fault> {
                let graph = self.pieces.scope_key();
                let found = self.pieces.range_inclusive((graph, part, 0), (graph, part, u64::MAX))?;
                for piece in found {
                    let (_, sealed) = piece.map_err(|error| error.to_string())?;
                    show(sealed.value())?;
                }
                Ok(())
            }
        }
    )* };
}

read_pages!(ReadPages, WritePages<'_>);

impl WritePages<'_> {
    /// Remove everything the graph has in the three tables.
    pub(super) fn clear(&mut self) -> Result<(), Fault> {
        let graph = self.blocks.scope_key().to_string();
        let graph = graph.as_str();
        for table in [&mut self.blocks, &mut self.heads] {
            let mut numbers = Vec::new();
            for row in table.range_inclusive((graph, 0), (graph, u64::MAX))? {
                numbers.push(row.map_err(|error| error.to_string())?.0.value().1);
            }
            for number in numbers {
                table.remove((graph, number))?;
            }
        }
        let mut parts = Vec::new();
        let all = self
            .pieces
            .range_inclusive((graph, 0, 0), (graph, u64::MAX, u64::MAX))?;
        for row in all {
            let (key, _) = row.map_err(|error| error.to_string())?;
            parts.push((key.value().1, key.value().2));
        }
        for (part, number) in parts {
            self.pieces.remove((graph, part, number))?;
        }
        Ok(())
    }
}

impl PagesMut for &mut WritePages<'_> {
    fn put_block(&mut self, id: u64, sealed: &[u8]) -> Result<(), Fault> {
        let graph = self.blocks.scope_key().to_string();
        self.blocks.insert((graph.as_str(), id), sealed)?;
        Ok(())
    }

    fn drop_block(&mut self, id: u64) -> Result<(), Fault> {
        let graph = self.blocks.scope_key().to_string();
        self.blocks.remove((graph.as_str(), id))?;
        Ok(())
    }

    fn put_head(&mut self, part: u64, head: &[u8]) -> Result<(), Fault> {
        let graph = self.heads.scope_key().to_string();
        self.heads.insert((graph.as_str(), part), head)?;
        Ok(())
    }

    fn put_piece(&mut self, part: u64, number: u64, sealed: &[u8]) -> Result<(), Fault> {
        let graph = self.pieces.scope_key().to_string();
        self.pieces.insert((graph.as_str(), part, number), sealed)?;
        Ok(())
    }

    fn drop_pieces(&mut self, part: u64) -> Result<(), Fault> {
        let graph = self.pieces.scope_key().to_string();
        let graph = graph.as_str();
        let mut numbers = Vec::new();
        for piece in self
            .pieces
            .range_inclusive((graph, part, 0), (graph, part, u64::MAX))?
        {
            let (key, _) = piece.map_err(|error| error.to_string())?;
            numbers.push(key.value().2);
        }
        for number in numbers {
            self.pieces.remove((graph, part, number))?;
        }
        Ok(())
    }
}
