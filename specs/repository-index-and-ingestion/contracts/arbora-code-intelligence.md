# Seam: arbora serves the code-intelligence reads and tells agents they exist

Provider: medulla MEDULLA-REPO-INGEST-R804.2
Consumer: arbora ARBORA-OPS-R987

Medulla serves the code-intelligence reads as engine methods. Arbora lists each one as a read-only operation under the engine prefix and adds no per-question operation. The session hook of `ARBORA-HARNESS-PLUGINS-R019` reads `CodeNavigation` to learn whether a code graph exists.

## Wire shape

`CodeContext`, `CodeNavigation`, `CodeHealthSweep`, `Diagnose` and `ImpactOfChange` are `Method` variants. Each takes `node:read`. `ImpactOfChange{changeset_id or (base_revision, target_revision), depth, limit, budget_tokens}` answers `ImpactAnswer{changed, closure, tests, rows, services, authors, truncated, omitted_count}`. `CodeNavigation{action, symbol?, limit?}` answers `{items: [{symbol, path, line, kind}]}`.

## Refusal codes

`PERMISSION_DENIED`, `INVALID_ARGUMENT`, `CHANGESET_UNKNOWN`, `INDEX_BASE_MISMATCH`, `CODE_DEPTH_EXCEEDED`, `CODE_ANCHOR_UNKNOWN`, `CODE_INDEX_STALE`.

## Authoritative types

- `crates/medulla-method-contract/src/code_context.rs`
- `crates/medulla-types/src/code_impact.rs` (new)

## Test vectors

- `tests/retrieval/test_code_context_served.py`
- `tests/repo_index/test_impact_of_change_served.py` (new)

## Owner rows

- medulla: MEDULLA-REPO-INGEST-R804.2 (served `ImpactOfChange`) and MEDULLA-FEDERATED-QUERY-R654.8 (served `CodeNavigation`).
- arbora: ARBORA-OPS-R987 (read-only registration) and ARBORA-HARNESS-PLUGINS-R019 (session note).
