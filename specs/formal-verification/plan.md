# MEDULLA-FORMAL-VERIFICATION — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine's explicit state machines and pure kernels are modelled under one pinned prover toolchain, re-checked by the touched-proof gate, and bound to the code they cover by content hash. This family adds the proof infrastructure (toolchain pin, proof registry, touched-proof gate, differential oracle, float-bound discipline, bounded repair loop, statechart generator) and states the proof obligations of the quantum, geometry and time-series kernels. Rust stays the production code; a proof proves a model of the Rust and never replaces it.

## Technical Context

- **Language/Version**: Rust (workspace) for the runner and registry; Lean 4 models under the pinned toolchain; Python 3 for the CI scripts.
- **Primary Dependencies**: the pinned prover toolchain and its library cache (external, fetched out-of-band); the `ProverBackend` port of `crates/medulla-prover` (cited, not re-specified).
- **Storage**: one proof registry table recording one verdict per model check (model path, content hash, toolchain digest, verdict).
- **Testing**: pytest under `tests/formal/` (planned) bound per row, plus the toolchain's own check runs in CI.
- **Target Platform**: Linux CI runners (x86_64 and arm64); models check under the pinned toolchain.
- **Project Type**: library plus CI tooling inside the medulla workspace.
- **Performance Goals**: one model check stays at or below 900 s wall clock and 8 GiB resident memory (the Budget clause of every row).
- **Constraints**: the served engine never spawns the toolchain; no second prover port; no second registry; every row names a Budget and a Benchmark (constitution R-III).
- **Scale/Scope**: the declared machine set of `crates/medulla-statechart`, the modelled pure kernels, and the three capability-family models named by the children.

## Constitution Check

- R-I (one owner per capability): pass — the family owns the proof infrastructure and cites the prover port and the budget family of `MEDULLA-LEAN-JUSTIFICATION` by ID; no duplicated authority.
- R-II (dependency direction): pass — the new runner and registry depend inward on existing crates; the models depend on nothing; nothing in the served engine depends on the models.
- R-III (budgets and benchmarks): pass — every row names a Budget (the check knob and its fixed default) and a Benchmark (the planned thresholds file with the baseline recorded on first run).
- R-IV (test layout): pass — every bound test lives under `tests/formal/` (planned) and names its row.

## Project Structure

- `formal/toolchain.toml` (planned): the release pin and the library cache digest.
- `formal/models/` (planned): one model file per modelled subsystem, including `quantum.lean`, `geometry.lean` and `time_series.lean`.
- `crates/medulla-prover/src/proof_check.rs`, `proof_registry.rs`, `trace_validate.rs`, `oracle.rs`, `proof_repair.rs` (planned): the check runner, registry, trace validator, oracle harness and repair loop.
- `scripts/check_touched_proofs.py`, `scripts/check_float_bounds.py`, `scripts/export_statecharts.py` (planned): the touch-set gate, the float discipline scan and the statechart generator.
- `tests/formal/` (planned): one bound test per row.
- `.github/workflows/ci.yml` (planned): the `formal-proofs` job.

## Phase 0: Research

The unknowns and their resolutions are in [research.md](research.md).

## Phase 1: Design

- **Owner.** The formal-verification family owns the pin, the registry, the gate, the oracle, the discipline scan, the repair loop and the generator; `MEDULLA-LEAN-JUSTIFICATION` owns the `ProverBackend` port and the budget counter family; `MEDULLA-DURABLE-KERNEL` owns the trace ring and the tsdb kernels.
- **Cohesion.** One crate extension (`crates/medulla-prover`), one scripts directory and one model tree; no second registry, no second backend, no second counter.
- **Dependency direction.** The gate and the registry depend on the pin; the capability models depend on the registry; nothing in the served engine depends on the models.
- **Interface depth.** The check runner exposes one function (check a model under the pin) and the registry exposes one query (the state of a model); the scripts are thin callers of those two.
- **Special cases.** The empty touch set (a proof-free change) records and makes no call; the rollup row carries the family Depends; a retired child is ignored by the coverage analysis.
- **State.** The registry is the only state; every other artifact is declared data or a recorded verdict.
- **Environment.** CI runners fetch the pinned toolchain and cache out-of-band; there is no served method and no tenant scope.

## Phase 2: Task approach

Tasks follow the rows, producer first: the pin and the registry land before the gate, the gate before the oracle and the discipline checks, and the capability-family models last.

## Complexity Tracking

none

## Build contract

The change must pass: the spec gate (`PIPELINES_READINESS_BLOCKING=1 pipelines-hook spec` from the repo root), the repo gates (build, clippy, fmt, the test suite with at most two workers), the touched-proof gate once the first model lands, and the no-duplicate-authority check (one prover port, one registry, one gate).

## Production caller chain

Planned: the `formal-proofs` CI job (planned, `.github/workflows/ci.yml`) is the entry point; the served engine has no caller — this family adds no served method and the engine spawns no toolchain at runtime.

### Withdrawn verification evidence

- `MEDULLA-FORMAL-VERIFICATION-R001`: The row was named by a commit that filed or progressed it without landing the proof its tests name; acceptance stays open until those planned tests are written and bound.

## Cross-repo seams

- Receipt: MEDULLA-FORMAL-VERIFICATION-R001.12 consumes CONN-LEAN-MCP-R001 (contracts/receipt-use.md).
