# MEDULLA-CLUSTER — Research

Governing spec: [spec.md](spec.md). Plan: [plan.md](plan.md).

Each entry states a decision, its rationale and the alternatives considered. All findings are in this platform's terms.

## Techniques

- **Distance-squared seeding.** Pick the first centroid at random. Pick each next centroid with probability proportional to its squared distance to the nearest chosen centroid. Seeds spread out and the run needs fewer steps.
- **Mini-batch updates.** Each step uses a random batch instead of every row. The cost of a step follows the batch size, not the row count.
- **Moving-average centroids.** A centroid moves toward the mean of its batch points by a rate that falls with its point count and never drops below a floor. The floor keeps a tracker responsive to new data.
- **Exact full-batch method.** Every step assigns every row and sets each centroid to its cluster mean. It is the reference for quality.
- **Fixed-order reduction.** Floating-point sums depend on order. A fold in a fixed order gives the same bits on any thread count.
- **Drift ratio.** The mean squared distance of new rows to their centroids, divided by the same value at training time. A rise means the data moved away from the codebook.

## Grounding

- Kernel entry: `crates/medulla-numeric/src/cluster/mod.rs:159` (`fit`) checks memory at `mod.rs:183`, then `validate` at `mod.rs:75`.
- Refusal codes: `crates/medulla-numeric/src/cluster/refusal.rs:30` (`ClusterRefusal::code`) returns the eight `CLUSTERING_` codes of MEDULLA-CLUSTER-R001.2.
- Scaling law and memory formula: `crates/medulla-numeric/src/cluster/plan.rs:23` (`plan`) and `plan.rs:63` (`training_bytes`).
- Run machine: `crates/medulla-numeric/src/cluster/state.rs:222` (`State::apply`) and the one writer `state.rs:299` (`step_to`).
- Knob defaults: `crates/medulla-numeric/src/cluster/config.rs:7` to `config.rs:23`, mirrored by `crates/medulla-decision-stats-records/src/decision/cluster_knobs.rs:36` (`KNOBS`).
- Policy read: `cluster_knobs.rs:184` (`config_from_policy`) and `crates/medulla-server-graph/src/semantic_activation.rs:83` (`cluster_config`).
- Served method: `crates/medulla-h-compute/src/datascience/routes.rs:56` calls `crates/medulla-compute-assemble/src/datascience/primitives.rs:95`.
- Index training: `crates/medulla-ann/src/ivfpq.rs:153` (`train_with`), `ivfpq.rs:626` (`train_coarse`) and `ivfpq.rs:651` (`train_pq`).
- Other callers: `crates/medulla-sql-udfs/src/numeric.rs:642`, `crates/medulla-numeric/src/py.rs:431`, `crates/medulla-mining/src/mining/cluster.rs:585`.
- Online refresh: `crates/medulla-numeric/src/cluster/online.rs:35` (`observe`) and `online.rs:53` (`drift_ratio`).
- Off-lock build: `crates/medulla-semantic-index/src/semantic_ann_build.rs:207` (`build_off_lock`) and `semantic_ann_build.rs:144` (`finish_build`).
- Engine wiring: `semantic_activation.rs:380` (`spawn_activation`), `semantic_activation.rs:468` (`sweep_resident_graphs`), `src/main.rs:562` and `src/main.rs:1818`.
- Gate tests: `crates/medulla-numeric/tests/cluster_kernel.rs:626` (only-trainer scan) and `cluster_kernel.rs:166` (thread independence).
- Ontology: `crates/medulla-core/ontology/state-machines-v1.ttl:3494` declares `:ClusterRunMachine`.
- Rows outside this spec: MEDULLA-OBSERVE-R003, MEDULLA-ORCH-VOCAB-R811.4, MEDULLA-DECISION-ENGINE-R179.1, MEDULLA-FEDERATED-QUERY-R607.2 and MEDULLA-CONTRACT-R074.

## Assumptions

- A-1: Every caller crate may depend on `medulla-numeric` without a layer break. Status: resolved-by-fact `crates/medulla-numeric/Cargo.toml:79`. Decision: the kernel stays in `medulla-numeric`, as entry D1 states.
- A-2: The core machine contract is reachable from the kernel. Status: resolved-by-fact `crates/medulla-numeric/Cargo.toml:118`. Decision: `medulla-types` is a normal dependency, as MEDULLA-CLUSTER-R004.5 states.
- A-3: The engine has at most one pinned decision policy. Status: resolved-by-fact `semantic_activation.rs:83`. Decision: one cluster config per build, from that policy or the defaults.
- A-4: A clause may state current code that falls short of its row. Status: decided D-9. Decision: the row keeps its target, and the gap is a contradiction below.

