//! What one verified request sees of one row (MEDULLA-IDENTITY-R944).
//!
//! The one answer for every way to read: the copy of a graph a request reads from
//! ([`GraphReadAuthority::filter_view`]) and a row read by its id take it from here. The row
//! rules, the source gate, the stewardship and the tenant say whether the caller sees the row
//! at all. The markings of the row are asked last and for every such row: a request that lacks
//! one of them sees that the row is there and which markings it lacks, and no content.

use std::collections::BTreeSet;

use medulla_graph_core::graph::{GraphCore, GraphView, StoredRow};
use medulla_graph_core::row_markings::{
    missing_markings, piece_of, withhold_marked_rows, Piece, Withheld,
};

use medulla_semantic_index::unreadable::at_present;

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

/// Whether the row `id` carries a marking that is not in `held`, or its content does not come and
/// nothing says which it carries.
pub(crate) fn lacks_marking(core: &GraphCore, id: &str, held: &BTreeSet<String>) -> bool {
    core.get_node_properties(id)
        .is_none_or(|blob| missing_markings(&blob, held).is_some())
}

impl GraphReadAuthority {
    /// The markings the request holds: one per `marking:<name>` scope of its verified token. A
    /// wildcard scope holds none, and neither the System role nor an administrator is exempt. A
    /// closed read holds none ([`GraphReadAuthority::closed`]).
    pub fn held_markings(&self) -> BTreeSet<String> {
        self.carrier()
            .filter(|_| !self.is_closed())
            .map(|carrier| medulla_graph_core::rls::markings_of_scopes(carrier.scopes()))
            .unwrap_or_default()
    }

    /// Whether `core` holds a row whose markings the request lacks, one kept for another agent, or
    /// a text piece that is no part
    /// of a current document.
    pub fn lacks_a_marking_of(&self, core: &GraphCore) -> bool {
        let held = self.held_markings();
        core.node_ids().iter().any(|id| {
            core.get_node_properties(id).is_none_or(|blob| {
                missing_markings(&blob, &held).is_some()
                    || !self.reader().sees_blob(&blob)
                    || piece_of(&blob).is_some_and(|piece| !is_piece_of_a_row(core, &piece))
            })
        })
    }

    /// What the request sees of the row `id` stored as `blob`. `core` is the complete graph; the
    /// rows that hold rights (tenant links, source groups, stewardships) are read from it only
    /// when this row asks for them.
    pub fn row_sight(&self, core: &GraphCore, id: &str, blob: &[u8]) -> RowSight {
        RowReads::new(core, self).sight(id, blob)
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

/// The rows one request reads by their ids. The rows that hold rights are read from the graph once,
/// with the first row that asks for them, and count for every later row of the same request.
/// It belongs to one request and is never kept in a session, a stream or a cache: a right taken
/// away would still count there.
pub struct RowReads<'a> {
    pub(crate) core: &'a GraphCore,
    pub(crate) authority: &'a GraphReadAuthority,
    rights: crate::rights_rows::Rights,
    /// The rights of now, for a request that reads an older image.
    present: std::cell::OnceCell<Box<RowReads<'a>>>,
}

impl<'a> RowReads<'a> {
    /// The rows of `core`, the complete graph, as `authority` reads them.
    pub fn new(core: &'a GraphCore, authority: &'a GraphReadAuthority) -> Self {
        Self {
            core,
            authority,
            rights: Default::default(),
            present: Default::default(),
        }
    }

    /// [`GraphReadAuthority::row_sight`].
    pub fn sight(&self, id: &str, blob: &[u8]) -> RowSight {
        let sight = self.sight_in_image(id, blob, None);
        if sight == RowSight::Hidden || !self.core.is_superseded() {
            return sight;
        }
        // The request goes on with the image it began with. A right somebody lost since then
        // counts all the same: the row is judged as it is now, and one that is gone as it was, by
        // the rights of now.
        let now = match at_present(|| self.core.stored_row(id)) {
            StoredRow::Absent if medulla_graph_core::rls::gives_rights(id, blob) => {
                return RowSight::Hidden
            }
            StoredRow::Absent => blob.to_vec(),
            StoredRow::Unreadable => return RowSight::Hidden,
            StoredRow::Row(row) => row,
        };
        let document =
            piece_of(&now).and_then(|piece| self.core.get_node_properties(piece.document_id()?));
        let reads = self
            .present
            .get_or_init(|| Box::new(Self::new(self.core, self.authority)));
        let now = at_present(|| reads.sight_in_image(id, &now, document.as_deref()));
        if now == RowSight::Full {
            sight
        } else {
            now
        }
    }

