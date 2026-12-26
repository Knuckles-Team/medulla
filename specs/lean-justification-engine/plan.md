# MEDULLA-LEAN-JUSTIFICATION — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

A claim in the epistemic layer whose content is a reviewed formalization can carry machine-checked justification. Proof checking is a worker job: `Method::JustifyClaim` and pack import enqueue a `ProofCheck` job on the one analytics job store and return at once; a checker worker registered on a host that declares `proof_check` pulls it, runs the connector's check (`CONN-LEAN-MCP-R001`) and submits a receipt. The engine accepts the receipt only from that admitted worker and only when it binds to the job's statement digest, declaration, elaborated type digest and the engine's own pinned toolchain. The engine never calls out: arbora depends on medulla, never the reverse. One predicate, `ProofReceipt::is_proven`, decides proof binding and standing. Every request and every receipt is audited. Reused owners: the job plane (`crates/medulla-jobs`, `crates/medulla-handler-jobs`: lease, fencing, stage, publish, worker registry and host capability declaration), the R006 proof contract (`crates/medulla-types/src/proof.rs`), `WITH PROOF` (`MEDULLA-FEDERATED-QUERY-R068`), the derivation budget family (`StepMeter`), the receipt surface (`MEDULLA-DECISION-ENGINE-R652.10`) and the single-writer claim state (`MEDULLA-DECISION-ENGINE-R652.3`).

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain of `rust-toolchain.toml`; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: the workspace crates named in the Project Structure section. No HTTP client in `medulla-prover`, no Lean toolchain at engine build or run time; a checker worker built on the lean-mcp connector runs out-of-band.
- **Storage**: none new. The proof-check job rides `jobs.redb`; the recorded receipt rides the existing evidence path (`MEDULLA-DECISION-ENGINE-R652.3`); audit records ride the existing audit chain.
- **Testing**: Rust unit tests per crate, handler tests over a test job store, and served Python tests under `tests/reasoning/` and `tests/packs/` that play the checker worker; the levels each row names.
- **Target Platform**: Linux x86_64 and aarch64 hosts; the engine runs no Lean process, so the proof workload lives on the connector host.
- **Project Type**: library crates, one job kind, one worker op and one server handler.
- **Performance Goals**: a request returns after one job-store transaction; the pass is metered, `reasoning.prover_max_steps` bounds it (default 10_000, bounds 0..=1_000_000).
- **Constraints**: the engine never spawns `lean` or `lake` and never calls out; one job queue; one receipt type (one anchor, no mirror); one predicate; the refusal vocabulary stays closed; every failure fails closed and serves prior state; a failing or sorry receipt travels as a receipt, never as a proof.
- **Scale/Scope**: 10 leaf rows over 3 user stories; one served method, one job kind, one worker op, one landing path.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Every row lands in a Rust crate; the recorded receipt rides the existing evidence path and the engine adds no second store.
- **R-II. Every wait has a deadline**: pass. No engine thread waits on a checker; the worker lease and the attempt count bound a check.
- **R-III. Every row sets budgets and names a benchmark**: pass. The justification work is metered through the one derivation-step budget family (`reasoning.prover_max_steps`); the named proofs are the bound tests of each row (the served journey tests are the L4 proofs); the path adds no new nightly bench group because it is a per-claim check, metered like the completion's derived facts.
- **R-IV. Crates are small, layered and cut over hard**: pass. `medulla-prover` is a layer-5 crate depending only downward (`medulla-types`, `medulla-work-types`, the reasoner budget family); the receipt re-anchor follows the dependency direction (the query layer cannot reach the decision-statistical-types layer, so the type sits at the shared lower anchor) and adds no edge against the layers.
- **Organization standards**: pass. Rows follow the spec standard, the ecosystem boundaries (the connector owns the checker side) and the wording standard; no public file names a host, a private path or an internal tool.

## Project Structure

