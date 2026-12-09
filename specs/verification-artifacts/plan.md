# MEDULLA-VERIFICATION-ARTIFACTS — Implementation plan

## Summary

Design-gated family. This plan records the design, the reuse inventory and the decisions at requirement level. It binds no code: implementation sequencing is deferred to a later owner decision, and when that decision lands, delivery follows the repository's small-slice contract with the bound tests of [requirements.md](requirements.md).

## Technical Context

- **Language/Version**: Rust 2021 edition on the toolchain pinned by `rust-toolchain.toml`; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: the workspace crates `medulla-h-ingest-repository`, `medulla-compute` and `medulla-h-query-read`; this family adds no crate of its own at requirement level.
- **Storage**: the durable graph store through the mutation gateway and the blob store for artifact bytes.
- **Testing**: crate unit tests and served Python tests under `tests/verification_artifacts/` (planned; design-gated).
- **Target Platform**: Linux x86_64 and aarch64.
- **Project Type**: library and server-handler crates composing existing served surfaces; no new served method at requirement level.
- **Performance Goals**: artifact ingest stays inside the bounded ingest commit budget of `MEDULLA-REPO-INGEST-R008`; the served reads answer inside the code-read budgets of `MEDULLA-REPO-INGEST-R809`.
- **Constraints**: the engine never spawns a verification toolchain; no laundering of a failing artifact into standing; mappings are declared data; no baseline files and no `--update-baseline` flag.
- **Scale/Scope**: the five leaf rows of `requirements.md`, all DESIGN-GATED; implementation sequencing is deferred to a later owner decision.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Artifact facts land in this engine's graph; no second store and no external fact source.
- **R-II. Every wait has a deadline**: pass. Artifact batches ride the existing bounded ingest paths; no new wait class.
- **R-III. Every row sets budgets and names a benchmark**: pass at requirement level. `R001` names the ingest commit budget; per-row budgets are restated at implementation planning, when the extractors are sized against the existing bench families.
- **R-IV. Crates are small, layered and cut over hard**: pass. The implementation plan inventories the owning crate before adding a module; the layer, sibling and facade rules of `scripts/check_crate_graph.py` apply.
- **Organization standards**: pass. Rows follow the spec standard and the wording standard.

## Project Structure

```text
crates/medulla-h-ingest-repository/src/    existing: the ingest surfaces artifact batches ride
crates/medulla-compute/src/parser/         existing: the structural-extractor precedent (tree_sitter_sql.rs)
crates/medulla-h-query-read/src/query/     existing: the served code reads the mapping edges feed
tests/verification_artifacts/              planned: the family's bound tests (design-gated)
```

Every new module is named at implementation planning behind the design gate; no file lands before the owner's sequencing decision.

## Phase 0: Research

No unknowns remain at requirement level: the reuse inventory, the receipts and standing seams and the code-graph side (`MEDULLA-REPO-INGEST-R012`) are recorded below; the output-format integration surface is declared, and the engine never spawns the toolchain (`MEDULLA-LEAN-JUSTIFICATION-R001`).

## Phase 1: Design

- **Owner.** Medulla's ingest handlers own artifact ingestion: `crates/medulla-h-ingest-repository` lowers artifact batches into typed artifacts. The connector owns check execution (`CONN-LEAN-MCP-R001`); the engine never spawns a verification toolchain (`MEDULLA-LEAN-JUSTIFICATION-R001`).
- **Cohesion.** One ingest route commits every artifact generation; no second artifact writer exists. Claim standing stays with the receipts surfaces (`MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-DECISION-ENGINE-R652.11`, `MEDULLA-LEAN-JUSTIFICATION-R007`); audit entries never grant standing.
- **Dependency direction.** The ingest handler sits above the declared extractors; the served reads sit above the graph; no handler crate calls a sibling handler crate (R-IV).
- **Interface depth.** A caller submits artifact bytes through the existing ingest surfaces and reads the typed artifacts and answers back; the served question shapes are the whole surface. The family adds no interface, trait or wrapper of its own; when un-gated, each declared extractor follows the structural-extractor precedent (`crates/medulla-compute/src/parser/tree_sitter_sql.rs`) and rides the commit path of `crates/medulla-h-ingest-repository/src/repository_index.rs`.
- **Special cases.** A failing or `sorry`-bearing artifact ingests as-is and never upgrades a standing; an unmapped symbol answers no-mapping-held; an empty artifact universe refuses; a new output format with no declared extractor refuses with the unsupported-format code.
- **State.** Durable state is the graph store and the blob store; artifact generations are keyed by the run's digests; identical bytes re-ingest to no change. No new state machine at requirement level.
- **Environment.** The unit and contract tests need no live verification toolchain, credential or model endpoint; the engine never spawns the toolchain.

### Architecture and design

Ingest path (design): artifact bytes → existing ingest surface → one declared structural extractor per output format (SQL-DDL precedent: `crates/medulla-compute/src/parser/tree_sitter_sql.rs` emits typed nodes beside the generic walker) → typed artifact nodes and edges in the same durable envelope discipline.

