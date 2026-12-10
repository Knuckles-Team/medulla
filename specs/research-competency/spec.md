# MEDULLA-CQ-RESEARCH — Research-evidence competency questions

Owner: medulla. Cross-repo IDs: ARBORA-FLEET-R052.6 (the served intent door for the same
questions), MEDULLA-CQ-DOC-R001 (document ingestion upstream), SCION-SOURCE-INGEST-R921.6
(recorded worker batches).

## Delivery mapping

Component: competency questions over an ingested research-evidence corpus: claims, their
Part: eg.packs.cq.research — Research-evidence questions
evidence status, themes, testable predictions, citations and machine-checked proofs.
Part: eg.cq.research — Research competency

Depends-on:

- `MEDULLA-DECISION-ENGINE-R652.1` — the claim model: `ClaimRecord`, `Evidence`, channels,
  lifecycle. Cited, not extended.
- `MEDULLA-DECISION-ENGINE-R652.10` — the typed `ProofReceipt` evidence kind. Cited, not
  redeclared.
- `MEDULLA-DECISION-ENGINE-R652.11` — derived standing `PROVEN_STANDING`. Cited.
- `MEDULLA-DECISION-ENGINE-R652.12` — the `:formalizes` edge in the core ontology. Cited;
  this spec never redeclares it.
- `MEDULLA-DECISION-ENGINE-R652.13` — the served `ProvenClaims` query. Cited as the read
  path of the machine-checked question.
- `MEDULLA-SRC-AUTH-R001`, `R003.4`, `R004.6.1`, `R005.1`, `R006.2` — authority vocabulary,
  approval, served selection, rank rule and typed `Unconnected` abstention.
- `MEDULLA-CQ-XSRC-R006.1`, `R006.3`, `R008.4` — the report-model and served-question
  patterns this spec mirrors for the research domain.
- `MEDULLA-CQ-DOC-R001` — document ingestion: structure-aware splitting and admission.
- `MEDULLA-INGEST-WORKER-R920`, `R921` — splitting and ontology-validated admission.
- `MEDULLA-FEDERATED-QUERY-R072.1`, `R073` — planning and operation-bound reads.

References: `MEDULLA-FEDERATED-QUERY-R738.3` (the `ClaimMachine` state machine);
`MEDULLA-WORLD-VIEW` (the domain-vocabulary-plus-facts pattern); the connector pack pattern
of the Lean connector ontology pack (every root class extends a shared-namespace class so an
engine serving either parent catalog admits the pack).

## Outcome and boundary

An operator loads a research corpus — analysis documents, transcripts, papers, patents — and
asks plain questions of the claims inside it. Each question is answered by one served engine
method from engine-produced facts and ingested graph facts. Each answer cites the claim it
comes from, with its verbatim quote and source span. A question is **answered** when the
served path returns a correct, provenance-carrying report from real ingested data. When a
source or engine path the report needs is not available, the answer carries a typed
abstention naming what is missing. It is never a silent gap and never a fallback guess.

Exit-gate question, verbatim: **"Which claims in this corpus are established, which are
open, which are excluded — and for each, what is the next cheap test?"**

Generalization questions, verbatim:

- "Which claims across channels share a theme?"
- "Which excluded claims still have open testable predictions?"
- "Which claims are machine-checked, and under which axioms?"
- "Which papers do multiple claims cite, and do the citations agree?"

Owned here: the research-evidence vocabulary (status values, layers, themes, predictions),
the shapes that enforce claim discipline at admission, the linking relations, the report
model, the served method, the authority seed rows and the acceptance tests. Not owned here:
the claim lifecycle, evidence records and proof receipts (`MEDULLA-DECISION-ENGINE-R652`),
the authority vocabulary (`MEDULLA-SRC-AUTH`), document ingestion (`MEDULLA-CQ-DOC`,
`MEDULLA-INGEST-WORKER`), the federated planner (`MEDULLA-FEDERATED-QUERY`) and the served
intent door (Arbora).