```text
crates/medulla-types/src/proof.rs                                  existing: ProofReceipt binding fields, is_passing, is_proven, PROOF_STANDARD_AXIOMS
crates/medulla-prover/src/job.rs                                   new: ToolchainPin, proof_check_job, admit_receipt
crates/medulla-prover/src/port.rs                                  existing: refusal vocabulary, bind_proof; the backend port and registry are deleted
crates/medulla-prover/src/lean_adapter.rs                          deleted: the outbound door transport
crates/medulla-prover/src/dispatch.rs                              existing: pure decidability dispatch
crates/medulla-prover/src/proof_payload.rs                         existing: pack proof-payload digest verification
crates/medulla-work-types/src/jobs.rs                              existing: JobKind::ProofCheck, JobOp::WorkerProofReceipt
crates/medulla-decision-types/src/decision/statistical/placement.rs existing: HeavyCapability::ProofCheck
crates/medulla-handler-jobs/src/jobs/proof_check.rs                      new: JustifyClaim enqueue, receipt admission, audit
crates/medulla-epistemic/src/claims.rs                             existing: standing delegates to is_proven
crates/medulla-query-types/src/justify_wire.rs                     existing: JustifyClaimResult {claim_id, job_id, statement_digest}
crates/medulla-handler-sparql/src/rdf/justification.rs                   deleted: the arm moves to the jobs router arm
crates/medulla-handler-admin-pack-validation/src/admin/connector_pack/import/validation.rs  existing: payload verification and enqueue
crates/medulla-capabilities/src/domains/query.rs                   existing: JustifyClaim mutates, JobsRedb, audited
crates/medulla-capabilities/src/error_routing.rs                   existing: the PROOF_ families
tests/reasoning/test_lean_justification_served.py                  existing: served journey with a test worker
tests/packs/test_proof_payload_import.py                           existing: served pack-import journey
```

## Phase 0: Research

The connector boundary questions (client-adapter semantics, receipt landing, checker-vocabulary pinning, sorry-as-receipt, time-bound layering) and the open dependency-direction finding are recorded with their resolutions in [research.md](research.md).
No unknowns remain in the engine: the direction (the engine never calls out; a worker pulls), receipt admission and binding, the one predicate and the audit were decided by the owner (2026-12-09). The connector rows that produce the type digest, the toolchain digest and the run id are open on the lean-mcp side.

## Phase 1: Design

1. **Pull, never push (`MEDULLA-LEAN-JUSTIFICATION-R001`).** The engine enqueues a `ProofCheck` job and returns; a checker worker pulls it through the existing job plane. The engine holds no outbound transport.
2. **Admission and binding (`MEDULLA-LEAN-JUSTIFICATION-R012`).** A receipt is accepted only from the worker that holds the job's lease, whose principal holds `analytics:worker` and whose registered host declares `proof_check`, and only when it binds to the job's statement digest, declaration, elaborated type digest and the engine's own pin.
3. **One predicate (`MEDULLA-LEAN-JUSTIFICATION-R009`).** `ProofReceipt::is_proven` decides binding and standing, the axiom rule included.
4. **Audit (`MEDULLA-LEAN-JUSTIFICATION-R010`).** Every request and every receipt leaves one operation-audit record.
5. **The receipt is canonical, one type, pinned vocabulary, sorry as a receipt (`MEDULLA-LEAN-JUSTIFICATION-R007`).**
6. **Landing by reference (`MEDULLA-LEAN-JUSTIFICATION-R003`).** A consumer records the receipt by job reference; no caller-supplied receipt lands.

Design answers:

- **Owner.** Medulla owns the job, the admission, the predicate and the audit; the connector owns the checker worker (`CONN-LEAN-MCP`).
- **Cohesion.** `medulla-prover` holds the pure parts (dispatch, the job spec, receipt admission, payload verification); `medulla-handler-jobs` holds the served parts on the existing job plane.
- **Dependency direction.** The engine depends on no connector and no door; the worker depends on the engine's job surface.
- **Interface depth.** One request method, one job kind, one worker op, one landing field (`proof_job`).
- **Special cases.** A failing or `sorry` receipt that binds is accepted and publishes with no proof; a refused receipt changes no job state; a pack payload is never a justification at import.
- **State.** The job record, the recorded receipt and the audit chain; standing is derived on every read.
- **Environment.** One control: `MEDULLA_LEAN_TOOLCHAIN_PIN`, the engine's pinned toolchain record.

