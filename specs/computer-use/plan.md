# MEDULLA-COMPUTER-USE — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine becomes the system of record for computer-use sessions: every observation, action and approval of a session is recorded as an append-only graph entry with complete provenance, queryable by session, by state id and by approval through the existing authorized query path. Four measurement rows state the p50 and p95 caps of the evidence path's observe, act, verify and decide phases, taken from the baseline measurement record in [research.md](research.md). One served append method, one handler module, three record classes; no second store, no new crate.

## Technical Context

- **Language/Version**: Rust (edition 2021, the repository toolchain) with the Python test harness.
- **Primary Dependencies**: the existing crates only — `medulla-protocol-types` (the served method enum), `medulla-server-router` (served dispatch), `medulla-h-graph-gateway` (the gateway the handler rides), `medulla-work-types` (entry types), `medulla-core` (ontology modules), `medulla-kernel` (the sealed create-only guard), `medulla-mutation-types` (the sealed class registry), `medulla-h-query` (the query path).
- **Storage**: the one graph store of the engine (constitution R-I); the entries are graph records, committed through the existing mutation path; no second database, no table.
- **Testing**: the bound tests named per row under `tests/`, run with the repository's pytest harness; the phase-budget tests are measurement gates. On a host where the engine cannot build, the `-m no_engine` subset against a clean-main baseline comparison is the established precedent.
- **Target Platform**: Linux x86_64, the baseline host of the measurement record.
- **Project Type**: Cargo workspace with a Python test harness.
- **Performance Goals**: the phase caps of `MEDULLA-COMPUTER-USE-R001.1` to `MEDULLA-COMPUTER-USE-R001.4` (observe p50 270 ms / p95 300 ms; act p50 100 ms / p95 105 ms; verify p50 10 ms / p95 10 ms; decide p50 6200 ms / p95 12100 ms).
- **Constraints**: specs-only change; the repository is frozen for the release cut and this family lands after it; no new crate (constitution R-IV); the host blocks cargo, so the full Rust build is proven by the gate stages, not by a local build.
- **Scale/Scope**: one served append method variant, one new handler module, three record classes, four refusal codes; per-session entries bounded by the 64 KiB envelope bound and the fresh-sequence rule.

## Constitution Check

- R-I (the engine is native Rust and the only fact store): pass — the entries are graph records of the one Rust store, committed through the existing mutation path; no second store and no external database.
- R-II (every wait has a deadline): pass — no new wait exists; the admission checks run synchronously inside the existing transaction path, and the query is read-only over the existing path.
- R-III (every row sets budgets and names a benchmark): pass — `MEDULLA-COMPUTER-USE-R001.1` to `MEDULLA-COMPUTER-USE-R001.4` each state their p50 and p95 caps from the baseline record and name their bound measurement test; the record rows carry bounded shapes (the 64 KiB envelope bound, the fresh-sequence rule) and name their bound tests.
- R-IV (crates are small, layered and cut over hard): pass — no new crate; the handler joins the existing graph-ops layer of `medulla-h-graph-gateway`, the entry types join `medulla-work-types`, the sealed registration joins `medulla-mutation-types`; no dependency edge is added against the layer rule.

## Project Structure

New files:

- `crates/medulla-work-types/src/computer_use_evidence.rs` — the entry types of the three kinds.
- `crates/medulla-core/ontology/computer-use-v1.ttl` and `crates/medulla-core/ontology/computer-use-v1.shapes.ttl` — the record classes `:Observation`, `:Action`, `:Approval` and their shapes.
- `crates/medulla-h-graph-gateway/src/graph_ops/session_evidence.rs` — the handler: admission, recording and read-back, gateway-routed like the finance record handler.

Edited files:

- `crates/medulla-protocol-types/src/protocol/method/method_finish.rs` — the served `Method::AppendSessionEvidence` variant joins the `Method` enum (`crates/medulla-protocol-types/src/protocol/method/method_finish.rs:11`).
- `crates/medulla-mutation-types/src/sealed_record.rs` — the three record classes join `SEALED_RECORD_CLASSES` (`crates/medulla-mutation-types/src/sealed_record.rs:68`).
- `specs/README.md` — the family index line.

