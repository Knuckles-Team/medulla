# MEDULLA-SCM — Data model

Governing plan: [plan.md](plan.md). This file lists the records that the draft rows (R020) add.

## Records

- `DraftChangeset`: `crates/medulla-source-types/src/source_draft.rs` (planned, MEDULLA-SCM-R020.1). The record is closed. Each field is listed in the row.
- `Hunk`: one contiguous change of one file, with three context lines on each side. Its `id` is the SHA-256 of the canonical `{path, old_lines, new_lines, ordinal}`. It stays the same after a rebase.
- `HunkStatus`: `Proposed`, `Stale` or `Applied`. A hunk never moves back from `Applied`.
- Ontology class `:DraftChangeset` extends `bfo:0000031`. The edge `acceptedFrom` runs from a changeset commit to the draft it came from (MEDULLA-SCM-R020.2).

## State machine: draft

Owner: `DraftMachine::apply` in `crates/medulla-source-types/src/source_draft.rs` (MEDULLA-SCM-R020.1). Stored field: the draft node's `state`.

| From | Event | To |
|---|---|---|
| Open | HunksAccepted | Open |
| Open | LastHunkAccepted | Accepted |
| Open | RestStale | Stale |
| Open | HunksDiscarded | Open |
| Open | Discarded | Discarded |
| Open | Expired | Discarded |
| Open | AllHunksStale | Stale |
| Stale | Rebased | Open |
| Stale | Discarded | Discarded |
| Stale | Expired | Discarded |

Initial: Open (set when `SubmitDraft` stores the node)
Terminal: Accepted, Discarded
Refusal: DRAFT_STATE_ILLEGAL
Illegal pairs: Open+Rebased, Stale+HunksAccepted, Stale+LastHunkAccepted, Stale+RestStale, Stale+HunksDiscarded, Stale+AllHunksStale, Accepted+any event, Discarded+any event

`RestStale` fires when an accept leaves only Stale hunks. `Rebased` fires when a rebase applies at least one Stale hunk cleanly. A draft whose last hunk is discarded and none was applied becomes Discarded. A draft whose last hunk is applied becomes Accepted.