Data entities are in [data-model.md](data-model.md). The shortest served proof is in [quickstart.md](quickstart.md). Each seam to another repository has a document in `contracts/`.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row, producer first: the predicate and the receipt contract precede the job path; the job path precedes pack import and landing. Every task names its bound test. Tasks of different rows run in parallel only where they touch different files; the generated contract models are edited by one task in series.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression; `scripts/check_crate_graph.py` keeps `medulla-prover` a layer-5 crate with no upward edge.
- `scripts/check_generated_parity.py` passes: the receipt is one type (no mirror), and the reshaped wire fields carry Python model defaults where the Rust fields carry `serde(default)`.
- The engine spawns no `lean` or `lake` process: no HTTP client in `medulla-prover`; the no-duplicate-authority check names one job queue, one receipt type, one predicate, one proof shape (`MEDULLA-FEDERATED-QUERY-R006`), one budget counter family and one retraction authority (`MEDULLA-DECISION-ENGINE-R034`).
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings; `scripts/check_public_specs.py` exits 0.
- Every bound test of a row stays bound: the row's Test cell and the `test-spec.md` entry name the same `path::name`.

## Production caller chain

- Served justification: the `Method::JustifyClaim` arm (registered beside the R608 reasoning methods in `crates/medulla-protocol-types/src/protocol/method/method_05.rs`) → `try_handle` (`crates/medulla-handler-sparql/src/rdf/dispatch.rs`) → `handle_justify_claim` (`crates/medulla-handler-sparql/src/rdf/justification.rs`, new) → `dispatch` (`crates/medulla-prover/src/dispatch.rs`, new) → `ProverBackend::check` → the lean-mcp client adapter → `LeanCheckTransport` → `lean_check` through the arbora door (`CONN-LEAN-MCP-R001`) → receipt → `JustifyClaimResult`.
- Landing: consumer → `Method::Claims` `RecordEvidence` arm (`crates/medulla-server-router/src/dispatch/router/decision_plane.rs`) → `handle_claims` (`crates/medulla-handler-decide-commit/src/decide/claims.rs`) → `Evidence::check` (`crates/medulla-decision-memory-types/src/claims.rs`, the `R652.10` validation with the `R007` pin) → the `record_evidence` statechart event → `proof_standing` on every read (`crates/medulla-epistemic/src/claims.rs`).
- Pack import: `ConnectorPack.Import` → `verify_proof_payload_imports` (`crates/medulla-handler-admin-pack-validation/src/admin/connector_pack/import/validation.rs`) → `medulla_prover::verify_proof_payloads` (`crates/medulla-prover/src/proof_payload.rs`, new) → `ProverBackend::check_batch` → the same adapter and door.
- Obsolete paths to delete: the elan toolchain probe and the batched kernel invocation of the first-cut adapter in `crates/medulla-prover/src/lean_adapter.rs` (the spawn path that runs `lean` as a child process); the reshape removes them and nothing else calls them.
- Request: `Method::JustifyClaim` → the jobs router arm (`crates/medulla-server-router/src/dispatch/router/control_plane.rs`) → `proof_check::handle_justify_claim` → `dispatch` → `proof_check_job` → `JobStore::submit_batch` → audit.
- Receipt: `AnalyticsJob{WorkerProofReceipt}` → `medulla_handler_jobs::jobs::handle` → `proof_check::handle_worker_proof_receipt` → `registered_host_declaration` → `admit_receipt` → stage and publish → audit.
- Landing: consumer → `Method::Claims` `RecordEvidence{proof_job}` → `handle_claims` → the succeeded job's receipt → `record_evidence` → `proof_standing` → `is_proven`.
- Pack import: `ConnectorPack.Import` → `verify_proof_payload_imports` → `verify_proof_payloads` → `proof_check_job` → `JobStore::submit_batch`.
- Obsolete paths to delete: `crates/medulla-prover/src/lean_adapter.rs`, the `ProverBackend` port, `ProverRegistry`, `production_backend`, `LEAN_DOOR_URL_ENV`, the `ureq` dependency of `medulla-prover`, and `crates/medulla-handler-sparql/src/rdf/justification.rs`.

