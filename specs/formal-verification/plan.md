# MEDULLA-FORMAL-VERIFICATION — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine's explicit state machines and pure kernels are modelled under one pinned prover toolchain, re-checked by the touched-proof gate, and bound to the code they cover by content hash. This family adds the proof infrastructure (toolchain pin, proof registry, touched-proof gate, differential oracle, float-bound discipline, bounded repair loop, statechart generator) and states the proof obligations of the quantum, geometry and time-series kernels. Rust stays the production code; a proof proves a model of the Rust and never replaces it.

## Technical Context

- **Language/Version**: Rust (workspace) for the runner and registry; Lean 4 models under the pinned toolchain; Python 3 for the CI scripts.
- **Primary Dependencies**: the pinned prover toolchain and its library cache (external, fetched out-of-band); the `medulla-prover` crate (the runner is added behind the new cargo feature `formal-check`, which no served build enables) and the budget family `StepMeter` of `crates/medulla-reasoner/src/owl/budget.rs` (cited, not re-specified).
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

- **Owner.** The formal-verification family owns the pin, the registry, the gate, the oracle, the discipline scan, the repair loop and the generator; `MEDULLA-LEAN-JUSTIFICATION` owns the proof-check job, the receipt and the budget counter family; the pinned toolchain release (Lean `4.37.1`, library tag `v4.37.1`) is stated once in `contracts/formal-tree.md`; `MEDULLA-DURABLE-KERNEL` owns the trace ring and the tsdb kernels.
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

### 3.3.7 hardening decisions

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.1 -->
- MEDULLA-FORMAL-VERIFICATION-R001.1: the pin lives in `formal/toolchain.toml` and a runner in `medulla-prover` behind the feature `formal-check`; a runner inside the served crate graph without a feature gate was rejected because the served engine must contain no process spawn, and a pin read from `formal/lean-toolchain` alone was rejected because it does not carry the library digest.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.1 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.2 -->
- MEDULLA-FORMAL-VERIFICATION-R001.2: the touch set is computed from `git diff` plus the registry states and run sequentially; running the touched theorems in parallel was rejected because two 8 GiB checks do not fit one runner, and keeping a second proof list in the script was rejected because `formal/bindings.toml` is the one list.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.2 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.3 -->
- MEDULLA-FORMAL-VERIFICATION-R001.3: the registry is a CI cache file of JSON records keyed by model and theorem, as decided in the decision log of the research; a committed registry was rejected because the workspace forbids committed generated artifacts, and a binding-less registry keyed by model alone was rejected because one model holds several theorems that go stale together but are proved one by one.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.3 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.4 -->
- MEDULLA-FORMAL-VERIFICATION-R001.4: the consensus trace is the typed `metrics` event on a new tracing target that the existing ring filter already captures, and the validator parses the existing `render_dump` text; a second JSON trace writer in the ring was rejected because the research decision D-8 forbids a second trace format.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.4 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.5 -->
- MEDULLA-FORMAL-VERIFICATION-R001.5: the oracle runs the engine kernel and the model `main` as two child processes over one JSON-lines file and compares bits; linking the kernel crate into the harness was rejected because the harness would then need a dependency on every modelled crate, and a text rendering of floats was rejected because it loses bits.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.5 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.6 -->
- MEDULLA-FORMAL-VERIFICATION-R001.6: a float bound is a closed `kind` of the forward-error analysis (`sum_gamma`, `mean_gamma`) in a small TOML file, not a free expression, so the scan and the oracle share one evaluator; a free-form expression language was rejected as a second language to maintain.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.6 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.7 -->
- MEDULLA-FORMAL-VERIFICATION-R001.7: the attempts are metered by the existing `StepMeter` family with a budget of 3, as the research decision D-4 requires; a dedicated repair counter was rejected as a second authority, and a Rust client of the prover connector inside the crate was rejected because the crate holds no HTTP client after MEDULLA-LEAN-JUSTIFICATION-R001, so the proposer is a command.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.7 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.8 -->
- MEDULLA-FORMAL-VERIFICATION-R001.8: the generator reads the chart through a cargo example that prints the engine's own coverage matrix and transition results, so the Python side re-implements none of the engine's semantics; porting `coverage` to Python was rejected because two implementations of the hierarchy rule would drift, and committing the generated models was rejected as a committed generated artifact.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.8 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.9 -->
- MEDULLA-FORMAL-VERIFICATION-R001.9: the quantum model states unitarity over the 14 single-qubit gates plus swap and semantics over every circuit by induction on its length, bound to the existing simulator files by `covers`; a theorem per gate was rejected because one universally quantified statement is shorter and covers a gate added to the enum, and the wait for a quantum capability family to land was rejected because the gate and simulator crates already exist.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.9 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.10 -->
- MEDULLA-FORMAL-VERIFICATION-R001.10: the geometry model is stated over the matrix-level kernels with the assumption as an explicit hypothesis, and covers its own file because no kernel crate exists yet; waiting for the kernel crate was rejected because the obligations the future kernel must meet are the stable part, and an axiom for the assumption was rejected because the axiom check of the runner allows only the three standard axioms.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.10 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.11 -->
- MEDULLA-FORMAL-VERIFICATION-R001.11: the merge theorem is proved over exact rationals with timestamp-ordered halves, and the engine is compared to it through the oracle because no engine merge kernel exists; building the merge kernel here was rejected as production code in a proof row.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.11 -->

<!-- frag:MEDULLA-FORMAL-VERIFICATION-R001.12 -->
- MEDULLA-FORMAL-VERIFICATION-R001.12: this row owns only the binding and the receipt vector, and MEDULLA-BRANCH-MERGE-R011.1 owns the Lean source, because one theorem needs one source of truth; a second Lean file for the same laws was rejected as a duplicate that can drift.
<!-- /frag:MEDULLA-FORMAL-VERIFICATION-R001.12 -->

## Cross-repo seams

- Receipt: MEDULLA-FORMAL-VERIFICATION-R001.12 consumes CONN-LEAN-MCP-R001 (contracts/receipt-use.md).