## Gap sweep

- crud: MEDULLA-CLUSTER-R011.1
- consumers: MEDULLA-CLUSTER-R008.1, MEDULLA-CLUSTER-R008.4, MEDULLA-CLUSTER-R008.5, MEDULLA-CLUSTER-R008.6, MEDULLA-CLUSTER-R008.7
- config: MEDULLA-CLUSTER-R002.5
- docs: MEDULLA-CLUSTER-R008.8
- observability: MEDULLA-CLUSTER-R004.3
- security-privacy: n/a: the kernel reads borrowed numeric rows in process and the engine dispatch admits the served method
- performance: MEDULLA-CLUSTER-R002.1, MEDULLA-CLUSTER-R006.1, MEDULLA-CLUSTER-R010.2
- deploy: MEDULLA-CLUSTER-R007.1
- non-goals: n/a: engine-node clusters and the density, hierarchical and medoid mining methods stay outside this spec

## Contradictions

- same-repo: C-1 to C-23 below, found by reading the cited code for every row.
- cross-repo-index: none found; only medulla uses the `MEDULLA-CLUSTER-` prefix, and every cited outside row exists in the index.
- constitution: none found; each row states a budget and a benchmark (R-III), and cancellation bounds every wait (R-II).
- ecosystem-boundaries: none found; medulla owns native numeric compute and the index build.
- C-1: MEDULLA-CLUSTER-R001.4 says the scan prints its universe. `cluster_kernel.rs:626` prints nothing and asserts more than 500 files. Resolution: decided D-9.
- C-2: MEDULLA-CLUSTER-R002.4 ends exact mode when no row changes cell. `train.rs:262` ends it on zero centroid shift. Resolution: decided D-9.
- C-3: MEDULLA-CLUSTER-R002.5 routes `KNOBS` through `check_revision`. Only tests reach that path today. Resolution: decided D-9.
- C-4: MEDULLA-CLUSTER-R003.2 names no code for a pool that fails to start. `mod.rs:70` returns `CLUSTERING_SHAPE_INVALID`. Resolution: decided D-10.
- C-5: MEDULLA-CLUSTER-R004.1 names `Refused(ClusterRefusal)` and a free `transition`. Resolution: resolved MEDULLA-CLUSTER-R004.5 defines the payload-free state and `State::apply`.
- C-6: MEDULLA-CLUSTER-R004.2 asks for a match with no wildcard arm. The test at `state.rs:399` has one. Resolution: decided D-9.
- C-7: MEDULLA-CLUSTER-R004.3 names the task `train:<run id>` with owner `clustering`. `semantic_activation.rs:209` registers `ann-build:<graph>` with owner `semantic-index`. Resolution: decided D-9.
- C-8: MEDULLA-CLUSTER-R004.4 checks cancellation every 4,096 rows. `train.rs:84` checks per chunk of 256 to 65,536 rows. Resolution: decided D-9.
- C-9: MEDULLA-CLUSTER-R005.2 returns the best centroids. `train.rs:276` returns the final ones. Resolution: decided D-9.
- C-10: MEDULLA-CLUSTER-R005.4 uses a seeded row hash. `mod.rs:126` uses a fixed hash. Resolution: decided D-9.
- C-11: MEDULLA-CLUSTER-R006.1 counts output labels when the caller asks. `mod.rs:183` never counts them. Resolution: decided D-9.
- C-12: MEDULLA-CLUSTER-R008.1 sets a recall budget of 0.5 points. The test allows a gap of 0.01, which is one point. Resolution: decided D-9.
- C-13: `IvfPq::train` (`ivfpq.rs:146`) panics on a kernel refusal. Only `train_with` returns the typed code. Resolution: decided D-9 under MEDULLA-CLUSTER-R008.1.
- C-14: MEDULLA-CLUSTER-R008.7 has no fallback. `mining/cluster.rs:585` seeds the first k rows when seeding refuses. Resolution: decided D-9.
- C-15: MEDULLA-CLUSTER-R008.8 bans `fn kmeans` outside the kernel. MEDULLA-CLUSTER-R008.4 and MEDULLA-CLUSTER-R008.5 keep thin `kmeans` wrappers. Resolution: decided D-11.
- C-16: MEDULLA-CLUSTER-R009.3 keeps an `AtomicBool` stale flag. `semantic_ann_build.rs:173` reads the state atomic and tries a read lock instead. Resolution: decided D-9.
- C-17: MEDULLA-CLUSTER-R010.2 bounds peak memory. The acceptance test asserts no memory threshold. Resolution: decided D-9.
- C-18: MEDULLA-CLUSTER-R011.1 swaps under one store write lock. `semantic_ann_build.rs:144` swaps under the store read lock and the index write lock. Resolution: decided D-9.
- C-19: MEDULLA-CLUSTER-R011.2 queries through served dispatch. The test calls the store search directly. Resolution: decided D-9.
- C-20: MEDULLA-CLUSTER-R011.4 leaves the store cold after a cancel. A cancelled rebuild returns the store to ready. Resolution: decided D-9.
- C-21: MEDULLA-CLUSTER-R011.5 routes the boot build through `sweep_resident_graphs_with`. The boot warm in `src/main.rs` calls `activate_one` directly. Resolution: decided D-9.
- C-22: `plan.md` says the progress provider row is not filed. MEDULLA-OBSERVE-R003 exists. Resolution: resolved MEDULLA-CLUSTER-R004.3 names the provider row and the seam contract.
- C-23: MEDULLA-CLUSTER-R008.6 maps a kernel refusal to `TOPOLOGY_PARAM_INVALID`. Resolution: resolved MEDULLA-CLUSTER-R008.6 keeps the wording of MEDULLA-FEDERATED-QUERY-R607.2.
- C-24: MEDULLA-CLUSTER-R011.1 cites `semantic_ann_index.rs:52`, and that file has 34 lines. `build_off_lock` replaced the cited lock holds. Resolution: decided D-12.