### 3.3.7 hardening decisions

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R008.1 -->
- MEDULLA-LEAN-JUSTIFICATION-R008.1: the edge theorem models the standing as a pure function of a bound hash and a current hash over the existing `proof_standing`, bound to its source files by `covers`; a model that re-states the whole claims store was rejected as too large to keep in step with the code.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R008.1 -->

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R008.2 -->
- MEDULLA-LEAN-JUSTIFICATION-R008.2: the answers theorem has a two-constructor `Standing` so that a downgrade to a refuted state is not expressible, which is stronger than a negative test; a three-valued standing with a `refuted` constructor was rejected because the engine never grants it from a missing proof.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R008.2 -->

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R012 -->
- MEDULLA-LEAN-JUSTIFICATION-R012: the five bindings run in one fixed order inside one function so the first failure names the code, and the pin is read from the engine; accepting the receipt's own toolchain digest was rejected because a worker could then name any toolchain.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R012 -->

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R009 -->
- MEDULLA-LEAN-JUSTIFICATION-R009: the predicate lives in `medulla-types` beside the receipt so the claims, binding and listing paths call one function; keeping a copy of the axiom list in the claims crate was rejected because three predicates already disagreed before this row.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R009 -->

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R010 -->
- MEDULLA-LEAN-JUSTIFICATION-R010: the audit helper hashes identifiers and digests and never the statement, so the chain holds no theorem text; auditing only accepted answers was rejected because a refused receipt is the evidence of a misbehaving worker.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R010 -->

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R011.1 -->
- MEDULLA-LEAN-JUSTIFICATION-R011.1: the parser takes the connector's text from the design event and the engine does no call, because the engine never reaches the connector (R001); keeping a second tool call in a door transport was rejected as the outbound path R001 deletes.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R011.1 -->

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R011.2 -->
- MEDULLA-LEAN-JUSTIFICATION-R011.2: the level rides an optional field of the existing `Evidence` struct, which is a struct and not an enum, so there is no second store and no variant to add; a separate network-claim table was rejected as a second evidence path.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R011.2 -->

<!-- frag:MEDULLA-LEAN-JUSTIFICATION-R011.3 -->
- MEDULLA-LEAN-JUSTIFICATION-R011.3: the set is the pin plus an operator list read once at start, and a receipt for a new job must still carry the pin; letting the set grow from received receipts was rejected because a worker could widen its own acceptance.
<!-- /frag:MEDULLA-LEAN-JUSTIFICATION-R011.3 -->

## Cross-repo seams

- lean-mcp: the checker worker, the elaborated type digest and its rendering, the toolchain digest and the run id are `CONN-LEAN-MCP` rows; the engine side is `MEDULLA-LEAN-JUSTIFICATION-R012`. Also, `CONN-LEAN-MCP-R001` owns the `lean_check` tool and the seven receipt fields; the engine side is `MEDULLA-LEAN-JUSTIFICATION-R001` and the seam row `MEDULLA-LEAN-JUSTIFICATION-R007`. The arbora door routes the call to the connector and files no operation row — the justification method stays engine-internal (`MEDULLA-LEAN-JUSTIFICATION-R007` rule 7); an operation row and error mapping are filed only when a served consumer emerges. Document: [contracts/lean-check-receipt-seam.md](contracts/lean-check-receipt-seam.md).
- Network check: MEDULLA-LEAN-JUSTIFICATION-R011.1 consumes CONN-LEAN-MCP-R033 (contracts/network-check.md).
