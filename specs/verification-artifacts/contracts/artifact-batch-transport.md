# Seam: artifact batches ride the existing source-ingest transport

Provider: medulla MEDULLA-VERIFICATION-ARTIFACTS-R001
Consumer: scion-sdk SCION-SOURCE-INGEST-R004.13

An artifact batch is a governed source batch: the connector transport carries it and medulla owns the typed outcomes. The family adds no second transport and no second batch writer.

## Wire shape

Artifact bytes ride the existing governed-batch surface — `SCION-SOURCE-INGEST-R004.13` carries the delta batches and `MEDULLA-REPO-INGEST-R008` owns the oversized-batch retry code. The declared extractor turns each batch into typed artifact nodes inside one commit; identical bytes re-ingest to no change.

## Refusal codes

Batch-level refusals reuse the existing codes (`REPOSITORY_BATCH_TOO_LARGE` names the observed bytes and items; a mismatched base refuses before any write). Extractor-level refusals are stable codes named at implementation planning. A refusal commits nothing.

## Authoritative types

- `crates/medulla-types/src/contract/server_error_code.rs` (existing: `REPOSITORY_BATCH_TOO_LARGE` registers here)
- Batch envelope types: the existing `Method::SourceIngest` batch shapes (`MEDULLA-REPO-INGEST-R002`); artifact payload types planned behind the design gate.

## Test vectors

- `tests/verification_artifacts/test_audit_artifact_ingest.py` (planned; design-gated)
- `tests/verification_artifacts/test_request_bindings.py` (planned; design-gated)

## Owner rows

- medulla: MEDULLA-VERIFICATION-ARTIFACTS-R001 (typed artifact outcomes) and MEDULLA-REPO-INGEST-R008 (oversized batches).
- scion-sdk: SCION-SOURCE-INGEST-R004.13 (batch transport).
