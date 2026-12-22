# MEDULLA-COMPUTER-USE — Computer-use session evidence

Owner: medulla. Cross-repo IDs: `ARBORA-IDENTITY-R019.7` (arbora, the approval state machine that emits the decisions `MEDULLA-COMPUTER-USE-R001.7` records). The target-machine surface, the run loop and the approval gating are owned by the sibling repositories and are linked by behaviour; see [plan.md](plan.md) "Cross-repo seams" and the lane's REVIEW-NOTES.

## Delivery mapping

Component: Computer-use session evidence
Part: eg.computeruse — Computer-use session evidence

## User Scenarios & Testing

### User Story 1 - Every computer-use session leaves queryable evidence (Priority: P1)

The ecosystem owner and the reviewers need each computer-use session's observations, actions, state ids and approvals recorded as evidence with provenance, so that what an agent did on a target machine can be read back per session and audited. The engine is the system of record: the entries are graph records of the one store, queryable through the existing query path.

**Acceptance Scenarios**:

1. **Given** a session that observed, acted and was approved, **When** the served append method recorded its entries, **Then** a query by session returns every entry in sequence order with its state ids, approval markers, decisions and provenance.
2. **Given** a recorded entry, **When** a write targets it, **Then** the write refuses with `SEALED_RECORD_EXISTS` and the entry is unchanged.
3. **Given** an append whose provenance is incomplete, **When** the write path admits it, **Then** the call refuses with the named code and nothing is recorded.

### User Story 2 - The owner sees who used a screen and with what consent (Priority: P1)

The owner of a computer asks later who used its screen, for what purpose, and how the session ended. The answer holds no screen content.

**Acceptance Scenarios**:

1. **Given** a session that was opened, taken over and ended, **When** the owner asks for it, **Then** the answer shows each event in order with the scope and the consent answer.
2. **Given** a request that the person at the host refused, **When** the owner asks for it, **Then** the answer shows the refusal.

### Edge Cases

- An entry that carries screen text, typed text or a field outside its type refuses `EVIDENCE_CONTENT_REFUSED`; the refusal does not repeat the value.

- An entry missing a provenance field refuses `PROVENANCE_REQUIRED`; nothing is recorded.
- An entry envelope above 64 KiB refuses `EVIDENCE_ENVELOPE_OVER_LIMIT`.
- A repeat of a recorded sequence number with different content refuses `EVIDENCE_SEQUENCE_CONFLICT`; an identical repeat is a dedup and stays one entry.
- A query for a state id no entry names returns no entries; that is an empty answer, not an error.
- The decide phase keeps its no-regression ceiling: the evidence path is silent there, and any excess over the ceiling is attributable to the surface, not to recording.

## Requirements

- **FR-001**: The four phase budgets of the evidence path state numeric p50 and p95 caps or ceilings, taken from the baseline measurement record. Rows: `MEDULLA-COMPUTER-USE-R001.1`, `MEDULLA-COMPUTER-USE-R001.2`, `MEDULLA-COMPUTER-USE-R001.3`, `MEDULLA-COMPUTER-USE-R001.4`.
- **FR-002**: Each observation of a session is recorded as an entry carrying the state id it returned, the session, the sequence and the provenance. Rows: `MEDULLA-COMPUTER-USE-R001.5`.
- **FR-003**: Each action of a session is recorded as an entry carrying the state id it was based on, the approval marker and the outcome. Rows: `MEDULLA-COMPUTER-USE-R001.6`.
- **FR-004**: Each approval that gated an action is recorded as an entry carrying the decision as the owning approval state machine emitted it. Rows: `MEDULLA-COMPUTER-USE-R001.7`.
- **FR-005**: The recorded evidence is queryable by session, by state id and by approval through the existing authorized query path. Rows: `MEDULLA-COMPUTER-USE-R001.8`.
- **FR-006**: The write path admits entries only with complete provenance, a bounded envelope and a fresh sequence, and recorded entries are never updated or deleted. Rows: `MEDULLA-COMPUTER-USE-R001.9`.
- **FR-007**: Each session event is recorded with its host, requester, scope and consent answer. Rows: `MEDULLA-COMPUTER-USE-R001.10`.

