# MEDULLA-SCM — Data model

Governing plan: [plan.md](plan.md). This file lists the records that the draft rows (R020) add.

## Records

- `DraftChangeset`: `crates/medulla-source-types/src/source_draft.rs` (planned, MEDULLA-SCM-R020.1). The record is closed. Each field is listed in the row.
- `Hunk`: one contiguous change of one file, with three context lines on each side. Its `id` is the SHA-256 of the canonical `{path, old_lines, new_lines, ordinal}`. It stays the same after a rebase.
- `HunkStatus`: `Proposed`, `Stale` or `Applied`. A hunk never moves back from `Applied`.
- Ontology class `:DraftChangeset` extends `bfo:0000031`. The edge `acceptedFrom` runs from a changeset commit to the draft it came from (MEDULLA-SCM-R020.2). The edge `holdsDraft` runs from a `Workspace` node to its draft (MEDULLA-SCM-R020.1). Both join the closed edge set of MEDULLA-SDLC-R040.1. The edge `holdsDraft` runs from a `Workspace` node to its draft (MEDULLA-SCM-R020.1). Both join the closed edge set of MEDULLA-SDLC-R040.1. The edge `holdsDraft` runs from a `Workspace` node to its draft (MEDULLA-SCM-R020.1). Both join the closed edge set of MEDULLA-SDLC-R040.1.

## State machine: draft

Owner: `DraftMachine::apply` in `crates/medulla-source-types/src/source_draft.rs` (MEDULLA-SCM-R020.1). Stored field: the draft node's `state`.

| From | Event | To |
|---|---|---|
| Open | HunksAccepted | Open |
| Open | LastHunkAccepted | Accepted |
| Open | RestStale | Stale |
| Open | AllHunksStale | Stale |
| Open | HunksDiscarded | Open |
| Open | LastHunkDiscarded | Discarded |
| Open | RestDiscarded | Accepted |
| Open | Discarded | Discarded |
| Open | Expired | Discarded |
| Stale | Rebased | Open |
| Stale | HunksDiscarded | Stale |
| Stale | LastHunkDiscarded | Discarded |
| Stale | RestDiscarded | Accepted |
| Stale | Discarded | Discarded |
| Stale | Expired | Discarded |

Initial: Open (set when `SubmitDraft` stores the node)
Terminal: Accepted, Discarded
Refusal: DRAFT_STATE_ILLEGAL
Illegal pairs: Open+Rebased, Stale+HunksAccepted, Stale+LastHunkAccepted, Stale+RestStale, Stale+AllHunksStale, Accepted+any event, Discarded+any event

`RestStale` fires when an accept leaves only Stale hunks. `AllHunksStale` fires when the refresh of `GetDraft` finds that no Proposed hunk merges any more. `Rebased` fires when the refresh applies at least one Stale hunk cleanly to a Stale draft; a refresh that only moves hunks of an Open draft fires no event. `LastHunkAccepted` and `RestDiscarded` fire when no Proposed or Stale hunk remains and at least one hunk is Applied. `LastHunkDiscarded` fires when none is Applied. A discarded hunk leaves the draft, so the editor shows it as rejected. `Expired` fires from `expire_drafts` after `draft_ttl_days`. `AcceptHunks` on a Stale draft refreshes first, so `Stale+HunksAccepted` never reaches the machine.
