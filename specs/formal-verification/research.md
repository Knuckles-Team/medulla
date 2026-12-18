# MEDULLA-FORMAL-VERIFICATION — Research

## Grounding

- lean-spike lane (oc-lean-spike): its REPORT.md and out/ artifacts carry the toolchain cost, the extractability survey and the worked proofs this family consumes. At filing (2026-12-12) the lane was still running and had not published REPORT.md; its differential-oracle artifacts already encode the real architecture export (9589 rows across medulla, arbora and pipelines) as Lean data over the status-lattice model — the first worked instance of MEDULLA-FORMAL-VERIFICATION-R001.5's differential oracle over real data. When the lane publishes, this family folds its toolchain-cost numbers into R001.1's pin and the D-5 benchmark baseline and updates this citation.
- Existing row: MEDULLA-FORMAL-VERIFICATION-R001 (rollup) and its children R001.1–R001.11.
- Caller: `crates/medulla-statechart/src/transition.rs:140` (the pure transition function the generator exports).
- Caller: `crates/medulla-statechart/src/check.rs:172` (the definition-time completeness check the generator reuses; reachability at `crates/medulla-statechart/src/check.rs:401`).
- Caller: `crates/medulla-prover/src/proof_check.rs` (new; the runner the repair loop checks each candidate with, MEDULLA-FORMAL-VERIFICATION-R001.7).
- Caller: `crates/medulla-prover/src/dispatch.rs:154` (the budget-metered dispatch discipline).
- Caller: `crates/medulla-tsdb/src/query.rs:49` (`time_bucket`, the single-pass bucket kernel) and `crates/medulla-tsdb/src/query.rs:253` (`downsample`, the kernel of MEDULLA-DURABLE-KERNEL-R053); the scalar reference is the test function `crates/medulla-tsdb/tests/tsdb.rs:299`. No partial-aggregate merge kernel exists at this base.
- Caller: `crates/medulla-raft-xshard/src/harness/trace_capture.rs` (the bounded trace ring of MEDULLA-DURABLE-KERNEL-R013: evicts its oldest entry, dumps only from the panic hook).
- Existing rows: MEDULLA-LEAN-JUSTIFICATION-R008, R008.1 and R008.2 (the proves-edge and proof-carrying-answer theorems that consume the content-hash binding of MEDULLA-FORMAL-VERIFICATION-R001.3 and repeat the `formal.check_timeout_s` knob).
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

