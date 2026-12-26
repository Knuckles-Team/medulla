# MEDULLA-CQ-RESEARCH — Implementation plan

## Summary

The engine answers five research-evidence questions over one tenant corpus by planning from
the ontology's research vocabulary, reading claim facts, engine claims and receipts, and
assembling one typed report with typed abstentions. This plan adds no new store: claims,
evidence and receipts stay on the `MEDULLA-DECISION-ENGINE-R652` path, research facts land as
plain graph data through `Method::SourceIngest`, and the machine-checked question is a
projection of the served `ProvenClaims` answer.

```text
caller (arbora ask)
  -> Method::ResearchEvidence                                crates/medulla-protocol-types
  -> handle (new)                                           crates/medulla-handler-sparql/src/research_evidence.rs
  -> assemble_research_report (new)                         crates/medulla-source-types/src/research_report.rs
  -> claims read (served)                                   Method::Claims (MEDULLA-DECISION-ENGINE-R652.13)
  -> research facts (ingested)                              Method::SourceIngest (MEDULLA-INGEST-WORKER-R921)
```

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: `crates/medulla-core` (ontology), `crates/medulla-graph-core`, `crates/medulla-source-types`, `crates/medulla-handler-sparql`, `crates/medulla-server-graph`, `crates/medulla-virtual-graph`, `crates/medulla-handler-query`, `crates/medulla-handler-query-read`, `crates/medulla-handler-admin-schema`. No new third-party dependency.
- **Storage**: None added. The query writes nothing; research facts and receipts stay where their owners land them.
- **Testing**: Rust tests under `crates/medulla-rdf/tests/` and `crates/medulla-handler-sparql/tests/`, unit tests in the report module, served Python tests under `tests/research_competency/`; recorded fixtures, no live credential or network in the pull-request gate.
- **Target Platform**: Linux x86_64 and aarch64.
- **Project Type**: Ontology, type, handler and served-test additions to the existing engine crates.
- **Performance Goals**: A question over recorded fixtures finishes within the budget of `MEDULLA-FEDERATED-QUERY-R722`.
- **Constraints**: A wrong answer is a failure, not an abstention; an unavailable path abstains by name; each row carries its source; no version suffix in a name.
- **Scale/Scope**: 13 leaf rows over 5 user stories, 9 `FR-` labels and 4 `SC-` labels.

## Constitution Check

- Extend first: the claim lifecycle, evidence channels, proof receipts, standing, the
  `:formalizes` edge and `ProvenClaims` are owned by `MEDULLA-DECISION-ENGINE-R652` and are
  cited by ID, never redeclared or extended here. PASS.
- One capability, one owner: no existing spec owns research-evidence status questions
  (search recorded in `spec.md`, "Why a new spec"). PASS.
- Typed abstentions over silent gaps: every unavailable path is a named abstention inside a
  returned report (`MEDULLA-CQ-XSRC` rule extended to the research domain). PASS.
- No secrets, no local paths, no host names in public spec text. PASS.
- Questions name ontology classes only; sources enter through authority rows
  (`MEDULLA-SRC-AUTH`). PASS.

## Project Structure

```text
crates/medulla-core/ontology/research-v1.ttl               (planned) vocabulary
crates/medulla-core/ontology/research-v1.shapes.ttl        (planned) claim discipline
crates/medulla-graph-schema-sources/src/lib.rs      (edited)  research-v1 entry
crates/medulla-source-types/src/research_report.rs         (planned) report types
crates/medulla-handler-sparql/src/research_evidence.rs           (planned) handler
crates/medulla-handler-sparql/src/rdf/dispatch.rs                (edited)  dispatch arm
crates/medulla-rdf/tests/fixtures/research_authority_seed.ttl (planned) authority seed
crates/medulla-rdf/tests/fixtures/research_*.sparql        (planned) class-only questions
crates/medulla-rdf/tests/research_declarations.rs         (planned) L2 declarations
crates/medulla-rdf/tests/research_shapes.rs               (planned) L2 shapes
crates/medulla-rdf/tests/research_query_fixtures.rs       (planned) L2 fixtures
crates/medulla-handler-sparql/tests/research_abstentions.rs      (planned) L2 abstentions
crates/medulla-handler-sparql/tests/research_method_surface.rs   (planned) L1 method surface
tests/research_competency/                                (planned) L3/L4 served tests
```

## Phase 0: Research

The specs of this repository were searched before drafting (`git grep -in` over `specs/` for
the status vocabulary, the research questions, proof receipts and the `:formalizes` edge);
the search and its result are recorded in `spec.md`. Read in full: `cross-source-competency`
(report and served-question patterns), `document-competency` (document ingestion questions),
`orchestration-competency`, `connector-competency`, `source-authority`,
`world-view-ontology` and `decision-engine` (the claims machinery). The ontology files
`core-foundation-v1.ttl` (`:Document`) and `retrieval-v1.ttl` (`:cites`, `:ResearchPaper`)
were read to fix the reuse boundary.

## Phase 1: Design

