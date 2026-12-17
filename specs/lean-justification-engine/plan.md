# MEDULLA-LEAN-JUSTIFICATION — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

A claim in the epistemic layer whose content is a reviewed formalization can carry machine-checked justification. The engine gains one prover-backend port with exactly one adapter — a lean-mcp client adapter: the engine never spawns the Lean toolchain; check execution is the connector's `lean_check` tool through the arbora door (`CONN-LEAN-MCP-R001`). The live caller is the served `Method::JustifyClaim` (`crates/medulla-h-sparql/src/rdf/justification.rs`); the existing owners reused are the R006 proof contract (`crates/medulla-types/src/proof.rs`), the served proof surface (`WITH PROOF`, `MEDULLA-FEDERATED-QUERY-R068`), the derivation budget family (`StepMeter`, `crates/medulla-reasoner/src/owl/budget.rs`), the receipt surface (`MEDULLA-DECISION-ENGINE-R652.10`, `crates/medulla-decision-statistical-types/src/claims.rs`) and the single-writer claim state (`MEDULLA-DECISION-ENGINE-R652.3`). Every justification lands as a `ProofReceipt` through `Claims::RecordEvidence`; the R006 `Proof` is a derived view served `WITH PROOF`. Reuse candidates found by searching the code first: the R608 reasoning-method recipe for the served arm, the `MEDULLA_OPENLINEAGE_URL` outbound-env pattern for the door endpoint, and the landed receipt types of the decision-statistical layer (re-anchored, never mirrored).

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain of `rust-toolchain.toml`; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: the workspace crates named in the Project Structure section; `ureq` for the one outbound door call (already linked by the workspace); the lean-mcp connector behind the arbora door. No Lean toolchain at engine build or run time.
- **Storage**: none new. The recorded receipt rides the existing evidence path (the claim statechart store, `MEDULLA-DECISION-ENGINE-R652.3`); the engine stores no proof, no receipt mirror and no toolchain state.
- **Testing**: Rust unit tests per crate (fake transport doubles), the served Rust dispatch tests, and served Python tests under `tests/reasoning/` and `tests/packs/` (stub HTTP door); the levels each row names.
- **Target Platform**: Linux x86_64 and aarch64 hosts; the engine runs no Lean process, so the proof workload lives on the connector host.
- **Project Type**: library crates plus one server handler arm.
- **Performance Goals**: the justification pass is per-claim and metered, not a hot path; `reasoning.prover_max_steps` bounds it (default 10_000, bounds 0..=1_000_000).
- **Constraints**: the engine never spawns `lean` or `lake`; the port has exactly one adapter; one receipt type (one anchor, no mirror); the refusal vocabulary stays closed; every failure fails closed and serves prior state; a failing or sorry receipt travels as a receipt, never as a proof.
- **Scale/Scope**: 7 leaf rows over 3 user stories; one served method, one port, one transport seam, one landing path.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Every row lands in a Rust crate; the recorded receipt rides the existing evidence path and the engine adds no second store.
- **R-II. Every wait has a deadline**: pass. The connector's `LEAN_TIMEOUT_S` caps one tool check, the engine transport applies its own bounded request timeout, and the orchestration rides the metered `StepMeter` family; the port is check-only.
- **R-III. Every row sets budgets and names a benchmark**: pass. The justification work is metered through the one derivation-step budget family (`reasoning.prover_max_steps`); the named proofs are the bound tests of each row (the served journey tests are the L4 proofs); the path adds no new nightly bench group because it is a per-claim check, metered like the completion's derived facts.
- **R-IV. Crates are small, layered and cut over hard**: pass. `medulla-prover` is a layer-5 crate depending only downward (`medulla-types`, the reasoner budget family); the receipt re-anchor follows the dependency direction (the query layer cannot reach the decision-statistical-types layer, so the type sits at the shared lower anchor) and adds no edge against the layers.
- **Organization standards**: pass. Rows follow the spec standard, the ecosystem boundaries (the connector owns the checker side) and the wording standard; no public file names a host, a private path or an internal tool.

## Project Structure

```text
crates/medulla-prover/src/port.rs                                  new: ProverBackend port, CheckRequest, refusal codes, single-adapter registry
crates/medulla-prover/src/lean_adapter.rs                          new: the lean-mcp client adapter, LeanCheckTransport seam, production door transport
crates/medulla-prover/src/dispatch.rs                              new: pure decidability dispatch
crates/medulla-prover/src/proof_payload.rs                         new: pack proof-payload verification
crates/medulla-prover/Cargo.toml                                    new: layer-5 crate, depends only downward
crates/medulla-types/src/proof.rs                                  existing R006 anchor: receives the receipt re-anchor (R007)
crates/medulla-decision-statistical-types/src/claims.rs            existing: Evidence; re-exports the receipt types
crates/medulla-query-types/src/justify_wire.rs                     new: JustifyClaim wire (content + result)
crates/medulla-h-sparql/src/rdf/justification.rs                   new: the JustifyClaim handler
crates/medulla-h-admin-schema/src/admin/connector_pack/import/validation.rs  existing: proof-payload check beside check_pack_ontology
crates/medulla-reasoner/src/owl/budget.rs                          existing: StepMeter/DerivationBudget family
crates/medulla-work-types/src/scheduler_config.rs                  existing: reasoning.prover_max_steps knob
crates/medulla-capabilities/src/error_routing.rs                    existing: the four refusal codes
tests/reasoning/test_lean_justification_served.py                  new: served justification journey (stub door)
tests/packs/test_proof_payload_import.py                           new: served pack-import journey (stub door)
```