    /// [`Self::sight`] by one image. `gone` is the document of a text piece as an older image has
    /// it, for when this one has it no more.
    fn sight_in_image(&self, id: &str, blob: &[u8], gone: Option<&[u8]>) -> RowSight {
        let authority = self.authority;
        if let Some(piece) = piece_of(blob) {
            let open = piece.document_id().is_some_and(|document| {
                let row = self.core.get_node_properties(document);
                row.or_else(|| gone.map(<[u8]>::to_vec)).is_some_and(|row| {
                    piece.is_current(&row) && self.sight(document, &row) == RowSight::Full
                })
            });
            // As in the bulk filter, the tenant of the piece, whom it is kept for and its markings
            // still count.
            if !open || !self.tenant_admits(blob) || !authority.reader().sees_blob(blob) {
                return RowSight::Hidden;
            }
        } else if !authority.row_admitted(self.core, &self.rights, id, blob) {
            return RowSight::Hidden;
        }
        missing_markings(blob, &authority.held_markings()).map_or(RowSight::Full, RowSight::IdOnly)
    }

    fn tenant_admits(&self, blob: &[u8]) -> bool {
        #[cfg(feature = "security")]
        return self.authority.tenant_admits_blob(blob);
        #[cfg(not(feature = "security"))]
        {
            let _ = blob;
            true
        }
    }

    /// The content of the row `id` as the request reads it: the row, the notice that its content
    /// is withheld, or `None` as for an absent row.
    pub fn readable(&self, id: &str, blob: Vec<u8>) -> Option<Vec<u8>> {
        match self.sight(id, &blob) {
            RowSight::Full => Some(blob),
            RowSight::IdOnly(withheld) => Some(withheld.notice()),
            RowSight::Hidden => None,
        }
    }

    /// Whether the row `id` is there for the caller ([`GraphReadAuthority::row_exists`]).
    pub fn exists(&self, id: &str) -> bool {
        self.sight_of(id)
            .is_some_and(|sight| sight != RowSight::Hidden)
    }

    /// Whether a `System` identity reads the content of the row `id`: of every row but one whose
    /// markings it lacks and a text piece without a current document that it reads itself.
    pub(crate) fn engine_reads(&self, id: &str) -> bool {
        match self.core.stored_row(id) {
            StoredRow::Absent => true,
            StoredRow::Unreadable => false,
            StoredRow::Row(blob) => self.engine_reads_content(&blob),
        }
    }

    fn engine_reads_content(&self, blob: &[u8]) -> bool {
        let open = piece_of(blob).is_none_or(|piece| {
            piece.document_id().is_some_and(|document| {
                self.core
                    .get_node_properties(document)
                    .is_some_and(|row| piece.is_current(&row) && self.engine_reads_content(&row))
            })
        });
        open && missing_markings(blob, &self.authority.held_markings()).is_none()
            && self.authority.reader().sees_blob(blob)
    }

    /// What the caller sees of the row `id`; `None` when the graph has none. A row whose content
    /// does not come is hidden: nothing says who may read it.
    pub(crate) fn sight_of(&self, id: &str) -> Option<RowSight> {
        self.judged(id).map(|(sight, _)| sight)
    }

    /// [`Self::sight_of`], with the content it was judged by.
    pub(crate) fn judged(&self, id: &str) -> Option<(RowSight, Vec<u8>)> {
        match self.core.stored_row(id) {
            StoredRow::Absent => None,
            StoredRow::Unreadable => Some((RowSight::Hidden, Vec::new())),
            StoredRow::Row(blob) => Some((self.sight(id, &blob), blob)),
        }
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
