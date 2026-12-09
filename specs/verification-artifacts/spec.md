# MEDULLA-VERIFICATION-ARTIFACTS — Verification-artifact ingestion

Component: Verification-artifact ingestion
Part: eg.verification — Verification artifacts

## Outcome

A caller can ingest the structured outputs of a codebase-verification run — obligations, audit-log entries, request bindings — into the durable graph as typed artifacts, and can then ask which formal declarations cover a piece of code, what assumptions underlie a proof, and what the derivation chain for a claim is. The engine stores the evidence; it never runs the verifier and never launders a failing artifact into a proof.

## Scope

Owner: `medulla` (native Rust). Medulla owns the ingest of verification-run artifacts as typed graph nodes and edges, the declared output-format extractors, the cross-language mapping edges, and the read shapes those answer. The connector owns check execution (`CONN-LEAN-MCP-R001`); the engine never spawns a verification toolchain (`MEDULLA-LEAN-JUSTIFICATION-R001`). Claim standing stays with the receipts surfaces: `MEDULLA-DECISION-ENGINE-R652.3`, `MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-DECISION-ENGINE-R652.11` and `MEDULLA-LEAN-JUSTIFICATION-R007`. Pack import of proof payloads stays with `MEDULLA-TYPED-PACKS` via `MEDULLA-LEAN-JUSTIFICATION-R005`. This family ingests run outputs as graph artifacts; it does not justify claims and is not a second proof surface.

Why this capability: projects that verify codebases with machine-checked proofs emit structured artifacts describing what was checked, against which sources, and under which assumptions. Without an owner in the engine, that evidence stays outside the graph: code-to-proof questions go unanswered and assumption inventories cannot be queried. This family gives the verification evidence a durable home and typed edges between code, formalization and assumptions.

Every row of this family is DESIGN-GATED: rows are specified at requirement level only, and implementation sequencing is deferred to a later owner decision. No code ships for a row of this family until that decision lands.

## User Scenarios & Testing

### User Story 1 - Ingest a verification run's outputs (Priority: P1)

The user is a proof-engineering consumer. The outcome is a durable graph of what a verification run checked, against which code, and under which assumptions.

**Acceptance scenarios**

1. **Given** a run's artifact set, **When** it is ingested, **Then** obligations, audit entries and bindings become typed nodes and edges keyed by the run's digests.
2. **Given** the same run re-ingested with identical bytes, **When** the second ingest runs, **Then** the graph is unchanged (digest-keyed idempotence).
3. **Given** a malformed artifact, **When** the batch is ingested, **Then** it refuses with a stable code and nothing half-ingests.

Independent test: the bound tests of `MEDULLA-VERIFICATION-ARTIFACTS-R001` to `MEDULLA-VERIFICATION-ARTIFACTS-R003` (planned; design-gated).

### User Story 2 - Ask code-to-proof questions (Priority: P1)

The user is a knowledge-graph consumer. The outcome is an answer that names the covering declarations and their assumptions, or an explicit "no mapping held".

**Acceptance scenarios**

1. **Given** an indexed code graph and ingested mappings, **When** the user asks which theorems cover a crate or function, **Then** the answer names the declarations through declared mapping edges.
2. **Given** a declaration with underlying assumptions on record, **When** the user asks what assumptions underlie a proof, **Then** the answer lists them from the audit entries, never fabricated.
3. **Given** no mapping held for the asked code, **When** the user asks the coverage question, **Then** the answer reports no mapping held; it never guesses.

Independent test: the bound tests of `MEDULLA-VERIFICATION-ARTIFACTS-R004` (planned; design-gated).

## Edge Cases

- A verification run whose artifacts reference code outside the graph records the existing unresolved-binding marker; it never silently drops the reference.
- A failing or `sorry`-bearing audit entry ingests as-is; standing stays `unproven` (`MEDULLA-LEAN-JUSTIFICATION-R007` rule 5).
- A re-ingest of identical bytes writes nothing new; a re-ingest with changed bytes is a new artifact generation keyed by digest.
- A new output format with no declared extractor refuses with the unsupported-format code; it never falls back to silent plain-text ingestion inside the artifact path.

## Assumptions

- The verification tool's output format is a declared integration surface; a new format is a new declared extractor row, never a silent fallback.
- Receipt and standing authority stays outside this family (the `MEDULLA-DECISION-ENGINE-R652.3` single writer).
- The phase-1 code graph (`MEDULLA-REPO-INGEST-R012`) supplies the declaration, kind and import facts these rows key on.
- Implementation sequencing is deferred to a later owner decision; this spec's rows stay requirement-level until then.

## Requirements

The table below states the behaviour. Each row of [requirements.md](requirements.md) binds it to code and proof.

| ID | Requirement and acceptance rule |
|---|---|
| VA-01 | Verification-run artifacts (obligations, audit-log entries, request bindings) ingest as typed graph nodes and edges through the existing ingest surfaces, one declared structural extractor per output format. |
| VA-02 | Audit-log entries (axioms, waivers, trusted functions) are typed nodes with run provenance; a failing or `sorry`-bearing entry never becomes a proof record. |
| VA-03 | Request bindings (source files, scope, proof specification) are typed edges connecting a run node to the indexed code graph; absent targets record the unresolved-binding marker. |
| VA-04 | Cross-language mapping edges connect source-language symbols, Lean declarations and their assumptions; mappings are declared data, never silently inferred; a missing mapping answers "no mapping held". |

The labelled requirements bind the table to rows:

- FR-VA-001 A verification run's outputs become queryable graph artifacts (`MEDULLA-VERIFICATION-ARTIFACTS-R001`, `MEDULLA-VERIFICATION-ARTIFACTS-R002`, `MEDULLA-VERIFICATION-ARTIFACTS-R003`).
- FR-VA-002 Code-to-proof questions answer through declared mappings or an explicit no-mapping-held report (`MEDULLA-VERIFICATION-ARTIFACTS-R004`).
- FR-VA-003 Every bound test of this family carries a known-bad half and refuses an empty universe (`MEDULLA-VERIFICATION-ARTIFACTS-R005`).

### Success criteria

- SC-VA-001 A declared output-format artifact set ingests, reads back by digest, and re-ingests to no change (`MEDULLA-VERIFICATION-ARTIFACTS-R001`).
- SC-VA-002 A failing audit entry ingests as-is and the claim standing stays unproven (`MEDULLA-VERIFICATION-ARTIFACTS-R002`).
- SC-VA-003 The coverage, assumptions and derivation-chain questions answer through served reads on the fixture corpus (`MEDULLA-VERIFICATION-ARTIFACTS-R004`).

## Traceability

| Requirement | Stable IDs | Current evidence | Required acceptance proof |
|---|---|---|---|
| VA-01–VA-03 | MEDULLA-VERIFICATION-ARTIFACTS-R001, MEDULLA-VERIFICATION-ARTIFACTS-R002, MEDULLA-VERIFICATION-ARTIFACTS-R003 | Design-gated; receipts and pack surfaces exist (LEAN-JUSTIFICATION R005/R007) | Planned served tests per row (design-gated) |
| VA-04 | MEDULLA-VERIFICATION-ARTIFACTS-R004 | Design-gated; code-graph side specified by MEDULLA-REPO-INGEST-R012 | Planned served test (design-gated) |

Requirement IDs are in [requirements.md](requirements.md). Delivery state is computed from rows and commit trailers, never written here.
