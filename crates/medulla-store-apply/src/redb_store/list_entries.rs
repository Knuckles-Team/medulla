//! The list entries of a graph while it opens (MEDULLA-DURABLE-KERNEL-R028.2.3): those of its
//! work items, control leases and gaps, and those of its open capacity leases.
//!
//! A graph that has rows and not all of their entries is not whole. It gets them before its first
//! row is served, one piece at a time. A piece is read in a snapshot and written by the owner
//! thread, so no write waits for a reading of the whole graph.

use super::*;
use medulla_resource_store::redb_store::capacity_lease::open_leases;
use medulla_store::redb_store::open_items::{self, Piece, PIECE_ROWS};
use medulla_store::redb_store::shard::{Shard, ShardWrite};
use medulla_store::redb_store::{DurableCrypto, NODES, WORK_ITEM_TRANSITIONS};

/// One piece of the entries a graph lacks.
pub enum EntryPiece {
    Items(Piece),
    CapacityLeases(Piece),
}

/// The next piece, read in a snapshot. `None` when the entries name every row, and for a graph
/// the store does not have.
pub fn survey(
    shard: &Shard,
    graph: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<EntryPiece>, String> {
    if super::dump::read_catalog_record(shard, graph)?.is_none() {
        return Ok(None);
    }
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let ledger = read.scoped_owner_table(WORK_ITEM_TRANSITIONS)?;
    let nodes = read.scoped_owner_table(NODES)?;
    if let Some(piece) = open_items::survey(&ledger, &nodes, graph, PIECE_ROWS, crypto)? {
        return Ok(Some(EntryPiece::Items(piece)));
    }
    let leases = open_leases::survey(&read, graph, PIECE_ROWS, crypto)?;
    Ok(leases.map(EntryPiece::CapacityLeases))
}

/// Write the entries of the rows a piece names, as the rows stand now.
pub fn apply(
    write: &ShardWrite<'_>,
    graph: &str,
    piece: &EntryPiece,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    match piece {
        EntryPiece::Items(piece) => {
            let rows = write.graph(graph)?;
            let mut ledger = rows.open_scoped_table(WORK_ITEM_TRANSITIONS)?;
            let nodes = rows.open_scoped_table(NODES)?;
            open_items::apply_piece(&mut ledger, graph, &nodes, piece, crypto)
        }
        EntryPiece::CapacityLeases(piece) => open_leases::apply_piece(write, graph, piece, crypto),
    }
}
