# Seam: draft changesets for the editor review view

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-SCM-R020
Provider: medulla MEDULLA-SCM-R020.1
Provider: medulla MEDULLA-SCM-R020.2
Provider: medulla MEDULLA-SCM-R020.3
Provider: medulla MEDULLA-SCM-R020.4
Provider: medulla MEDULLA-SCM-R020.5
Consumer: arbora ARBORA-OPS-R944.1
Consumer: arbora ARBORA-OPS-R944.8
Consumer: arbora-ide IDE-EDITOR-R003.1
Consumer: arbora-ide IDE-EDITOR-R003.2

The editor reaches these methods only through the served `workspace.changeset.*` operations of arbora. It never calls the engine itself.

## Wire shape

| Direction | Method | Request | Answer |
|---|---|---|---|
| arbora to medulla | `SubmitDraft` | `{repo, branch, workspace_id?, base_rev, message, reason, spec_rows, files[{path, op, base_blob, proposed_blob, mode}], run_trace_id?}` | `DraftChangeset` |
| arbora to medulla | `GetDraft` | `{draft_id}` | `DraftChangeset` and `withheld` count; Stale hunks are refreshed first |
| arbora to medulla | `ListDrafts` | `{workspace_id?, repo?, states?, limit, cursor?}` | `{drafts[{id, repo, branch, workspace_id, state, hunk_counts, message, created_at}], next_cursor?}` for the caller only |
| arbora to medulla | `DiscardDraft` | `{draft_id, hunk_ids?}` | `DraftChangeset` |
| arbora to medulla | `AcceptHunks` | `{draft_id, hunk_ids, message}` | `{changeset: SubmitChangesetReceipt, draft: DraftChangeset}` |
| arbora to medulla | `PreviewImpact` | `{draft_id, hunk_ids?}` or `{repo, branch, base_rev, paths[{path, op}]}` | `{callers, tests, spec_rows, gates, truncated, withheld, unknown_hunks}` |
| arbora to medulla | `RunDraftGates` | `{draft_id, hunk_ids?}` | `{verdicts: [GateVerdictRecord], withheld}`, the records of MEDULLA-SCM-R008 with the draft id in `changeset` |
| arbora to medulla | `ReadTree` | the request of MEDULLA-SCM-R004 plus `draft_id?` | entries with `draft` and `stale` flags |

The tenant and the principal come from the verified claims and are never request fields. A draft is visible to its `author_principal` only. The draft `state` is one of `Open`, `Accepted`, `Discarded` and `Stale`. A hunk `status` is one of `Proposed`, `Stale` and `Applied`. File bytes travel through the blob methods of MEDULLA-SCM-R001, never in these requests.

## Serde conventions

- Every request and answer struct carries `#[serde(deny_unknown_fields)]`; optional request fields use `#[serde(default)]`; enums use `rename_all = "snake_case"`, so `DraftState` is `open|accepted|discarded|stale`, `HunkStatus` is `proposed|stale|applied` and `PathOp` is `add|modify|delete` (`rename` is refused as `CHANGESET_INVALID`).
- Params travel as `{"request": {...}}`; the idempotency key is the request-envelope key, never a request field. `SubmitDraft` is content-addressed: its `id` is the SHA-256 of the canonical record, so a repeat returns the stored draft. A replay of `AcceptHunks` under the same envelope key returns the stored changeset.
- `id`, `base_rev`, `base_blob`, `proposed_blob` and `draft_id` are 64 lowercase hex; `created_at` is epoch milliseconds; line offsets are zero-based `u32`; `schema_version` is 1.
- Scopes: `SubmitDraft` and `DiscardDraft` `graph:write` (graph store); `AcceptHunks` `graph:write` (control store, atomic); `GetDraft`, `ListDrafts`, `PreviewImpact` and `ReadTree` `graph:read`; `RunDraftGates` `lifecycle:write`.
- Limits: 256 files, 4096 hunks, 14-day expiry, `ListDrafts` limit default 50 and 1 to 200 (the cursor is the decimal `seq` of the last entry), each `PreviewImpact` list 2000 entries, message 65536 bytes, `reason` 4096 bytes, `spec_rows` 64 entries.
- `TreeEntry` is `{path, blob_digest, mode}` and gains the optional booleans `draft` and `stale`, omitted when false; it has no size field.
- `HUNK_STALE` message: `HUNK_STALE: hunks=<ids> head=<commit id>`.

## Refusal codes

- `DRAFT_NOT_FOUND`: the draft is absent or belongs to another tenant or principal.
- `WORKSPACE_NOT_FOUND`: `SubmitDraft` names a workspace that is absent or belongs to another tenant.
- `DRAFT_STATE_ILLEGAL`: the event is not legal in the draft state. Any call on a discarded or accepted draft refuses with it.
- `HUNK_STALE{hunk_ids, head}`: a chosen hunk no longer merges on the head. Nothing lands.
- `PATH_WRITE_DENIED` and `PATH_READ_DENIED`: a hunk path lacks the grant of MEDULLA-SCM-R007.
- `AGENT_RUN_TRACE_MISSING` and `RUN_TRACE_UNKNOWN`: the checks of MEDULLA-SCM-R012.
- `REVISION_NOT_ON_CHAIN`, `BLOB_NOT_FOUND` and `CHANGESET_REQUIREMENT_MISSING`: the existing codes of the accept path. `SOURCE_CONFLICT` cannot arise, because the merge and the append share one registry write transaction.
- `CHANGESET_INVALID`: a request bound is broken. The engine checks it before any store read. The detail names the first failing field. The conditions per method are below.

### CHANGESET_INVALID conditions

- `SubmitDraft`: `repo` or `branch` fails the name bound. `base_rev` is not 64 lowercase hex; a path is empty, over 4096 bytes, holds a NUL byte, or has an empty, `.` or `..` segment; a path repeats; a mode is not `100644`, `100755` or `120000`; a blob does not pair with its op; the file count exceeds `draft_max_files`; or the hunk count exceeds `draft_max_hunks`.
- `ListDrafts`: `limit` is 0 or over 200.
- `AcceptHunks`: `hunk_ids` is empty, repeats an id, names an id the draft lacks, names an Applied hunk, or exceeds `draft_max_hunks`. Or `message` is empty or over 65536 bytes. A Stale hunk is `HUNK_STALE`.
- `PreviewImpact`: both or neither of `draft_id` and `paths` is set, with an empty `paths` as not set. `hunk_ids` is set with `paths`; `paths` exceeds `draft_max_files` or repeats a path; or `repo`, `branch`, `base_rev` or a path fails the bounds above. Unknown `hunk_ids` of a draft are ignored and counted.

## Authoritative types

- `DraftChangeset`, `Hunk`, `HunkStatus`, `DraftState` and the request structs in `crates/medulla-source-types/src/source_draft.rs` (planned).
- `split_hunks` and `apply_hunks` in `crates/medulla-compute-assemble/src/line_merge.rs`, over `diff_chunks` and `merge_lines`.

## Test vectors

- `tests/test_scm_draft_served.py::test_draft_accept_lands_one_changeset` holds the journey vector.
- `tests/test_scm_draft_served.py::test_accept_hunks_rebases_rest_and_refuses_stale` holds the stale vector.
- `tests/test_scm_draft_served.py::test_list_drafts_pages_the_callers_pending_drafts_only` holds the list vector.
- Arbora and the editor prove their calls against the same requests and refusal codes.