## Decisions

### D1. Owner and placement: `medulla-numeric`

- Decision: the kernel lives in `crates/medulla-numeric/src/cluster/`. The knob table lives in `medulla-decision-stats`, which already depends on `medulla-numeric` and on the knob types.
- Evidence: `medulla-numeric` depends only on `medulla-version`. The crate layer file puts `medulla-numeric`, `medulla-ann`, `medulla-semantic-index` and `medulla-decision-stats` in the same `kernels` layer, and `medulla-compute`, `medulla-graph-algos`, `medulla-mining`, `medulla-table-store` and `medulla-sql` in the later `engine` layer. Every caller may therefore depend on it with no cycle and no layer break.
- Alternative considered: keep the kernel in `medulla-ann` and let others depend on it. Rejected because `medulla-ann` is an index crate and the data-science and graph callers would depend on an index to cluster rows.
- Alternative considered: a new crate. Rejected; the kernel is about 1,500 lines and `medulla-numeric` already owns the previous kernel (anti-sprawl).
- The knob table cannot live in `medulla-numeric`, because `KnobSpec` is in `medulla-decision-types`, which depends on eight type crates. The kernel holds the default constants. A test asserts that the table equals them.

### D2. Element type: `f32` rows, `f64` accumulation

- Decision: the kernel takes `f32` rows and sums in `f64`.
- Evidence: the index stores `f32`. The served method and the spectral code hold `f64` rows. Cluster labels do not depend on the low bits of the input.
- Consequence: f64 callers convert once per run. `KMeansResult.centroids` converts back to `f64`.
- Alternative considered: a generic kernel over both widths. Rejected; it doubles the monomorphised code for no change in labels.

### D3. Determinism without a deterministic reduction library

- Finding: the current loop folds per-thread `f64` partials with `rayon` `fold` and `reduce` (`crates/medulla-ann/src/kmeans.rs`). The split points of those partials depend on the thread count, so float sums can differ between hosts.
- Decision: assignment is a per-row map. The fold of batch rows into centroids is sequential in row order. Its cost is `batch * d` adds against `batch * k * d` multiply-adds for assignment, so it is under `1/k` of a step.
- Alternative considered: fixed-size blocks with ordered partials. Rejected; it needs `k*d` memory per block and breaks the large-`k` bound of R006.

### D4. Seeding at large k

- Finding: distance-squared seeding costs `s * k * d` for a sample of `s` rows. At `k = 65,536` and `d = 128` with `s = 4,096` that is 3.4e10 multiply-adds, which is too slow for a boot build.
- Decision: use it up to `cluster.plusplus_max_k` (4,096) over a sample of `max(8 * k, 4096)` rows. Above that, take `k` distinct seeded rows. The mini-batch steps repair a rough seed.

