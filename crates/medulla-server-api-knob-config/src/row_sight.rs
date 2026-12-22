//! What one verified request sees of one row (MEDULLA-IDENTITY-R944).
//!
//! The one answer for every way to read: the copy of a graph a request reads from
//! ([`GraphReadAuthority::filter_view`]) and a row read by its id take it from here. The row
//! rules, the source gate, the stewardship and the tenant say whether the caller sees the row
//! at all. The markings of the row are asked last and for every such row: a request that lacks
//! one of them sees that the row is there and which markings it lacks, and no content.

use std::collections::BTreeSet;

use medulla_graph_core::graph::{GraphCore, GraphView};
pub use medulla_graph_core::row_markings::{
    missing_markings, piece_of, relation_only, withheld_by_markings, withhold_marked_rows, Piece,
    Withheld,
};

use crate::carrier::GraphReadAuthority;

/// What a request sees of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowSight {
    /// The row with its content.
    Full,
    /// That the row is there, without its content.
    IdOnly(Withheld),
    /// Nothing: the row answers as one that does not exist.
    Hidden,
}

/// Whether `core` holds the version of the document the piece was cut from.
fn is_piece_of_a_row(core: &GraphCore, piece: &Piece) -> bool {
    piece
        .document_id()
        .and_then(|document| core.get_node_properties(document))
        .is_some_and(|row| piece.is_current(&row))
}

impl GraphReadAuthority {
    /// The markings the request holds: one per `marking:<name>` scope of its verified token. A
    /// wildcard scope holds none, and neither the System role nor an administrator is exempt.
    pub fn held_markings(&self) -> BTreeSet<String> {
        self.carrier()
            .map(|carrier| medulla_graph_core::rls::markings_of_scopes(carrier.scopes()))
            .unwrap_or_default()
    }

    /// Whether `core` holds a row whose markings the request lacks, or a text piece that is no part
    /// of a current document.
    pub fn lacks_a_marking_of(&self, core: &GraphCore) -> bool {
        let held = self.held_markings();
        core.node_ids().iter().any(|id| {
            core.get_node_properties(id).is_some_and(|blob| {
                missing_markings(&blob, &held).is_some()
                    || piece_of(&blob).is_some_and(|piece| !is_piece_of_a_row(core, &piece))
            })
        })
    }

    /// What the request sees of the row `id` stored as `blob`. `core` is the complete graph; the
    /// rows that hold rights (tenant links, source groups, stewardships) are read from it only
    /// when this row asks for them.
    pub fn row_sight(&self, core: &GraphCore, id: &str, blob: &[u8]) -> RowSight {
        if let Some(piece) = piece_of(blob) {
            let open = piece.document_id().is_some_and(|document| {
                core.get_node_properties(document).is_some_and(|row| {
                    piece.is_current(&row) && self.row_sight(core, document, &row) == RowSight::Full
                })
            });
            return if open {
                RowSight::Full
            } else {
                RowSight::Hidden
            };
        }
        if !self.row_admitted(core, id, blob) {
            return RowSight::Hidden;
        }
        missing_markings(blob, &self.held_markings()).map_or(RowSight::Full, RowSight::IdOnly)
    }

    /// The content of the row `id` as the request reads it: the row, the notice that its content
    /// is withheld, or `None` as for an absent row.
    pub fn readable_row(&self, core: &GraphCore, id: &str, blob: Vec<u8>) -> Option<Vec<u8>> {
        match self.row_sight(core, id, &blob) {
            RowSight::Full => Some(blob),
            RowSight::IdOnly(withheld) => Some(withheld.notice()),
            RowSight::Hidden => None,
        }
    }

    /// The millisecond from which time alone changes what a request sees of the row stored as
    /// `blob`; `None` when only a write or a changed right does. An answer that rests on the row
    /// is kept until then at most.
    pub fn sight_ends_at_ms(&self, blob: &[u8]) -> Option<u64> {
        medulla_graph_core::rls::source_access_ends_at_ms(
            blob,
            medulla_graph_core::rls::source_acl_stale_after_s(),
        )
    }

    /// Put the notice in place of the content of every row of `view` whose markings the request
    /// does not hold, and keep of its edges only what says how the two rows are related.
    pub(crate) fn withhold_marked_rows(&self, view: &mut GraphView) {
        withhold_marked_rows(view, &self.held_markings());
    }
}

/// Narrow `view` to what the request may see: by its verified authority, or, for a read without
/// one, by the row rules of `caller` and with no marking held. A forgotten authority withholds.
#[cfg(feature = "security")]
pub fn narrow_view(
    authority: Option<&GraphReadAuthority>,
    isolation: &medulla_isolation::isolation::IsolationLayer,
    caller: &str,
    view: &mut GraphView,
) {
    match authority {
        Some(authority) => authority.filter_view(view),
        None => isolation.filter_view(caller, view),
    }
}