## User Scenarios & Testing

### User Story 1 - Ask which claims are established, open or excluded (Priority: P1)

The user is an analyst who ingested a research corpus. The outcome is one report: every claim
with its evidence status, its verbatim quote and source span, its layer, and the next cheap
test that would move it.

**Acceptance scenarios**:

1. **Given** the recorded corpus fixture and its authority rows, **When** the exit-gate
   question runs through the served method, **Then** the report holds one row per claim,
   each with a quote, a span, a status and a next test, and every source named appears in
   an authority row.
2. **Given** a claim whose status fact carries no quote or span, **When** the corpus is
   ingested, **Then** the statement is refused at admission with its shape reason and never
   becomes graph data.
3. **Given** an empty corpus, **When** the question runs, **Then** the report is empty and
   no error is raised.

Independent test: `tests/research_competency/test_competency_served.py::test_status_report_cites_quote_and_span`.

### User Story 2 - Ask which claims share a theme across channels (Priority: P1)

The user asks which claims across videos and channels overlap on one theme, for example the
zero-point cluster. The outcome is claims grouped per theme, each row keeping its channel,
status and source.

**Acceptance scenarios**:

1. **Given** claims tagged with two themes across two channels, **When** the theme question
   runs for one theme, **Then** the grouped report holds every claim of that theme with its
   channel and status, and a claim of no theme is absent.

Independent test: `tests/research_competency/test_competency_served.py::test_theme_overlap_groups_claims`.

### User Story 3 - Ask which excluded claims still have open predictions (Priority: P1)

The outcome is the join of status and predictions: every excluded or unreplicated claim that
carries at least one open testable prediction, with the prediction and its cheap-test note.

**Acceptance scenarios**:

1. **Given** one excluded claim with an open prediction and one excluded claim without,
   **When** the question runs, **Then** the first appears with its prediction and the second
   appears under a `NoPrediction` abstention naming the claim. The report is still returned.

Independent test: `tests/research_competency/test_competency_served.py::test_excluded_claims_list_open_predictions`.

### User Story 4 - Ask which claims are machine-checked (Priority: P2)

The outcome is the projection of served `ProvenClaims` rows onto the research report: claim,
declaration, checker, toolchain, axioms and standing. No second receipt store exists.

**Acceptance scenarios**:

1. **Given** a claim with a passing receipt on standard axioms and one with a non-standard
   axiom, **When** the machine-checked question runs, **Then** the rows match the served
   `ProvenClaims` answer and show each receipt's axioms.
2. **Given** the claims path refuses (the engine build does not serve it), **When** the
   question runs, **Then** the report carries an `EngineUnavailable` abstention naming the
   method and the other question kinds still answer.

Independent test: `tests/research_competency/test_competency_served.py::test_machine_checked_projection_matches_proven_claims`.

### User Story 5 - Ask whether citations agree (Priority: P2)

The outcome is every paper cited by at least two claims, with each citing claim's verification
record, and an agreement or disagreement verdict per paper.

**Acceptance scenarios**:

1. **Given** two claims citing one paper with the same DOI and one claim citing a paper no
   provider confirms, **When** the citation question runs, **Then** the first paper shows
   agreement and the second shows a disagreement row naming both citations; the unconfirmed
   one is reported, never dropped.

Independent test: `tests/research_competency/test_competency_served.py::test_citation_agreement_reports_disagreement`.

### Edge Cases