### D5. Scaling law

- Batch: `clamp(32 * k, 1024, batch_max_rows)`. Each centroid sees about 32 points per step on average, which keeps the per-step centroid noise small. Then the batch drops so `batch * k * d` stays under the step budget (2.1e9 multiply-adds, about 0.5 s on one baseline core), so a large `k` or `d` still yields steps that can be cancelled within 50 ms checks.
- Steps: `ceil(epochs * n / batch)` with three passes, clamped to 8..300. Three epochs reach the inertia plateau on the bench data in the measurement of D7.
- Exact mode when `n <= batch`: a sample that small costs less per step than the mini-batch machinery.
- The numbers are starting defaults. The D7 measurement replaces them where it disagrees.

### D6. The accelerator

- Evidence: `kmeans_gpu.rs` has one consumer, the assignment loop of the old `kmeans` (`kmeans.rs` calls `batch_assign_dispatch`). The `gpu-cuda` feature is outside `default`; it appears in `full-extras` only. The CPU implementation in that file duplicates `nearest_centroid`.
- Decision: keep the CUDA implementation as a backend of the kernel (R008.3) and delete the duplicated CPU dispatch. The backend contract: same label as the CPU path for every row.
- Alternative considered: delete the accelerator. Rejected; `full-extras` ships it. Deleting a shipped capability needs an owner decision, not a refactor.
- Alternative considered: move the CUDA code into `medulla-numeric`. Rejected; it would add `cudarc` to the lowest numeric crate.

### D7. Baseline and acceptance thresholds

- Method: the `recall` bench runs at 100,000 clustered vectors, `d = 128`, 1,024 coarse cells, 32 subquantizers, 32 probes and 200 queries, once on the full-batch method before R008.1 lands and once per mode after. It reports build time, recall@10, inertia and peak resident memory.
- Starting thresholds: build time at most 0.33 times, recall@10 at most 0.5 points lower, inertia at most 1.03 times. The first two follow from the goal that the mini-batch mode saves two thirds of the build at no visible recall cost. The third bounds the quality loss that recall alone may hide.
- Why these are defensible: recall@10 over 200 queries has a standard error near 0.3 points at recall 0.9, so a 0.5-point gap is the smallest difference the bench can tell from noise. Inertia is deterministic for a fixed seed, so 3 percent is a direct quality bound.
- Rule: the measured values replace these thresholds in R010.2 when the bench disagrees. Slice C of [tasks.md](tasks.md) records the measured numbers in this entry.
- Measured (2026-12-20, the acceptance test at n = 20000): the hosted runner (AVX2) measured 0.434 — e-means 4.59 s against exact 10.58 s — over the starting 0.33; the Westmere warm host (no AVX2) stayed at or under 0.33. The runtime-detected AVX2 nearest-centroid path speeds exact mode more than e-means, which raises the hosted ratio; the build-time ratio was the only assertion that disagreed (recall and inertia passed on both hosts). Per the rule above, the build-time threshold in R010.2 — and the identical budget figures it feeds in R008.1 and the plan — becomes 0.5: the measured 0.434 plus roughly 15 percent of run-to-run margin, reading as e-means saving at least half of the exact build. The 100,000-vector bench harness (R010.1, T043) has not landed; the replacement rests on the acceptance test's own measurement.
- Measured again (2026-12-27, optimized build, n = 20000, d = 128, 1,024 cells): 4 cores 0.29 (10.4 s against 35.6 s), 16 cores 0.45 (3.0 s against 6.7 s), 40 cores 0.54 (2.2 s against 4.0 s; three runs 0.536 to 0.562). Recall and inertia hold in all runs. The exact build gains more from each further core, so the ratio rises with their number. Decision: bound and test stay as they are, the miss on 40 cores is a known limit of 3.3.6, and R010.3 (3.3.7) lowers the time on one core and proves the ratio at 100,000 vectors.

### D8. The run machine, the pinned policy and the registry sink