- D-1: This family owns the proof infrastructure (pin, registry, gate, oracle, discipline scan, repair loop, generator) and cites the proof-check job of `MEDULLA-LEAN-JUSTIFICATION` (`crates/medulla-prover/src/job.rs`, `JobKind::ProofCheck`, `JobOp::WorkerProofReceipt`) and its budget counter family; it adds no prover port (the `ProverBackend` port is deleted by `MEDULLA-LEAN-JUSTIFICATION-R001`). Rejected: a dedicated prover port inside this family — the proof-check job is the one anchor.
- D-2: The quantum, statistical-geometry and time-series proof obligations are filed here because those capability families are absent at this branch's base; the rows link when the families land. Rejected: waiting for the families — the proof obligations would land with no gate and no bound.
- D-3: No real-valued theorem is ever claimed for float code; every float kernel carries a declared bound proved over the exact-arithmetic model. Rejected: real-valued theorems for float kernels.
- D-4: The repair loop meters through the existing budget counter family and adds no second counter. Rejected: a dedicated repair budget — a second counter is a second authority.
- D-6: The statechart generator checks three invariants. Reachability is the engine's own `UnreachableState` check (`crates/medulla-statechart/src/check.rs:95`); the engine's "no dead states" comment names the same property. This family therefore defines the dead-state invariant as a model-level liveness check (every non-final state reaches a final state when the chart declares one) and totality as the full coverage-matrix cell set. Rejected: dropping to two invariants — spec.md FR-009 and tasks T008 already promise three.
- D-7: This family owns the `formal.check_timeout_s` knob, the `formal/proof_check` benchmark key and the content-hash binding; MEDULLA-LEAN-JUSTIFICATION-R008 and its children repeat the knob and key by value and cite R001.3 for the binding. Rejected: a second knob in the lean family — one knob has one owner, and the repeat is a citation, not a second definition.
- D-8: Trace validation of the R013 ring validates a window, not a complete run, because the ring evicts its oldest entry; a complete-trace end-state claim needs a future complete trace writer, which no row of this family requires. Rejected: assuming the ring is a full recording — `trace_capture.rs` bounds it by `CAPACITY`.
- D-9: The model-only rows R001.9 to R001.11 prove properties of models of capability families that are absent at this base (D-2); the aggregate-merge kernel in particular does not exist yet, so R001.11 proves the merge algebra and compares it to the existing single-pass `downsample`. The production merge kernel is filed by the time-series family. Rejected: a merge-kernel row in this family — kernel ownership belongs to the tsdb owner.
- D-10: The proof registry of R001.3 is a CI cache keyed by the model digest and the prover toolchain pin, restored before the check and saved after it; it is never committed. A cache miss re-proves the model, so a lost cache costs time and never yields a stale pass. Rejected: a committed registry (a committed generated artifact, which the workspace forbids) and an engine-side store (the check runs in CI before any engine exists).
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
- Reviewer: independent review agent (not the author), 2026-12-17
- R-1: The first draft gave the repair loop a dedicated budget counter. Closed by: decided D-4
- R-2: R001.8 promised refusal of an "untotal machine", but `transition` is total by construction (`crates/medulla-statechart/src/transition.rs:16`) and `assert_total` "can never fail on a validated chart" (`check.rs:22`); "every state is reachable" and "no state is dead" were the same engine check. The row now defines totality by the coverage-matrix cell set, ties FORMAL_MACHINE_UNTOTAL to a generator export that omits a cell, and defines dead state as a distinct liveness check. Closed by: MEDULLA-FORMAL-VERIFICATION-R001.8 and decided D-6
- R-3: R001.11 models a time-series partial-aggregate merge kernel that does not exist: `crates/medulla-tsdb/src/query.rs` holds only single-pass `time_bucket` and `downsample`, and the R053 scalar reference is a test-module function. The row now says the merge kernel is planned and names the real single-pass side. Closed by: decided D-9
- R-4: Grounding cited `query.rs:49` as the R053 downsample kernel; line 49 is `time_bucket` and `downsample` is at line 253. Corrected in Grounding. Closed by: MEDULLA-FORMAL-VERIFICATION-R001.11
- R-5: R001.4 read "the recorded trace ring" of MEDULLA-DURABLE-KERNEL-R013 and demanded an end state; that ring is a bounded panic-hook dump that evicts its oldest entry, so a dump is not a complete run. The row now validates a dump as a window and reserves the end-state check for complete traces. Closed by: decided D-8
- R-6: Refusal codes FORMAL_PROOF_STALE (R001.3), FORMAL_BOUND_EXCEEDED (R001.6), FORMAL_MACHINE_DEAD_STATE (R001.8) and FORMAL_CHECK_FAILED on the model rows (R001.9, R001.10) were declared but no bound test asserted them. The test-spec entries now assert each code. Closed by: MEDULLA-FORMAL-VERIFICATION-R001.3
- R-7: R001.7 says "bounded attempt count" with no value or knob, so the bound is unverifiable. The row now names `formal.repair_max_attempts`, default 3. Closed by: MEDULLA-FORMAL-VERIFICATION-R001.7
- R-8: `formal.check_timeout_s`, the `formal/proof_check` benchmark key and the content-hash binding are stated in both this family and MEDULLA-LEAN-JUSTIFICATION-R008 (R008.1 and R008.2 also refuse FORMAL_PROOF_STALE). One owner is needed. Closed by: decided D-7
- R-9: R001.3 says the registry holds the verdict of each model and "an untouched model keeps its recorded verdict" (R001.2), but no row names where the registry persists between CI runs. A committed registry would be a committed generated artifact, which the workspace forbids; a CI-only cache loses verdicts of untouched models. The row text does not resolve this, so the finding stays open for the owner. Closed by: decided D-10
- R-10: Checked and found true: Caller cites `transition.rs:140`, `check.rs:172`, `check.rs:401`, and `dispatch.rs:154` resolve to the named items, and `StepMeter` is used by `dispatch.rs`, so R001.7 and D-4 hold. Closed by: MEDULLA-FORMAL-VERIFICATION-R001.7
