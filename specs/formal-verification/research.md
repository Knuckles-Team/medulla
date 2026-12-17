# MEDULLA-FORMAL-VERIFICATION — Research

## Grounding

- lean-spike lane (oc-lean-spike): its REPORT.md and out/ artifacts carry the toolchain cost, the extractability survey and the worked proofs this family consumes. At filing (2026-12-12) the lane was still running and had not published REPORT.md; its differential-oracle artifacts already encode the real architecture export (9589 rows across medulla, arbora and pipelines) as Lean data over the status-lattice model — the first worked instance of MEDULLA-FORMAL-VERIFICATION-R001.5's differential oracle over real data. When the lane publishes, this family folds its toolchain-cost numbers into R001.1's pin and the D-5 benchmark baseline and updates this citation.
- Existing row: MEDULLA-FORMAL-VERIFICATION-R001 (rollup) and its children R001.1–R001.11.
- Caller: `crates/medulla-statechart/src/transition.rs:140` (the pure transition function the generator exports).
- Caller: `crates/medulla-statechart/src/check.rs:172` (the definition-time completeness check the generator reuses; reachability at `crates/medulla-statechart/src/check.rs:401`).
- Caller: `crates/medulla-prover/src/port.rs:288` (the `ProverBackend` port the repair loop re-attempts through).
- Caller: `crates/medulla-prover/src/dispatch.rs:154` (the budget-metered dispatch discipline).
- Caller: `crates/medulla-tsdb/src/query.rs:49` (the downsample kernel of MEDULLA-DURABLE-KERNEL-R053 the aggregate-merge row compares against the scalar reference).
- Data source: the recorded trace ring of MEDULLA-DURABLE-KERNEL-R013 (the consensus traces the trace-validation row replays).
- Planned paths: rows MEDULLA-FORMAL-VERIFICATION-R001.1 to R001.8 land under `formal/`, `crates/medulla-prover/src/`, `scripts/` and `tests/formal/`; the capability-family models land under `formal/models/` (rows MEDULLA-FORMAL-VERIFICATION-R001.9 to R001.11).
- Existing rows: MEDULLA-LEAN-JUSTIFICATION-R001, MEDULLA-LEAN-JUSTIFICATION-R004, MEDULLA-DURABLE-KERNEL-R013, MEDULLA-DURABLE-KERNEL-R053.
- Theorem rows: MEDULLA-BRANCH-MERGE-R011.1 (merge laws), MEDULLA-DURABLE-KERNEL-R881.7 (serializable commits).
- Existing rows: MEDULLA-FORMAL-VERIFICATION-R001.1, MEDULLA-FORMAL-VERIFICATION-R001.3. No `.lean` file exists in the repository today and the theorem rows are planned.

## Assumptions

- A-1: The prover toolchain and its library cache are external prerequisites fetched out-of-band by CI; nothing in the served engine spawns them. Status: decided D-1. Decision: the pin file and the cache digest are declared data; drift or absence refuses before any build.
- A-2: The quantum, statistical-geometry and time-series capability families are not present at this branch's base. Status: decided D-2. Decision: this family states their proof obligations now; the rows link when the families land on the default branch.
- A-3: Float code can never carry an exactness theorem. Status: decided D-3. Decision: every float kernel carries a declared bound proved over the exact-arithmetic model and measured by the oracle.
- A-4: The repair loop must not invent a second budget. Status: decided D-4. Decision: the loop meters through the MEDULLA-LEAN-JUSTIFICATION-R004 counter family.
- A-12: The merge algebra can be modelled without the server. Status: decided D-12. Decision: the merge laws are the first theorem. Tenant isolation is second.

## Decisions

- D-1: This family owns the proof infrastructure (pin, registry, gate, oracle, discipline scan, repair loop, generator) and cites the `ProverBackend` port and the budget counter family of `MEDULLA-LEAN-JUSTIFICATION`; it adds no second prover port. Rejected: a dedicated prover port inside this family — one port has one anchor.
- D-2: The quantum, statistical-geometry and time-series proof obligations are filed here because those capability families are absent at this branch's base; the rows link when the families land. Rejected: waiting for the families — the proof obligations would land with no gate and no bound.
- D-3: No real-valued theorem is ever claimed for float code; every float kernel carries a declared bound proved over the exact-arithmetic model. Rejected: real-valued theorems for float kernels.
- D-4: The repair loop meters through the existing budget counter family and adds no second counter. Rejected: a dedicated repair budget — a second counter is a second authority.
- D-5: The check benchmark baseline is recorded on first run into the planned thresholds file; the Budget clause names the knob and its fixed default. Rejected: inventing benchmark numbers with no measurement behind them.
- D-12: The merge laws come first because they are closed algebra with no input or output. Their failure will be a real engine defect.

## Gap sweep

- crud: MEDULLA-FORMAL-VERIFICATION-R001.3 (the proof registry is the family's only store)
- consumers: MEDULLA-FORMAL-VERIFICATION-R001.2 (the gate consumes the registry; the spec-status gate and the architecture export read the recorded state)
- config: MEDULLA-FORMAL-VERIFICATION-R001.1 (the pin file and the check knob)
- docs: n/a: the spec, plan and this research document the change; the family lands with the `formal/` tree
- observability: MEDULLA-FORMAL-VERIFICATION-R001.3 (the recorded verdict is the observable state)
- security-privacy: n/a: the family runs in CI over declared models and reads no tenant data
- performance: MEDULLA-FORMAL-VERIFICATION-R001.1 (the check budget bounds every model check)
- deploy: MEDULLA-FORMAL-VERIFICATION-R001.2 (the CI job is the deployment surface)
- non-goals: n/a: no served method, no runtime prover, no second backend

## Contradictions

- same-repo: C-1 below
- cross-repo-index: none found; every cited row ID resolves in the index
- constitution: C-2 below
- ecosystem-boundaries: none found; the family stays inside medulla and cites medulla rows by ID
- C-1: The quantum-wisdom, statistical-geometry and time-series capability families are absent at this branch's base; they land on the default branch through another lane. Resolution: decided D-2; this family states their proof obligations now and the rows link when the families land.
- C-2: Constitution R-III asks each row for a budget and a benchmark, and the family is spec-only, so no check has run yet and no benchmark number exists. Resolution: decided D-5; every row names a Budget (the knob and its fixed default) and a Benchmark (the planned thresholds file, baseline recorded on first run).

## Alternatives

- The engine runs the prover toolchain at runtime. Rejected: the served engine never spawns a toolchain; only the CI check runner does, out-of-band of the engine.
- A second proof registry beside the lean-justification receipt surface. Rejected: one registry has one anchor; the receipt surface of MEDULLA-LEAN-JUSTIFICATION-R007 stays the served proof record.
- Exactness theorems for float kernels. Rejected: decided D-3.
- Tenant isolation first. Rejected: it needs a model of the whole authorization path and is a larger first proof.
- Commit serializability first. Rejected: it needs a model of concurrent writers.

## Review

- Author: the lean-specs lane authoring agent
- Reviewer: pending
- R-1: The first draft gave the repair loop a dedicated budget counter. Closed by: decided D-4