- The claims engine path refuses (not landed, or the served refusal of today's builds):
  every question still runs; rows that need claims carry `EngineUnavailable` naming the
  method. No silent fallback to graph-only guesses for claim standing.
- A status fact that violates a shape (excluded without a conservation fact, unreplicated
  without a prediction, interpretive-layer claim with a mechanistic verification edge):
  refused at admission, listed with its reason, never graph data.
- A second tenant never sees the first tenant's claims: the served method isolates by
  request tenant, as the claims ops do.
- A theme edge to a theme node no claim carries: the group is reported empty, not an error.

## Requirements

- **FR-001**: Research-evidence vocabulary, shapes and load. Rows: `MEDULLA-CQ-RESEARCH-R001`, `MEDULLA-CQ-RESEARCH-R001.1`, `MEDULLA-CQ-RESEARCH-R001.2`, `MEDULLA-CQ-RESEARCH-R001.3`.
- **FR-002**: The typed research report model and its deterministic assembly. Rows: `MEDULLA-CQ-RESEARCH-R002`, `MEDULLA-CQ-RESEARCH-R002.1`, `MEDULLA-CQ-RESEARCH-R002.2`.
- **FR-003**: The served method, its five question kinds and its typed abstentions. Rows: `MEDULLA-CQ-RESEARCH-R003`, `MEDULLA-CQ-RESEARCH-R004`.
- **FR-004**: Authority seed rows for the research concepts. Row: `MEDULLA-CQ-RESEARCH-R005`.
- **FR-005**: Class-only question fixtures. Row: `MEDULLA-CQ-RESEARCH-R006`.
- **FR-006**: Acceptance on a recorded corpus fixture, served and client-level. Row: `MEDULLA-CQ-RESEARCH-R007`.
- **FR-007**: The machine-checked projection joins `ProvenClaims` with no second store. Row: `MEDULLA-CQ-RESEARCH-R008`.
- **FR-008**: The hot-path journey proof over ingest, claims, receipts and questions. Row: `MEDULLA-CQ-RESEARCH-R009`.
- **FR-009**: The served door through Arbora. Row: `MEDULLA-CQ-RESEARCH-R010`.

## Success Criteria

- **SC-001**: The exit-gate question returns one row per ingested claim with status, quote, span and next test. Rows: `MEDULLA-CQ-RESEARCH-R007`.
- **SC-002**: Every excluded row links a conservation fact and a reinterpretation; every unreplicated row links at least one prediction. Rows: `MEDULLA-CQ-RESEARCH-R001.2`, `MEDULLA-CQ-RESEARCH-R007`.
- **SC-003**: A refused claims path yields a typed `EngineUnavailable` abstention, never a silent gap or a guess. Rows: `MEDULLA-CQ-RESEARCH-R003`, `MEDULLA-CQ-RESEARCH-R004`.
- **SC-004**: The machine-checked rows equal the served `ProvenClaims` answer for the same tenant. Rows: `MEDULLA-CQ-RESEARCH-R008`.

## Assumptions

- Claims, evidence and receipts land through `Method::Claims` (`MEDULLA-DECISION-ENGINE-R652`);
  research facts land through `Method::SourceIngest` as plain graph data, the pattern the
  `:formalizes` edge uses.
- Authority rows attach through the operator path of `MEDULLA-SRC-AUTH-R003.4` and are
  effective only after approval.
- The served intent door belongs to Arbora; this repo supplies the engine method.

## Why a new spec

The specs of this repository were searched before drafting:
`git grep -in "UNREPLICATED|ESTABLISHED|evidence status|research-evidence|TestablePrediction|:Theme" -- specs`
returned no owner for a research-evidence status vocabulary or these questions;
`git grep -in "proof receipt|formalizes|machine-checked" -- specs` returned only
`MEDULLA-DECISION-ENGINE-R652.10`–`.14`, which own receipts, standing, the `:formalizes`
edge and `ProvenClaims`; those rows are cited, never redeclared. Read in full:
`cross-source-competency` (supply-chain-to-services questions; its report and served-question
patterns are mirrored here), `document-competency` (document ingestion questions: passages,
structure, model proof — a different report model over ingested documents),
`orchestration-competency`, `connector-competency`, `source-authority`,
`world-view-ontology` (the domain-vocabulary-plus-facts pattern) and
`decision-engine` (the claims machinery). No existing spec owns research-evidence status
questions, status vocabulary or claim-discipline shapes. One capability, one owner: this spec.