Read path (design): served code reads follow the existing mapping edges to declaration nodes and audit entries; absence answers as an explicit no-mapping-held report.

Interfaces (design): artifact node and edge shapes are declared at implementation planning against the existing graph vocabulary; no parallel proof vocabulary (the receipts surfaces stay authoritative for standing).

### Artifact shapes (design input)

The declared output format models the proof-bearing surface as three structures (the first integration surface is the one `MEDULLA-VERIFICATION-ARTIFACTS-R001` declares); the extractor turns each into typed artifacts:

- Obligations become obligation nodes: one per proof obligation the run states — theorem-statement reference, scope (unit or crate), discharge state. Scope and discharge state are facts about the run, never about graph standing.
- TCB audit-log entries become audit-entry nodes: the bounded surfaces a human reviews, keyed by entry digest and the run's digests; an entry records what the run assumed, not what the graph proves.
- Request bindings become binding edges: the run's scope — source roots, selected units — linked to the code symbols they cover, so an obligation answers back to the code it constrains.

A run's receipt ingests beside its artifacts: scope, compilation configuration, input digests, sandbox backend, stated assumptions and any taint flags. Taint stays visible: a receipt carrying a taint flag never answers as a clean proof, and no served read launders one (D3).

Proof terms are content-addressed references, never inline text: a proof term is stored as a sha256 digest plus a byte span into the ingested corpus (the `MEDULLA-REPO-INGEST-R012.2` discipline); the graph holds the reference, the blob store holds the bytes.

The family is output-format-generic: one declared extractor per format (D2). No row depends on any single verification tool's adoption — the sequencing gate is the owner's decision, not a tool's maturity.

### Reuse inventory (anti-sprawl)

- One ingest route: `IndexRepository`/`SourceIngest` (`MEDULLA-REPO-INGEST-R002`); no second artifact writer.
- One standing authority: `MEDULLA-DECISION-ENGINE-R652.10`/`R652.11` + `MEDULLA-LEAN-JUSTIFICATION-R007`; audit entries never grant standing.
- One proof-payload route for packs: `MEDULLA-LEAN-JUSTIFICATION-R005`; this family is not a second pack route.
- Digest-and-span discipline for content references: `MEDULLA-REPO-INGEST-R002.1.5` (the graph holds no document text) and `MEDULLA-REPO-INGEST-R012.2` (proof terms as digest + span).
- Edge identity: the `(source, target, relation_type)` triple of `MEDULLA-REPO-INGEST-R009.1`.
- Gate shapes: the empty-universe refusal of `tools/xtask/src/mint_lease_call_sites.rs` ("either the scan paths drifted or the feature was deleted"); the reviewed-ledger shape of `tools/xtask/src/integration_baseline.rs`.

### Decisions

- D1: Design-gated. No code ships for any row of this family until the owner's sequencing decision lands.
- D2: One declared structural extractor per output format; a new format is a new declared extractor row, never a silent fallback.
- D3: No laundering. A failing or sorry-bearing artifact stores as-is; standing stays with the receipts surfaces.
- D4: Mappings are declared data, never inferred from name similarity; absence reports no-mapping-held.
- D5: Gate discipline per `MEDULLA-VERIFICATION-ARTIFACTS-R005`: known-bad halves, stated universes, empty-universe refusal, ledger-not-ratchet.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row. No task may start before the owner's sequencing decision lands; when it lands, the rows deliver in ID order (artifact ingest, then audit entries, then bindings, then mappings, then gate discipline), each slice with its bound test.

## Complexity Tracking

None.

## Build contract

Spec-only PR: no build, no test run, no crate change. When un-gated, slices follow the repository delivery contract (one PR per slice, bound tests, no full-suite runs by delivery lanes).

## Production caller chain

Planned, not built: artifact batch → ingest surface → declared extractor → typed nodes/edges → served reads (`MEDULLA-VERIFICATION-ARTIFACTS-R001` to `R004`). The implementation naming pass binds each row to its exact caller chain before any code lands.

## Cross-repo seams

- Connector check execution and receipts: the connector owns check execution (`CONN-LEAN-MCP-R001`, scion-sdk owner) and this family ingests the run's outputs without ever spawning a toolchain (`MEDULLA-LEAN-JUSTIFICATION-R001`): [contracts/connector-check-execution.md](contracts/connector-check-execution.md).
- Transport of artifact batches: the governed batch surface (`SCION-SOURCE-INGEST-R004.13`) carries the artifact bytes and medulla owns the typed outcomes (`MEDULLA-VERIFICATION-ARTIFACTS-R001`): [contracts/artifact-batch-transport.md](contracts/artifact-batch-transport.md).
- Door and admission: arbora admits and routes the ingest writes and served reads this family composes (`ARBORA-OPS-R987`); the family adds no served method of its own at requirement level (`MEDULLA-VERIFICATION-ARTIFACTS-R004`): [contracts/door-admission.md](contracts/door-admission.md).
