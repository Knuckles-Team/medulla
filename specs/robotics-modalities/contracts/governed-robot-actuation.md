# Contract — Governed robot actuation

Provider: arbora ARBORA-OPS-R994
Provider: scion-sdk SCION-GOVERNED-WRITEBACK-R009
Consumer: medulla MEDULLA-ROBOTICS-MODALITIES-R016

A robot moves only through one governed path. The engine decides which
candidate action sequence to propose and records the proposal with its
digest, envelope and expiry; it never executes. The served door
(ARBORA-OPS-R994) binds an approval to the proposal digest, checks the
envelope, simulates the sequence in the world model, and hands the
approved sequence to the actuator port of the connector SDK
(SCION-GOVERNED-WRITEBACK-R009), which applies it once and returns a
receipt. The engine receives the receipt and links it to the proposal.

## Wire shape

Proposal (engine to door): proposal id, rollout id, action digest (SHA-256
of the canonical encoding of the action sequence and the envelope), the
action tensor by blob reference, the envelope (per-axis bounds, maximum
rate, workspace limits, maximum duration), the predicted outcome by
reference, the source step reference, the model artifact digest and the
maximum age.

Receipt (door to engine): proposal id, action digest, approval identity
and decision digest, effect status (applied, partial, refused, uncertain
or aborted), the interval applied, the observed steps by reference and the
list of envelope breaches. An uncertain status is never reported as
applied and stops automatic retries.

## Refusal codes

Engine side (consumer): `PROPOSAL_ENVELOPE_MISSING`, `PROPOSAL_DIGEST_MISMATCH`,
`PROPOSAL_STALE_STATE`, `PROPOSAL_RECEIPT_UNMATCHED`. Door side (provider):
`ACTUATION_APPROVAL_REQUIRED`, `ACTUATION_DIGEST_MISMATCH`,
`ACTUATION_ENVELOPE_BREACH`, `ACTUATION_ESTOP_ENGAGED`,
`ACTUATION_PROPOSAL_STALE`, `ACTUATION_NOT_SIMULATED`. Port side
(provider): `ACTUATION_PORT_UNAVAILABLE`, `ACTUATION_OUTCOME_UNCERTAIN`.

## Authoritative types

The digest is SHA-256 over the canonical bytes; the contract adds no second
digest. The proposal and receipt records are the `ActionProposal` class of
the robotics vocabulary (MEDULLA-ROBOTICS-MODALITIES-R007.1); the port
types are the actuation port of the connector SDK.

## Test vectors

Planned: `tests/test_robotics_action_proposal.py::test_a_selected_rollout_becomes_a_proposal_with_a_digest`
and `::test_a_receipt_links_and_feeds_prediction_error` (consumer side,
bound to MEDULLA-ROBOTICS-MODALITIES-R016); the provider sides keep their
own bound tests. A shared fixture records one approved proposal with its
receipt, one stale proposal and one uncertain receipt.
