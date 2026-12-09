# Seam: arbora admits and routes the ingest writes and served reads this family composes

Provider: medulla MEDULLA-VERIFICATION-ARTIFACTS-R004
Consumer: arbora ARBORA-OPS-R987

The door admits every call. This family composes existing served surfaces — the ingest writes that store artifacts and the code reads that answer coverage, assumptions and derivation-chain questions — and adds no served method of its own at requirement level.

## Wire shape

Artifact ingest rides the admitted ingest operations; the code-to-proof reads ride the admitted code-read operations (`ARBORA-OPS-R987` serves code-intelligence reads read-only). Admission, auth and approval stay with the door; the family answers absence as an explicit no-mapping-held report.

## Refusal codes

Admission refusals are the door's codes. A read with no held mapping answers no-mapping-held; it never fabricates an assumption list and never refuses silently.

## Authoritative types

- The served method registry and admission types of the door (existing arbora surfaces; `ARBORA-OPS-R987` serves code-intelligence reads read-only).
- Artifact ingest rides the existing ingest operation shapes; the family adds no served method of its own at requirement level.

## Test vectors

- `tests/verification_artifacts/test_cross_language_mapping.py` (planned; design-gated)

## Owner rows

- medulla: MEDULLA-VERIFICATION-ARTIFACTS-R003 (request bindings) and MEDULLA-VERIFICATION-ARTIFACTS-R004 (served reads).
- arbora: ARBORA-OPS-R987 (served reads admitted and listed).