## Phase 0: Research

The connector boundary questions (client-adapter semantics, receipt landing, checker-vocabulary pinning, sorry-as-receipt, time-bound layering) and the open dependency-direction finding are recorded with their resolutions in [research.md](research.md).

## Phase 1: Design

The eight rules below bind every row.

1. **One port, one client adapter (`MEDULLA-LEAN-JUSTIFICATION-R001`).** The engine gains one `ProverBackend` port with exactly one adapter — a lean-mcp client. The engine never spawns the toolchain; execution is `lean_check` through the arbora door. A second backend registration is a build-time refusal.
2. **Artifact ownership stays with the connector.** The engine holds references to the connector workspace's check target (project directory, file, declaration — the `lean_check` arguments) and passes them through unchanged. Engine-written Lean source inside the connector workspace violates ownership; a connector bare statement-plus-artifact check is a separate capability.
3. **The receipt is canonical (`MEDULLA-LEAN-JUSTIFICATION-R007`).** Every justification lands as a `ProofReceipt` through `Claims::RecordEvidence` (`MEDULLA-DECISION-ENGINE-R652.10`; single writer `R652.3`). The R006 `Proof` is a derived view served `WITH PROOF` (`MEDULLA-FEDERATED-QUERY-R068`); a proof is never stored where a receipt is not recorded.
4. **One receipt type, one anchor (`MEDULLA-LEAN-JUSTIFICATION-R007`).** `ProofReceipt`/`ProofVerdict` sit at `crates/medulla-types/src/proof.rs` beside the R006 proof contract and are re-exported from `crates/medulla-decision-statistical-types/src/claims.rs`. The query-layer wire carries the same type; a mirrored receipt type would be a second wire shape.
5. **The checker vocabulary is pinned; the connector is the sole axiom source (`MEDULLA-LEAN-JUSTIFICATION-R007`).** `checker_id` validates against `PROOF_CHECKER_IDS = {"lean4"}`; drift refuses `PROOF_RECEIPT_INVALID`. The receipt's axioms are the connector's `#print axioms` output; no fabricated axiom fixture exists, and only the connector's real axioms ever ground standing — the standing rule (`MEDULLA-DECISION-ENGINE-R652.11`) decides every case.
6. **Sorry travels as a receipt (`MEDULLA-LEAN-JUSTIFICATION-R007`).** A sorry-marked proof records as its failing receipt (`verdict: fail`, `has_sorry: true`), standing `unproven`; `PROOF_DIGEST_MISMATCH` stays reserved for actual digest mismatches.
7. **Time bounds stay at their layers; the vocabulary stays closed (`MEDULLA-LEAN-JUSTIFICATION-R004`, `-R007`).** The connector's `LEAN_TIMEOUT_S` caps one tool check; the engine meters through the one `StepMeter` family. `CHECK_TIMEOUT`, toolchain refusals and an unreachable door map to `PROVER_UNAVAILABLE`; tool-level connector refusals pass through unchanged; budget exhaustion stays `PROVER_BUDGET_EXCEEDED`.
8. **`JustifyClaim` stays engine-internal (`MEDULLA-LEAN-JUSTIFICATION-R007`).** No arbora operation row is filed until a served consumer emerges; the door carries `lean_check`, not the justification method.

Design answers:

- **Owner.** Medulla. The port, the client adapter, the dispatch and the payload verification live in `crates/medulla-prover`; the served handler in `crates/medulla-h-sparql/src/rdf/justification.rs`; the receipt types anchor at `crates/medulla-types/src/proof.rs` with the evidence surface re-exporting them. Receipt validation and standing are owned by `MEDULLA-DECISION-ENGINE` (`R652.10`, `R652.11`, `R652.3`); the check tool and the receipt fields by `CONN-LEAN-MCP` (`R001`); the proof shape and the served surface by `MEDULLA-FEDERATED-QUERY` (`R006`, `R068`).
- **Cohesion.** One crate (`medulla-prover`) holds the whole justification source: port, client adapter, dispatch, payload verification. The receipt stays at its evidence anchor and the wire at its wire anchor; the epistemic layer keeps the classes. No second justification stack and no parallel proof surface exist.
- **Dependency direction.** `medulla-prover` points down to `medulla-types` and the reasoner budget family only. The query wire (`medulla-query-types`) carries the receipt type from `medulla-types` — the query layer cannot reach the decision-statistical-types layer, because that crate depends on the query layer — so the receipt re-anchors at the shared lower anchor instead of mirroring. The handler crate points to the prover crate. No cycle, no new edge against the layers.
- **Interface depth.** Few entry points: one served method (`JustifyClaim`, engine-internal), one port (`ProverBackend`), one transport seam (`LeanCheckTransport`), one landing path (`Claims::RecordEvidence`). The adapter adds no second execution route and the handler writes nothing.
- **Special cases.** Each special case is one documented mapping, not a parallel path: a failing or sorry receipt surfaces as a result (recorded as-is, standing `unproven`) instead of a refusal; tool-level connector refusals pass through as the connector's own typed errors; an absent pin or door endpoint refuses `PROVER_UNAVAILABLE` before any door call; a stale generation refuses `PROOF_GENERATION_STALE`.
- **State.** The justification handler keeps no state between calls and writes nothing. Durable state is the recorded receipt (evidence path, single writer `MEDULLA-DECISION-ENGINE-R652.3`) and the derived standing (`MEDULLA-DECISION-ENGINE-R652.11`). The engine stores no proof and no toolchain state.
- **Environment.** Two environment controls, both operational and neither a stored field: `MEDULLA_LEAN_DOOR_URL` (the arbora-door endpoint; absent refuses `PROVER_UNAVAILABLE`) and `MEDULLA_LEAN_TOOLCHAIN_PIN` (the deployment pin, verified against the receipt's trimmed `toolchain_version`; absent refuses every check). The knob `reasoning.prover_max_steps` meters the orchestration through the existing family.

Data entities are in [data-model.md](data-model.md). The shortest served proof is in [quickstart.md](quickstart.md). Each seam to another repository has a document in `contracts/`.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row, producer first: the port and the client adapter precede the handler; the receipt re-anchor and the checker pin precede the wire reshape that carries the receipt; the payload verification follows the adapter. Every task names its bound test. Tasks of different rows run in parallel only where they touch different files; the generated contract models are edited by one task in series.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression; `scripts/check_crate_graph.py` keeps `medulla-prover` a layer-5 crate with no upward edge.
- `scripts/check_generated_parity.py` passes: the receipt is one type (no mirror), and the reshaped wire fields carry Python model defaults where the Rust fields carry `serde(default)`.
- The engine spawns no `lean` or `lake` process: the no-duplicate-authority check names one prover port, one client adapter, one receipt type, one proof shape (`MEDULLA-FEDERATED-QUERY-R006`), one budget counter family and one retraction authority (`MEDULLA-DECISION-ENGINE-R034`).
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings; `scripts/check_public_specs.py` exits 0.
- Every bound test of a row stays bound: the row's Test cell and the `test-spec.md` entry name the same `path::name`.

## Production caller chain

- Served justification: the `Method::JustifyClaim` arm (registered beside the R608 reasoning methods in `crates/medulla-protocol-types/src/protocol/method/method_05.rs`) → `try_handle` (`crates/medulla-h-sparql/src/rdf/dispatch.rs`) → `handle_justify_claim` (`crates/medulla-h-sparql/src/rdf/justification.rs`, new) → `dispatch` (`crates/medulla-prover/src/dispatch.rs`, new) → `ProverBackend::check` → the lean-mcp client adapter → `LeanCheckTransport` → `lean_check` through the arbora door (`CONN-LEAN-MCP-R001`) → receipt → `JustifyClaimResult`.
- Landing: consumer → `Method::Claims` `RecordEvidence` arm (`crates/medulla-server-router/src/dispatch/router/decision_plane.rs`) → `handle_claims` (`crates/medulla-h-decide-commit/src/decide/claims.rs`) → `Evidence::check` (`crates/medulla-decision-statistical-types/src/claims.rs`, the `R652.10` validation with the `R007` pin) → the `record_evidence` statechart event → `proof_standing` on every read (`crates/medulla-epistemic/src/claims.rs`).
- Pack import: `ConnectorPack.Import` → `verify_proof_payload_imports` (`crates/medulla-h-admin-schema/src/admin/connector_pack/import/validation.rs`) → `medulla_prover::verify_proof_payloads` (`crates/medulla-prover/src/proof_payload.rs`, new) → `ProverBackend::check_batch` → the same adapter and door.
- Obsolete paths to delete: the elan toolchain probe and the batched kernel invocation of the first-cut adapter in `crates/medulla-prover/src/lean_adapter.rs` (the spawn path that runs `lean` as a child process); the reshape removes them and nothing else calls them.

## Cross-repo seams

- lean-mcp: `CONN-LEAN-MCP-R001` owns the `lean_check` tool and the seven receipt fields; the engine side is `MEDULLA-LEAN-JUSTIFICATION-R001` and the seam row `MEDULLA-LEAN-JUSTIFICATION-R007`. The arbora door routes the call to the connector and files no operation row — the justification method stays engine-internal (`MEDULLA-LEAN-JUSTIFICATION-R007` rule 7); an operation row and error mapping are filed only when a served consumer emerges. Document: [contracts/lean-check-receipt-seam.md](contracts/lean-check-receipt-seam.md).
- Network check: MEDULLA-LEAN-JUSTIFICATION-R009.1 consumes CONN-LEAN-MCP-R033 (contracts/network-check.md).