## Success Criteria

- **SC-001**: Every phase cap is a number that names the multiple of the measured baseline it is justified by, and the bound test fails above it. Rows: `MEDULLA-COMPUTER-USE-R001.1`, `MEDULLA-COMPUTER-USE-R001.2`, `MEDULLA-COMPUTER-USE-R001.3`, `MEDULLA-COMPUTER-USE-R001.4`.
- **SC-002**: Every recorded entry reads back with its state ids, session, sequence, target class and provenance, and the three query questions answer from the recorded entries. Rows: `MEDULLA-COMPUTER-USE-R001.5`, `MEDULLA-COMPUTER-USE-R001.6`, `MEDULLA-COMPUTER-USE-R001.7`, `MEDULLA-COMPUTER-USE-R001.8`.
- **SC-003**: A recorded entry is never updated or deleted, and an incomplete, over-limit or conflicting append refuses with its named code. Rows: `MEDULLA-COMPUTER-USE-R001.9`.
- **SC-004**: 0 recorded entries hold screen content or typed text. Rows: `MEDULLA-COMPUTER-USE-R001.5`, `MEDULLA-COMPUTER-USE-R001.6`, `MEDULLA-COMPUTER-USE-R001.9`, `MEDULLA-COMPUTER-USE-R001.10`.

## Assumptions

- The target surface produces the observation, action and approval shapes this family records; the shapes, the state ids and the stale-observation refusal are owned by the sibling connector repository's rows.
- The approval decision arrives from the owning approval state machine; this engine records the decision as emitted and never decides an approval.
- The phase caps come from the baseline measurement record in [research.md](research.md); the record is the measurement, and every cap names its multiple.
- The engine keeps no second database: the entries are graph records of the one store.

## Why a new spec

Search record, per the spec standard "Extend first": `git grep` over `specs/` for "computer use", "session evidence", "observation", "state id" and "approval record" found no family that owns computer-use session evidence.

- `MEDULLA-DURABLE-KERNEL` owns the kernel's audit append (`MEDULLA-DURABLE-KERNEL-R031`, `MEDULLA-DURABLE-KERNEL-R031.3`): operation-scoped audit entries with a bounded evidence map of at most 16 keys. It cannot hold session-scoped record classes with observation content, and the family owns transaction and durability behaviour, not a domain record class. No fit.
- The decision-engine memory records (`MEDULLA-DECISION-ENGINE-R651`, `MEDULLA-MEDIA-VOCAB-R650`) own recalled user knowledge over the one `MemoryRemember`/`MemoryRecall` path. Session evidence is an append-only record of external activity, queried by session, state id and approval, never recalled as memory. No fit.
- `MEDULLA-IDENTITY` owns durable session records of the identity domain (client sessions, approval keys, `MEDULLA-IDENTITY-R707` to `MEDULLA-IDENTITY-R713`). Those are sessions of the serving gateway, not computer-use sessions. No fit.
- `MEDULLA-MACHINE` owns machine inventory records; `MEDULLA-OBSERVE` owns the engine's own runtime observability. Neither owns a target session's activity record. No fit.

A new family is justified: no existing spec of this repository owns the capability, and one capability has one owning spec.

## Cross-repo seams

- The approval state machine is owned by the sibling door repository; `MEDULLA-COMPUTER-USE-R001.7` cites its row `ARBORA-IDENTITY-R019.7` by ID, and the seam is the contract [contracts/approval-seam.md](contracts/approval-seam.md).
- The target-machine surface (observations, state ids, the stale-observation refusal, per-OS rows), the run loop (plan-act-check, sandbox lifecycle) and the approval gating are owned by the sibling connector, harness and door repositories. This family links them by behaviour: the surface appends the entries, the loop spends the phase budgets, the door emits the decisions. The rows are `CONN-SYSTEMS-MANAGER-COMPUTER-USE-R002`, `MERISTEM-RUN-R022` and `ARBORA-FLEET-R140.8`; the last one appends the entries.
- The fleet evidence queries are designed against the sibling connector repository's cross-connector use-case contract; the joins of `MEDULLA-COMPUTER-USE-R001.8` answer those questions from the recorded entries.