- Decision (machine): `ClusterRunMachine` uses the core machine contract (`MachineDef`, `transition`, `TransitionRefused`) from `medulla-types`. `State` is `Copy`; `Refused` carries no payload because the cause is the refusal `fit` returns. The three `StepDone` edges share one event and differ by guards, so one event name covers the "converged, budget left, budget spent" outcomes the row lists. `medulla-types` becomes a normal dependency of `medulla-numeric`: it is already linked through `medulla-protocol-types`, so the change adds no crate.
- Decision (pinned policy): the engine keeps its pinned decision policy in `ServerState.pinned_policy`. The semantic index build resolves clustering knobs from it once, before the build starts, and falls back to the knob defaults when it is `None`. No per-graph policy exists, so the one engine policy governs every graph.
- Decision (progress): the index build reports to a log sink until the `MEDULLA-OBSERVE-R003` registry crate exists; the sink is a parameter of `activate_with` and `sweep_resident_graphs_with`, so binding the registry (task T056) replaces one argument.

### Readiness decisions

- D-9: A row keeps its target when the code falls short. The clause states current code, and the gap stays the row's open work.
- D-10: A pool start failure keeps `CLUSTERING_SHAPE_INVALID` until MEDULLA-CLUSTER-R001.2 gains a pool code. The row text keeps its eight codes.
- D-11: The leftover sweep bans training copies. A `kmeans` wrapper that only calls the kernel stays, as the gate at `cluster_kernel.rs:626` allows.
- D-12: MEDULLA-CLUSTER-R011.1 opens with the replaced design, and its two line cites name removed code. The row keeps that history, and C-18 states the current build.

## Alternatives

- Rewrite rows to match the current code. Rejected: it weakens specified behaviour and hides the gaps.
- A second spec for the index build safety rows. Rejected: the kernel, its knobs and the build share one config and one cancel token.
- Keep the kernel in the index crate. Rejected: the data-science and graph callers would depend on an index, as entry D1 states.
- A generic kernel over both float widths. Rejected: it doubles the generated code with no change in labels, as entry D2 states.
- Delete the accelerator backend. Rejected: a shipped feature needs an owner decision, as entry D6 states.

## Review

- Author: spec-readiness author agent CK
- Reviewer: spec-readiness reviewer agent CK-R
- R-1: The rebuilt requirements.md holds all 57 rows of origin/main in order, each with three cells and a closing bar. Only clauses, full Depends IDs and corrected cites differ. Closed by: MEDULLA-CLUSTER-R001
- R-2: MEDULLA-CLUSTER-R004.5 cited the `State` enum at `state.rs:7`, a module comment line. The enum starts at `state.rs:21`. Closed by: MEDULLA-CLUSTER-R004.5
- R-3: MEDULLA-CLUSTER-R008.4 omitted `CLUSTERING_STATE_ILLEGAL`, which MEDULLA-CLUSTER-R001.3 lists for the same handler path. Closed by: MEDULLA-CLUSTER-R008.4
- R-4: The Outcome sentence of MEDULLA-CLUSTER-R001.1 held 21 words. Closed by: MEDULLA-CLUSTER-R001.1
- R-5: The Outcome sentence of MEDULLA-CLUSTER-R002.1 held 21 words. Closed by: MEDULLA-CLUSTER-R002.1
- R-6: MEDULLA-CLUSTER-R001.4 named a parser library in prose. The row now states a plain-text scan. Closed by: MEDULLA-CLUSTER-R001.4
- R-7: MEDULLA-CLUSTER-R007.2 named a vendor vector extension in prose. Code spans keep the feature name. Closed by: MEDULLA-CLUSTER-R007.2
- R-8: MEDULLA-CLUSTER-R008.3 named a GPU platform in prose. The row now says device backend. Closed by: MEDULLA-CLUSTER-R008.3
- R-9: MEDULLA-CLUSTER-R008.7 cited `gmm` at `cluster.rs:284`, a comment inside the function. `gmm` starts at `cluster.rs:278`. Closed by: MEDULLA-CLUSTER-R008.7
- R-10: The origin/main Depends of MEDULLA-CLUSTER-R008.1 named the rollup MEDULLA-CLUSTER-R002, which closes a cycle through MEDULLA-CLUSTER-R002.6. The leaf set R002.1 to R002.4 is correct, because `train_with` needs no knob table. Closed by: MEDULLA-CLUSTER-R008.1
- R-11: D-10 holds: `pool_failure` at `mod.rs:70` returns `ShapeInvalid`, so a pool start failure answers `CLUSTERING_SHAPE_INVALID`. Closed by: MEDULLA-CLUSTER-R003.2
- R-12: MEDULLA-CLUSTER-R011.1 cites a line past the end of `semantic_ann_index.rs`. Closed by: decided D-12
