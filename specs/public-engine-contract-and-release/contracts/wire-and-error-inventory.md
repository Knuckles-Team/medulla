# Wire and error inventory (MEDULLA-CONTRACT-R057)

Provider: medulla MEDULLA-CONTRACT-R057
Consumer: medulla MEDULLA-CONTRACT-R054

This file lists what other specs add to the served wire after the head of 3.3.7 work began, so the run-time catalog of `MEDULLA-CONTRACT-R057` is checked against one list. Each entry names the row that declares it; this file declares nothing.

## Wire shape

New served methods:

| Method | Scope | Declared by |
|---|---|---|
| `SagaResolve`, `SagaQuarantine` | per the declaring rows | `MEDULLA-DURABLE-KERNEL-R068.3`, `MEDULLA-DURABLE-KERNEL-R068.4` |
| `ReadGlossary` | `glossary:read` | `MEDULLA-TYPED-PACKS-R801.8` |
| `ImpactOfChange` | RLS-routed, added to `MEDULLA-IDENTITY-R768` | `MEDULLA-REPO-INGEST-R006.1` |
| `SubmitDraft`, `AcceptHunks`, `DiscardDraft` | `graph:write` | `contracts/ide-drafts.md` of source-changesets |
| `GetDraft`, `ListDrafts`, `PreviewImpact` | `graph:read` | `contracts/ide-drafts.md` of source-changesets |
| `RunDraftGates` | `lifecycle:write` | `contracts/ide-drafts.md` of source-changesets |
| `GovernedActionPropose`, `GovernedActionTransition`, `GovernedActionRead` | per the declaring row | `MEDULLA-ORCH-VOCAB-R821.4` |
| `ReleaseDependents`, `RecordReleaseJob`, `BuilderRegister`, `BuilderTransition`, `BuildersForTarget`, `ReleaseArtifactSet`, `RecordChangesetExport` | per the declaring rows | the SDLC rows of the development-lifecycle spec |
| `FinanceOrderPlacementCheck` (read) | per the declaring row | `MEDULLA-FINANCE-PRIMITIVES-R015.2` |

Methods that stay: `MeasureIngestThroughput` is served by `MEDULLA-REPO-INGEST-R006.1` and is not removed.

Wire changes to released methods (additive unless stated):

- `Quantum`: new `QuantumOp` variants and fields (ground state, list backends, QAOA baseline fields, expectation certify and certificate), from `MEDULLA-QUANTUM-WISDOM-R007`, `R008`, `R009` and `R011`.
- `RecordGateVerdict` gains `gate_version`, `closure_digest`, `reused_from`, `not_applicable`, `artifacts`; `ReadTree` and `TreeEntry` gain `draft_id`, `draft`, `stale` (source-changesets).
- `IndexRepositoryScope.symbol_index`, `IndexCommit.hunks`, `CodeLocation.repo` and `end_line`, and `budget_tokens`, `include_tests`, `text`, `truncated`, `omitted_count` on code reads (`MEDULLA-REPO-INGEST-R006.1`).
- Removed, hard cutover (wire change yes): `Method::RbacElevation` and its four results (`MEDULLA-ORCH-VOCAB-R821.11`).
- Numeric evaluate: 15 ops appended at indices 17 to 31 of `NUMERIC_EVALUATE_OPS` (`MEDULLA-FINANCE-PRIMITIVES-R002.1.15` to `R002.1.28`).

## Refusal codes

| Code | Declared by |
|---|---|
| `INVALID_ARGUMENT` | `MEDULLA-INGEST-WORKER-R605.7` |
| `PROJECTION_NOT_READY` | `MEDULLA-TYPED-PACKS-R002.16` |
| `CHANGESET_UNKNOWN`, `INDEX_BASE_MISMATCH`, `SYMBOL_INDEX_MALFORMED`, `CODE_INDEX_STALE`, `INGEST_STAGE_RECEIPT_INVALID` | `MEDULLA-REPO-INGEST-R006.1` |
| `NETWORK_SHAPE_VIOLATION` and 18 further variants appended after `TopologyShapeInvalid` | `MEDULLA-NETWORK-DESIGN-R001.2` |
| `ORDER_CONFIRMATION_REQUIRED` | `MEDULLA-FINANCE-PRIMITIVES-R015.2` |
| `FORMAL_CHECK_FAILED` | `MEDULLA-FORMAL-VERIFICATION-R001.2` |
| `CONTROL_LEASE_KIND_RESERVED` | `MEDULLA-DURABLE-KERNEL-R030` (not yet declared in code) |

All are variants of the closed set in `crates/medulla-types-contract/src/contract/server_error_code.rs`; variants appended by network-design keep their order.

## Authoritative types

`ServerErrorCode` in `server_error_code.rs` is authoritative for the codes; `method_descriptors()` in `crates/medulla-capabilities` is authoritative for the methods; the exit codes are in `contracts/exit-code-table.md`.

## Test vectors

| Case | Input | Result |
|---|---|---|
| catalog row per method | every method in the table above, once its declaring row lands | one row in `medulla.engine.method_catalog()` |
| code closed set | a code in the table, once declared | present in `ServerErrorCode` and in the served error set |
| kept method | `MeasureIngestThroughput` | present in the catalog, not removed |