## Phase 0: Research

The unknowns and their resolutions are in [research.md](research.md).

## Phase 1: Design

- **Owner.** medulla owns the evidence: the engine records and serves the entries; the target surface, the run loop and the approval gating stay with their owning repositories and are linked by behaviour (see Cross-repo seams).
- **Cohesion.** one handler module (`session_evidence.rs`) owns admission, recording and read-back of the three entry kinds; the entry types stay in the work-types module beside the other entry types; no logic spreads into the router.
- **Dependency direction.** router → gateway → graph-ops handler → work-types and the kernel sealed guard; the handler sits in the gateway layer it already belongs to, so no edge is added against the layer rule.
- **Interface depth.** one new served method variant and one new handler module (`crates/medulla-h-graph-gateway/src/graph_ops/session_evidence.rs`, new), routed from the existing gateway (`crates/medulla-h-graph-gateway/src/graph_ops/gateway.rs:57`) and following the admission pattern of `crates/medulla-h-graph-gateway/src/graph_ops/finance_records.rs:115`; the three call sites are named by file.
- **Special cases.** an identical repeat of an entry is a dedup and stays one entry; a differing repeat of a recorded sequence refuses; an empty query answer is not an error; the decide phase is silent in the evidence path and any excess over its ceiling is attributable to surface queueing or transport.
- **State.** the entries are append-only graph records (the sealed create-only guard of `MEDULLA-DURABLE-KERNEL-R057`); the sequence number is the only per-session counter and it advances inside the existing transaction.
- **Environment.** no new environment, no new secret material, no host names; the tests run under the repository's existing pytest harness and the measurement tests under the validation wave.

## Phase 2: Task approach

Tasks follow the rows, producer first.

## Complexity Tracking

none

## Build contract

The change must pass, in this order:

1. The spec gate: `PIPELINES_READINESS_BLOCKING=1 pipelines-hook spec` with the cross-repo ID index set (the lane's `PIPELINES_SPEC_ID_INDEX`), exit 0.
2. Both pre-commit hook stages: `pre-commit run --config .config/pre-commit.yaml --from-ref origin/main --to-ref HEAD` and the same run with `--hook-stage pre-push`, exit 0.
3. The Python test subset: `uv run pytest tests -q -m no_engine` against a clean-main baseline comparison when the engine cannot build on the host (the established precedent); the full suite is proven by the gate stages.

Heavy commands run only through the validation wrapper; no hook is ever bypassed.

## Production caller chain

Served `Method::AppendSessionEvidence` → `dispatch_request_method_inner` (`crates/medulla-server-router/src/dispatch/router.rs:371`) → `try_handle_gateway` (`crates/medulla-h-graph-gateway/src/graph_ops/gateway.rs:57`) → `session_evidence.rs` (new), the admission checks ahead of the write. The effect boundary is the sealed create-only guard (`refuse_generic_sealed_write`, `crates/medulla-kernel/src/sealed_guard.rs:68`) over the sealed class registry; the read-back is the existing query path (`Method::Uql`, `crates/medulla-h-query/src/query/dispatch.rs:402`).

## Cross-repo seams

The approval decision shape is owned by the sibling door repository; the seam is one contract, cited by both sides:

- Approval evidence seam: provider `ARBORA-IDENTITY-R019.7` (the approval state machine that emits the decisions), consumer `MEDULLA-COMPUTER-USE-R001.7` (the entry that records the decision as emitted); the contract is [contracts/approval-seam.md](contracts/approval-seam.md).

The other cross-repo relationships — the target surface (observations, state ids, the stale-observation refusal), the run loop and the approval gating — are owned by the sibling repositories and linked by behaviour only; this plan names no row ID they do not define (the lane's REVIEW-NOTES and QUESTIONS record the follow-up).
