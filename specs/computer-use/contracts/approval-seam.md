# Approval evidence seam

Provider: arbora ARBORA-IDENTITY-R019.7
Consumer: medulla MEDULLA-COMPUTER-USE-R001.7

## Wire shape

The approval state machine (`ARBORA-IDENTITY-R019.7`, the sibling door repository's served approval operations) emits one decision per approval. The consumer records that decision as an approval entry through the served append method of `MEDULLA-COMPUTER-USE-R001.7`: the entry carries the approval id, the decision as emitted, the identity of the gated action, the session id, the sequence number and the provenance of the caller. The decision field is opaque to medulla beyond the identity of the gated action: medulla adds no decision value, interprets nothing and never decides an approval. The entry travels in the append envelope, bounded at 64 KiB per entry by `MEDULLA-COMPUTER-USE-R001.9`.

## Refusal codes

The consumer refuses on its own side with the codes of `MEDULLA-COMPUTER-USE-R001.9`: `PROVENANCE_REQUIRED` (an approval entry without complete provenance), `EVIDENCE_SEQUENCE_CONFLICT` (a differing repeat of a recorded sequence) and `SEALED_RECORD_EXISTS` (a write targeting a recorded entry). The provider side owns the approval outcomes; medulla refuses no decision value and records the decision as the state machine emitted it.

## Authoritative types

The authoritative decision shape is owned by the provider row `ARBORA-IDENTITY-R019.7` (the arbora approval state machine). The consumer's authoritative type is the approval entry of `crates/medulla-work-types/src/computer_use_evidence.rs` (new), carried by the record class `:Approval` of the ontology module `crates/medulla-core/ontology/computer-use-v1.ttl` (new); the class joins the sealed registry `SEALED_RECORD_CLASSES` (`crates/medulla-mutation-types/src/sealed_record.rs:68`), so a recorded entry is create-only.

## Test vectors

The bound test is `tests/test_computer_use_approval_evidence.py::test_approval_entry_records_the_decision_as_emitted` (planned, `MEDULLA-COMPUTER-USE-R001.7`): it appends an approval entry through the served append path and reads it back with the approval id, the decision as emitted, the gated action, the session, the sequence and the provenance. The vectors carry the decision exactly as the approval state machine emitted it; the test asserts that what the entry carried equals what the query returns, and that medulla adds no decision of its own. The admission vectors (incomplete provenance, conflicting repeat, sealed write) are the bound test of `MEDULLA-COMPUTER-USE-R001.9`.