- **Owner**: this family owns the research-evidence vocabulary, the claim-discipline shapes, the report model, the served method and the acceptance. Claims, evidence, receipts, the authority vocabulary and document ingestion stay owned by their specs and are cited by ID.
- **Cohesion**: one question family, one report type, one handler module; no shared type grows a research variant.
- **Dependency direction**: research facts depend on the ontology; the report depends on the served claims read and the ingested facts; the question text depends on no connector.
- **Interface depth**: one served method and one report type at the surface; the handler is a module beside `crates/medulla-handler-sparql/src/cross_source_question.rs`, reusing its dispatch shape.
- **Special cases**: a refused claims path, a missing prediction, an unknown vocabulary term and an empty corpus are typed abstentions or an empty report, never an error and never an invented row.
- **State**: none added; the report is assembled per request from graph facts and served claims rows; the query persists nothing.
- **Environment**: the served engine and the Python served tests; recorded fixtures, no live credential or network in the pull-request gate.

Design rules:

- **Status is graph data, not an engine field.** The claim lifecycle of `R652` stays
  domain-agnostic; the five research statuses live as vocabulary individuals on claim facts.
  A future engine field would duplicate the vocabulary and fork the owner.
- **One report model per question family.** `ResearchEvidenceReport` mirrors
  `SupplyChainImpactReport`; no shared mutable report type grows a research variant.
- **Abstentions inside reports.** A question is answered with its gaps named; an unavailable
  path is a row of the report, not a transport failure.
- **No second receipt store.** The machine-checked question is a projection of the served
  `ProvenClaims` answer; standing is never recomputed here.
- **Admission discipline.** The six shapes refuse undisciplined facts at admission with
  stable codes, so a corpus can never hold an unsourced or unledgered claim.

## Phase 2: Task approach

Ordered, one row per task in `tasks.md`:

1. Vocabulary terms (`R001.1`), then shapes (`R001.2`), then the bootstrap entry (`R001.3`).
2. Report types and refusal (`R002.1`), then the deterministic assembly (`R002.2`).
3. Authority seed (`R005`) and class-only fixtures (`R006`).
4. The served method and its dispatch arm (`R003`), then the abstention mapping (`R004`).
5. The recorded-corpus acceptance (`R007`) and the machine-checked projection (`R008`).
6. The journey proof (`R009`) and the door reference (`R010`).

## Complexity Tracking

No constitution violation is carried. The report model adds one family-local type beside the
supply-chain family; the handler adds one module beside `cross_source_question.rs`; no shared
module grows a research variant.

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for
  every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with
  no baseline entry and no suppression.
- Every ontology module that a row changes still loads through `GraphSchemaSources::default()`
  and passes its shapes check.
- A public item added by a row has a non-test caller under a handler or server crate.
- Served tests use recorded fixtures and need no live credential or network.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero
  findings.

## Production caller chain

- `Method::ResearchEvidence` (new) to the RDF gateway
  (`crates/medulla-server-graph/src/dispatch/graph_pipeline/gateway.rs`) to
  `medulla_handler_sparql::rdf::try_handle` (`crates/medulla-handler-sparql/src/rdf/dispatch.rs`) to
  `medulla_handler_sparql::research_evidence::handle` (planned) to
  `assemble_research_report` (`crates/medulla-source-types/src/research_report.rs`, planned).
- The claims read of the machine-checked question goes through the served `Method::Claims`
  path (`MEDULLA-DECISION-ENGINE-R652.13`), not through a new reader.
- Research facts enter through `Method::SourceIngest` admission
  (`MEDULLA-INGEST-WORKER-R921`), which validates statements against the registered shapes.
- `Method::SourceCoverage` (planned, `MEDULLA-SRC-AUTH-R004.6.1`) to
  `crates/medulla-handler-query/src/query/dispatch.rs::dispatch_query_family` to
  `crates/medulla-handler-query-sql/src/query/source_coverage.rs::handle_source_coverage` to
  `crates/medulla-virtual-graph/src/source_selection.rs::select_sources_with`, the authority
  verdict for the report's `sources_used`.
- `GraphSchema.AttachApproved` (`crates/medulla-handler-admin-schema/src/graph_schema/approved.rs`)
  attaches the seed rows under `Operator` origin.
- Obsolete paths to delete: none; every row adds to an existing path.

## Cross-repo seams

- Research evidence door: `ARBORA-FLEET-R052.6` provides, `MEDULLA-CQ-RESEARCH-R010`
  consumes. Contract: [arbora-research-door.md](contracts/arbora-research-door.md).

Integration references (not seams: this spec defines no new wire contract with them): the
proof receipts ride the claims path owned by `MEDULLA-DECISION-ENGINE-R652.10`; the literature
and preservation sources named by the authority seed (`scholarx`, `webarchiver`) are connected
sources whose operation contracts belong to their own repositories; document ingestion
(`MEDULLA-CQ-DOC`, `MEDULLA-INGEST-WORKER`) delivers the admitted facts this family consumes.
