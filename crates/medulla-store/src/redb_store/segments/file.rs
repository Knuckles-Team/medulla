//! The rows of a store file that nobody writes: a bundle, or a shard while the engine is down.

use redb::{ReadOnlyTable, ReadTransaction, ReadableTable as _, TableDefinition, TableError};

use super::pack::Fault;
use super::tables::{Bytes, Name, Pages};
use super::*;

/// The three tables of the file, and the graph that is read.
struct FilePages {
    graph: String,
    blocks: ReadOnlyTable<(Name, u64), Bytes>,
    heads: ReadOnlyTable<(Name, u64), Bytes>,
    pieces: ReadOnlyTable<(Name, u64, u64), Bytes>,
}

impl Pages for FilePages {
    fn block(&self, id: u64) -> Result<Option<Vec<u8>>, Fault> {
        let found = self.blocks.get((self.graph.as_str(), id)).map_err(text)?;
        Ok(found.map(|sealed| sealed.value().to_vec()))
    }

    fn head(&self, part: u64) -> Result<Option<Vec<u8>>, Fault> {
        let found = self.heads.get((self.graph.as_str(), part)).map_err(text)?;
        Ok(found.map(|head| head.value().to_vec()))
    }

    fn pieces(
        &self,
        part: u64,
        mut show: impl FnMut(&[u8]) -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        let graph = self.graph.as_str();
        let found = self
            .pieces
            .range((graph, part, 0)..=(graph, part, u64::MAX));
        for piece in found.map_err(text)? {
            show(piece.map_err(text)?.1.value())?;
        }
        Ok(())
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// A table of the file. A file without it has no rows.
fn table<K: redb::Key + 'static>(
    read: &ReadTransaction,
    definition: TableDefinition<'static, K, Bytes>,
) -> Result<Option<ReadOnlyTable<K, Bytes>>, String> {
    match read.open_table(definition) {
        Ok(table) => Ok(Some(table)),
        Err(TableError::TableDoesNotExist(_)) => Ok(None),
        Err(error) => Err(text(error)),
    }
}

/// Show every node that `graph` has in the file, in the order of the ids.
pub fn each_node_of_file(
    read: &ReadTransaction,
    graph: &str,
    crypto: DurableCrypto<'_>,
    mut show: impl FnMut(&str, NodeContent) -> Result<(), String>,
) -> Result<(), String> {
    let tables = (
        table(read, GRAPH_BLOCKS)?,
        table(read, GRAPH_HEADS)?,
        table(read, GRAPH_PIECES)?,
    );
    let (Some(blocks), Some(heads), Some(pieces)) = tables else {
        return Ok(());
    };
    let pages = FilePages {
        graph: graph.to_owned(),
        blocks,
        heads,
        pieces,
    };
    let (cipher, opened) = (Cipher::of(crypto), Mutex::default());
    let tree = Tree {
        pages: &pages,
        cipher: &cipher,
        opened: &opened,
    };
    each_node(
        "",
        |from| next_nodes(&tree, graph, from, TOGETHER),
        |id, content| show(id, content).map(|()| true),
    )
}

/// The graphs that have rows in the file.
pub fn graphs_of_file(read: &ReadTransaction) -> Result<Vec<String>, String> {
    let Some(heads) = table(read, GRAPH_HEADS)? else {
        return Ok(Vec::new());
    };
    let mut graphs = Vec::new();
    let mut next = heads
        .first()
        .map_err(text)?
        .map(|(key, _)| key.value().0.to_owned());
    while let Some(graph) = next {
        let mut later = heads
            .range((format!("{graph}\0").as_str(), 0)..)
            .map_err(text)?;
        next = later
            .next()
            .transpose()
            .map_err(text)?
            .map(|(key, _)| key.value().0.to_owned());
        graphs.push(graph);
    }
    Ok(graphs)
}
