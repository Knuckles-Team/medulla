# Test specification and acceptance evidence

All tests run from the repository root with local fixtures, mock servers, or isolated ephemeral stores by default. Live foreign services are an optional integration profile with explicit provisioning. A cloud contributor can execute parser, optimizer, security, differential and contract gates without private infrastructure. For each accepted slice, record the exact commit, command, and exit status. Also record the fixture version and relevant assertion count in a reviewed evidence entry.

| Case | Requirements | Fixture and action | Expected result |
|---|---|---|---|
| Q-01 grammar exhaustiveness | FQR-01/02 | Every `OpKind`/`PredKind` plus 512 generated valid programs; parse → canonical print → parse. Run generated EBNF/dispatch check. | Same typed plan; no uncovered production variant. Unsupported feature gives `UQL_FEATURE_NOT_IN_BUILD` or `UQL_UNSUPPORTED`, with span. |
| Q-02 typed bindings | FQR-01/10 | Values with quotes, Unicode, JSONPath, arrays; unbound, mistyped and unused params; injection strings. | One bind result per declared type; no text interpolation; exact typed refusal for each invalid case. |
| Q-03 read-only/snapshot | FQR-02 | All UQL op variants, `LET`/`JOIN`, concurrent write between plan and execution. | No mutation-capable method; single authorized snapshot; budgets refuse at boundary without partial rows. |
| Q-03a reconciliation | MEDULLA-FEDERATED-QUERY-R007 | Interrupt a semantic-index source scan before complete-snapshot proof, then replay a complete scan. | The partial scan creates no tombstone; the complete scan tombstones exactly the absent sources. The focused `missing_sources_become_tombstones_only_after_complete_snapshot_proof` regression passes repeatedly. |
| Q-03b graph-free SQL | FQR-02 | DDL, DML, `COPY`, external-table statement and multi-statement payload through direct graph-free SQL and observability search. | Read-only guard refuses each mutation before execution; ordinary SELECT succeeds. |
| Q-04 proof/trace | FQR-02/08/10 | SPARQL/rule derivation, `WITH PROOF`, nested `LET`/`JOIN`, source with secret-like label. | Proof premises verify against generation; channels survive wire; trace has remote/local rows and no secret/URL/DSN. |
| F-01 result equivalence | FQR-03/06 | SQL, HTTP, RemoteEngine, SPARQL and OBDA mocks cover duplicate rows, repeated predicates, nulls, types and filter/order/limit/aggregate/join cases. Run optimized and naive full fetch. | Equal multisets, or equal ordered rows where ordered. No first-page truncation. Mock records lower or equal transfer when pushdown is declared. |
| F-02 budget and key source | FQR-03/04 | Set each request, row, key and wall limit one below needed work. Request full scan of `RequiresKeys`. | `FEDERATION_BUDGET_EXCEEDED:<dimension>` or `FEDERATION_SOURCE_REQUIRES_KEYS`. No partial success. |
| F-03 outbound policy | FQR-04 | Local/private/CGNAT/6to4/Teredo, redirect, DNS rebind, host placeholder, SQL injection, ungranted source, cross-owner key. | Refused before request or redirected hop; zero cross-tenant rows, credential bytes or network access. |
| F-04 capability fallback | FQR-03/05 | Source reports `Inexact` filter, lacks top-N, errors on batch, or has unknown stats; retry under rate limit. | Exact local residual; bounded fallback; trace names capability and estimate provenance. |
| F-05 cache/freshness | FQR-05 | Same canonical fragment across owners; watermark advance, grant revoke, missing watermark, schema change. | Only same-owner/current-watermark hit; all other cases miss or refuse. |
| F-06 OBDA/SERVICE/Iceberg | FQR-06 | Two predicate maps sharing rows, nonunique subject, `a`/`aa` template suffix, multivalued RDF predicate, partitioned Iceberg, SERVICE bind variables. | Differential answer equality; unsupported ORDER/aggregation falls back; manifest and request count prove pruning. |
| S-01 filtered search | FQR-07 | BM25 and ANN fixture with 10 permitted matches below unfiltered top-k; two-hop traversal and parallel edges. | Exactly k permitted IDs where available, stable edge identity; otherwise typed shortfall, not silent 7/10. |
| S-02 durable generation | FQR-07/08 | Crash during backfill, restart after activation, delete/replay, skipped reasoning outbox event, revoked tenant. | Atomic previous/new generation, correct scan fallback, rebuild on gap, no forbidden row. |
| S-03 bounded reopen | FQR-07 | Reopen graphs at increasing document counts with persisted index state and a deliberately incomplete state. | Complete state reopens without per-document rebuild; incomplete state returns typed partial-materialization until repair, then correct reads. |
| R-01 ontology corpus | FQR-08 | Shipped core schema plus minimal disjointness and deliberately inconsistent corpus. | Bounded compose with no stack overflow; EL/RL and tableau agree on consistency; unsatisfiable classes named; proof premises verifiable. |
| N-01 series and stats | FQR-09 | Two series at same timestamp, f64 values, constant/alternating/large windows, reference recompute. | No row collision or f32 truncation; flat window variance/z-score exactly zero; O(1) update measured independent of window length. |
| N-02 advanced kernels | FQR-09 | Exact small Shapley oracle, seeded sampled CI, DAG/cycle impact, barrier sigma→0, motif brute-force, high-tail literal. | Exact results where specified; seeded repeatability and CI coverage; high-tail relative error ≤1e-12; budget refusal is typed. |
| C-01 generated client | FQR-10 | Regenerate and check Rust method/error/receipt contracts; invoke UQL through Python generated sender. | Exact shape/code parity and served behavior; generated files show no manual drift. |
| F-07 ontology source selection | FQR-11 | Ontology with labels, a subclass mapping, two sources, an unapproved mapping and a disconnected class pair. | Path and mapping per class with premises; subclass mapping serves the superclass; unapproved class uncovered; disconnected pair answers no path. |
| F-08 operation-bound sources | FQR-04/11 | Recording MCP and GraphQL mocks with and without key-filter capability; budget one below need; ungranted source. | Equal rows with and without pushdown; residual always applied; typed budget and outbound refusals. |

## Quality and release gates

### MEDULLA-FEDERATED-QUERY-R045 / MEDULLA-FEDERATED-QUERY-R052 focused differential tests

| ID | Positive proof | Negative and boundary proof |
|---|---|---|
| MEDULLA-FEDERATED-QUERY-R045 | Mock SQL/HTTP/RemoteEngine rows include duplicate names, nulls, numeric/date values and a foreign-only filter. Exact push and inexact push plus local residual equal full-fetch ordered/multiset oracles. Projection retains hidden residual columns until evaluated. | Unsupported filters, ambiguous schemas, and changed types refuse or fall back. An inexact push missing a matching row also refuses or falls back. Projection dropping an authorization or ordering column refuses or falls back. The system never silently returns partial rows. |
| MEDULLA-FEDERATED-QUERY-R052 | A recording second Medulla instance receives canonical `Method::Uql` with only authorized keys and a sound LIMIT, returns the same ordered result as no push, and reports lower transferred row count. | Residual filter/top-N interaction, pagination, missing UQL capability, invalid signature, ungranted key, redirect/private target and exhausted request/row budget refuse or use a safe bounded fallback; no secret appears in trace. |

Run changed-file CCCC, Dupehound, KISS and differential jscpd from `.config/pre-commit.yaml`; the configured CCCC threshold is no new function above cyclomatic 10 or cognitive 15 and no regression. Differential jscpd must show zero newly introduced clone pairs. KISS and Dupehound use their checked-in configuration, with zero attributable violations. Run `cargo fmt --all -- --check`, targeted `cargo test --locked` for each changed crate, full-feature Clippy with `-D warnings`, generated-contract checks, and the repository's hosted CI matrix for the final PR head. `bash scripts/ci_parity.sh` is a local CI preview. Record any unavailable live-service profile separately; it cannot be replaced by a fabricated pass. Every new public source kind needs a mock conformance suite before a live environment is considered.

## Evidence record format

For each accepted stable ID: `ID | public merged SHA | test command/profile | expected vs actual | quality gate | client/contract digest | reviewer/date`. A task checkbox, source branch, historical log or local-only build never substitutes for exact-head evidence. If a test is omitted, state the risk and named replacement before the ID can be accepted.

## MEDULLA-FEDERATED-QUERY-R056 focused acceptance

| Requirement | Proving test | Coverage and result |
|---|---|---|
| MEDULLA-FEDERATED-QUERY-R056 | `crates/medulla-mining/src/mining/causal_impact.rs::tests::two_sided_p_keeps_relative_accuracy_in_the_far_tail` | Passed against exact production modules and real libm: independent literal probabilities for z = ±3, ±6, ±8, ±10, ±20 at relative error < 1e-12. Z = 0 and +infinity boundaries. All five causal-impact tests passed. |

Canonical crate command: `cargo test -p medulla-compute --lib mining::causal_impact::tests`.
The bounded local run compiled the exact module with `rustc
--test --edition=2021`. It imported production numeric modules by path and linked
the cached real libm. This is pure-module acceptance, not a full-crate or hosted
release result. See the owning plan's audit record for revision and limits.

### NL cache source guard (MEDULLA-FEDERATED-QUERY-R058.3.1)

Base: `f154c5b4a115713ab8ff3e1d9643e2295c4ebe43`. Extract the exact `nl.rs`
test module into a standalone Rust test crate. Keep the original `nl.rs`
alongside it to preserve `include_str!` resolution. The old guard fails
(exit 101, one failed test). All three repaired tests pass (exit 0).
The real NL source remains uncached. The guard rejects injected `ResultCache`
references and direct or generic cache-aware response calls. Missing
production/test boundaries and the uncached response path fail closed.

The probe uses `rustc --edition=2021 --test --cfg 'feature="nl-query"' probe.rs`.
It excludes production compilation and proves the source guard only. Native
facade execution was not repeated in this repair; the separate native failure
and resource limits remain outside this evidence. Rust formatting, diff
whitespace, and public-spec checks pass. No production API or grammar changes.

Column vectorization (R077): a bound text column answers a nearest-neighbour query and EXPLAIN names the binding. An unbound column and a non-text column are refused. One row write queues exactly one re-embed.

## MEDULLA-FEDERATED-QUERY-R078 acceptance

| Scenario | Requirement | Fixture |
|---|---|---|
| Out-of-tenant isolation | R078.6 | Two tenants hold nodes, edges and vectors. A query as tenant A returns only A rows. |
| Unverified caller | R078.4 | A statement without a verified tenant returns `PLAN_SCOPE_UNVERIFIED` and reads nothing. |

## MEDULLA-FEDERATED-QUERY-R079 and R080 acceptance

These are required acceptance cases, not claims of completed tests.

| Scenario | Requirement | Fixture |
|---|---|---|
| Publication model | R079.1 | Round-trip version, tenant, schema, snapshot, locations and digests; reject missing binding and unsupported format. |
| Manifest writing compatibility | R079.2, R079.6 | Authoritative served graph append, compaction and copy-on-write deletion produce v2 manifests. A pinned independent reader queries their Parquet data through the authenticated catalog. Check counts, paths, sizes, partition/schema IDs and sequence metadata. |
| Schema evolution and time travel | R079.2, R079.3, R079.6 | Authoritative graph schema changes add, drop, rename and reorder. The external reader resolves current and retained snapshots, stable field IDs and expected rows. Identify the real graph handler, publisher and REST routes. |
| Atomic publication failure | R079.2, R079.4 | Fail artifact durability before metadata visibility. The previous snapshot remains readable. The catalog advertises no incomplete snapshot. Retry cannot expose duplicate committed state. |
| Unapproved drop and invalid publication | R079.4 | Unapproved drop, unknown column, absent graph binding and unsupported manifest features return their typed codes. Visible versions remain unchanged. |
| Correlated publication evidence | R079.5 | Match committed graph version and LSN to schema/snapshot IDs, artifact digests, outcome and time-travel resolution. Record reader version and feature matrix. |
| Projection stays read-only | R080.2, R080.4, R080.6 | Reject create, data commit, metadata/schema commit, rename, drop and unknown mutation through the projection. Assert HTTP 405, `PROJECTION_READ_ONLY`, no graph change and no publication call. |
| Boundary preservation | R079.3, R080.6 | Graph write becomes externally readable through the engine publisher without a separate copy job. No external-source adapter effect or credentials are invoked by manifest publication; requested source effects require the existing Graft SDK-governed contract. |

### MEDULLA-FEDERATED-QUERY-R081 tests

- `MEDULLA-FEDERATED-QUERY-R081.1`: `crates/medulla-result-types/src/retrieval_verdict.rs::tests::verdict_round_trips_and_rejects_unknown`.
- `MEDULLA-FEDERATED-QUERY-R081.2`: `crates/medulla-retrieval/src/retrieval_verdict.rs::tests::repair_order_ends_at_round_limit`.
- `MEDULLA-FEDERATED-QUERY-R081.3`: `crates/medulla-exec/src/exec.rs::tests::execute_returns_verdict_for_rule_plan`.
- `MEDULLA-FEDERATED-QUERY-R081.4`: `crates/medulla-retrieval/src/retrieval_verdict.rs::tests::strict_insufficient_abstains`.
- `MEDULLA-FEDERATED-QUERY-R081.5`: `tests/retrieval_round_served.rs::sufficiency_premise_lists_all_six_fields`.
- `MEDULLA-FEDERATED-QUERY-R081.6`: `tests/retrieval/test_sufficiency_served.py::test_insufficient_returns_boost_k`.

### MEDULLA-FEDERATED-QUERY-R082 tests

- `MEDULLA-FEDERATED-QUERY-R082.1`: `crates/medulla-result-types/src/retrieval_stop.rs::tests::table_and_verdict_round_trip`.
- `MEDULLA-FEDERATED-QUERY-R082.2`: `crates/medulla-plan/src/retrieval_stop.rs::tests::repeat_and_margin_stops`.
- `MEDULLA-FEDERATED-QUERY-R082.3`: `crates/medulla-exec/src/exec.rs::tests::execute_returns_stop_verdict_with_history`.
- `MEDULLA-FEDERATED-QUERY-R082.4`: `crates/medulla-plan/src/retrieval_stop.rs::tests::uncalibrated_round_refuses`.
- `MEDULLA-FEDERATED-QUERY-R082.5`: `crates/medulla-plan/src/retrieval_stop.rs::tests::stop_premise_lists_margin_and_reason`.
- `MEDULLA-FEDERATED-QUERY-R082.6`: `tests/retrieval/test_stop_rule_served.py::test_repeat_with_margin_stops` (wire behaviour, no span assertion) and `tests/retrieval_round_served.rs::terminal_stop_runs_no_later_retrieval` (the `medulla.retrieval.execute` span count).

### MEDULLA-FEDERATED-QUERY-R083 tests

- `MEDULLA-FEDERATED-QUERY-R083.1`: `crates/medulla-result-types/src/retrieval_arbitration.rs::tests::verdict_carries_both_candidates_and_support` and `tests::candidate_without_grounding_is_refused`.
- `MEDULLA-FEDERATED-QUERY-R083.2`: `crates/medulla-plan/src/retrieval_arbitration.rs::tests::margin_picks_or_abstains`.
- `MEDULLA-FEDERATED-QUERY-R083.3`: `tests/retrieval_round_served.rs::arbitration_part_returns_verdict_or_none` (L3; the serving crate hosts the test, the exec crate cannot reach the served round).
- `MEDULLA-FEDERATED-QUERY-R083.4`: `tests/retrieval_round_served.rs::abstain_returns_both_candidates` (L3, served refusal with both candidates), `crates/medulla-plan/src/retrieval_arbitration.rs::tests::abstain_returns_both_candidates` (L1) and `crates/medulla-result-types/src/retrieval_arbitration.rs::tests::wire_candidate_without_grounding_refuses_with_its_code` (L1).
- `MEDULLA-FEDERATED-QUERY-R083.5`: `crates/medulla-plan/src/retrieval_arbitration.rs::tests::arbitration_premise_lists_both_classes`.
- `MEDULLA-FEDERATED-QUERY-R083.6`: `tests/retrieval/test_arbitration_served.py::test_small_gap_abstains_with_both`.

## R081.7 through R081.9 served acceptance

These cases specify future evidence. The real served tests and activation benchmark must satisfy their acceptance criteria.

| Scenario | Requirements | Positive and negative acceptance |
|---|---|---|
| Typed contracts | R081.7.1, R081.8.1, R081.9.1 | Round-trip revisions, IDs, budgets and receipts. Refuse missing provenance, invalid limits and non-finite scores. |
| Dual-score golden cases | R081.7.2, R081.7.4, R081.7.6 | With fixture thresholds s=0.7 and r=0.6, rescue (0.2,0.9) and reject (0.2,0.1). Retain dual-high (0.9,0.9). For w=0.3 and residual threshold 0.4, reject (0.9,0.1), whose fused score is 0.34. |
| Adaptive count and activation | R081.7.3, R081.7.5, R081.7.6 | Two corpus queries return different accepted counts. Compare the fixed-count baseline with identical scoring calls. Selection adds zero inference. Refuse missing or mismatched benchmark approval. |
| Empty and constant scores | R081.7.2, R081.7.4 | Empty accepted sets return insufficiency. Constant-score normalization follows its declared rule or refuses. Never pad with dual-low evidence. |
| Feedback and perspectives | R081.8.2, R081.8.3, R081.8.6 | Successive served rounds produce diverse queries and exact reinforce/missing/suppress tiers. Corpus feedback raises useful term weights and lowers misleading ones. |
| Feedback refusal and critique | R081.8.4, R081.8.5, R081.8.6 | Refuse forged or stale feedback. Record critique and its effect; hostile instructions cannot change measured scores, scope or exhausted budgets. |
| Hierarchy descent | R081.9.2, R081.9.3, R081.9.6 | Assert summary filtering, community refinement and entity search in order. Compare selected paths and final IDs to an independent corpus oracle. |
| Hierarchy refusals and costs | R081.9.4, R081.9.5, R081.9.6 | Refuse cycles, stale summaries and missing entities. Assert exact visited-node and scoring counters, plus recorded measured cost and bounded stopping. |
| Scope and evidence | R081.7.5, R081.8.5, R081.9.5 | Two-tenant fixtures prove every stage applies scope before truncation. Independently read receipts and trace; no forbidden entity, summary or feedback is consumed. |

Fixture thresholds above are deterministic test values, not production defaults or claimed paper parameters. The benchmark defines production thresholds before activation. Use actual served operators and pinned production inference artifacts; helper-only results and mocked terminal responses do not establish acceptance.

### R081.8 / R082 uncalibrated continuation acceptance

`tests/retrieval/test_feedback_served.py::test_uncalibrated_continuation_precedence` covers R081.8.1, R081.8.3 through R081.8.6 and R082.1 through R082.6. Start an authenticated served query against a deterministic corpus and pinned production inference artifacts. Obtain Medulla continuations from actual completed rounds; do not inject terminal responses or replace production operators. Omit the calibration row for the next round. Retain the same tenant, corpus revision and policy. (planned)

| Completed round / remaining limit | Required served result |
|---|---|
| New accepted documents, positive quality gain, all limits available | `stop=false`, `continue_uncalibrated`, `ROUND_NOT_CALIBRATED`; one bounded next continuation. |
| Zero new accepted document IDs, limits available | `stop=true`, `no_new_evidence`, `ROUND_NOT_CALIBRATED`. |
| New documents with quality gain at the declared saturation threshold for the declared window | `stop=true`, `quality_saturated`, `ROUND_NOT_CALIBRATED`. |
| Round limit reached and progress also saturated | `stop=true`, `round_limit`, `RETRIEVAL_BUDGET_EXCEEDED`, `ROUND_NOT_CALIBRATED`. |
| Each query, term, token or inference limit exhausted; saturation also present | `stop=true`, `budget_exhausted`, exact exhausted dimension, both refusal codes. |
| Forged, stale or cross-tenant saturation evidence | `RETRIEVAL_FEEDBACK_INVALID`; no continuation or successful confidence claim. |

For every missing-calibration case, assert absent margin/threshold and preserved R081 insufficiency. Read the decision trace and dispatch counters independently; terminal and invalid continuations issue zero subsequent retrieval, generation or assessment calls. Repeating a terminal continuation cannot reset budgets. A calibrated control still stops only when the repeated answer exceeds its margin threshold. Equality continues when no earlier terminal condition applies. These are acceptance requirements, not executed runtime evidence.

## Retrieval policy extensions: served acceptance

These acceptance scenarios have not been executed.
All test paths below are planned; this definitions batch adds no runtime test or implementation.

The harness must start an authenticated engine with disposable persistent storage and two independent tenant clients.
It must pin corpus, policy, model artifacts, preprocessing, tokenizer, graph and index generations.
It must invoke real transport, authorization, production dispatch, planner, model bindings and index reads.
It must not mock those components or inject finished rankings, feedback, topic scores or receipts.
A deterministic hash embedder cannot establish semantic or cross-modal acceptance.
The evidence reader must use a separate authorized client and read the actual trace and persisted records.

| Planned test | Positive acceptance | Negative acceptance |
|---|---|---|
| `tests/retrieval/test_multimodal_served.py` | Issue all sixteen text/image/audio/video direction pairs through UnifiedQuery. Read expected permitted matches and shared space identity. Verify actual model invocations and maintained index reads. | Delete one authorized target embedding and assert exact missing_embedding shortfall. Delete query binding and refuse before rank. Reject same-width incompatible spaces, unavailable modalities and cross-tenant inputs. (planned) |
| `tests/retrieval/test_constraints_served.py` | Load a real relationship fixture where the best similarity violates a required edge. Require permitted lower-scored results and exact replenishment. Compare optimized and unoptimized results with a separate exhaustive graph oracle. | Contradictory predicates produce zero eligible results and typed shortfall. Unsupported operators and stale graph revisions refuse. Prohibited candidates remain absent from text, vector and topic branches. (planned) |
| `tests/retrieval/test_section_tree_served.py` | Ingest a three-level section tree without vectors. Invoke approved production reasoning and read complete ordered paths, spans and pruning evidence. Assert zero embedding/index calls. | Reject cycles, multiple roots, dangling parents, invalid spans and stale summaries. Exhaust each limit separately and together. Refuse before further work; preserve completed incomplete paths and tenant isolation. (planned) |
| `tests/retrieval/test_chunk_encoding_served.py` | Governed ingestion must encode the same long document with local-reset and absolute-offset policies. Capture actual token ranges and independent model calls. Recompute mean and final normalization independently, then query the single published vector through UnifiedQuery. | Reject overlap at least size, unsupported offsets, non-finite or mismatched vectors and failed chunks. Empty input cannot publish a vector. Policy-generation mismatch must refuse; failed replacement must retain the prior complete generation. (planned) |
| `tests/retrieval/test_column_advice_served.py` | Create two equally distributed text columns. Issue column-specific text-search queries, then select from column_vector_advice through Sql. Reverse observed demand and assert reversed recommendations. Independently verify recorded workload contributions. | Reject unembeddable types before recommendation scoring. Cover no observations, stale schema, denied tables and unavailable encoders. Assert zero new bindings, embedding calls and write-side effects. (planned) |
| `tests/retrieval/test_topic_fusion_served.py` | Bind two production topic backends sequentially to the same corpus and space. Query at weights 0, 0.5 and 1. Independently reproduce normalized scores and stable ordering from receipts. | Reject mismatched dimensions, model revision, preprocessing, space tuple and corpus generation. Reject invalid responsibilities, zero vectors and missing backends. Hidden-topic data must never affect ranking or evidence. (planned) |
| `tests/retrieval/test_mixed_traversal_topk_served.py` — MEDULLA-FEDERATED-QUERY-R039.4 | Reuse the S-01 two-hop traversal and parallel-edge fixture. Include ten permitted matches below unfiltered top-k. Run authenticated mixed traversal-plus-vector queries against that reference corpus and require stable edge identity. Include a query whose first k similarity candidates fail the traversal filter but later candidates survive. The independent oracle must confirm exactly k permitted results when available. Otherwise, require an explicit typed shortfall naming the permitted match count. | Fail acceptance for a silent undercount or premature truncation when enough permitted matches exist. Reject a wrong shortfall count or an unauthorized result or count. Test fewer than k surviving candidates and zero survivors. |
| `tests/retrieval/test_filtered_scan_benchmark_served.py` — MEDULLA-FEDERATED-QUERY-R040.4 | Benchmark filtered ANN and BM25 latency before and after the filter-aware scan change. Use the same fixed corpus and query workload. Run the independent S-01 filtered-search correctness oracle alongside both measurements. Read actual plans and candidate traces to prove pre-filtered candidate sets or bitmap filters reach index scans. | Fail acceptance if either search mode lacks a measured before/after result or correctness proof. Reject a changed corpus or workload presented as a comparison. Reject a plan that scans the full unfiltered index and discards non-matching rows afterward. |

The residual cases above retain the complete original R039 and R040 acceptance, independently of the new policy extensions.
Their served entry is UnifiedQuery through `crates/medulla-h-query-read/src/query/planning.rs::run_unified_with` and `crates/medulla-exec/src/exec.rs::execute`.
The mixed query must reach `crates/medulla-exec/src/exec.rs::traverse_op` and `crates/medulla-exec-incremental/src/exec/vector_rank.rs::rank_top`.
The filtered scan benchmark must reach that vector path and `crates/medulla-exec/src/exec.rs::rank_text` with real maintained indexes.
Record corpus digest, query workload, source revisions, index generations, benchmark environment, measured latency and oracle results.
The original R040 contract requires the comparison; it supplies no numerical latency target or claimed speedup.
These residual acceptance scenarios have not been executed. Existing parent receipts do not establish acceptance for the new leaf IDs.

For chunk numerical comparison, use absolute tolerance 1e-6 and relative tolerance 1e-5 for f32 aggregate outputs.
Pin the backend numerical mode and record any stricter tolerance required by its contract.
Exact token boundaries, counts, identities and generations permit no tolerance.
The fixture must include partial final chunks and nonzero overlap.
Different position modes require independently checked position inputs; an assumed difference in ranking is not proof.

For constraints, test required and forbidden directed edges plus typed entity predicates.
Set k above the number of surviving candidates and verify typed constraint-exhaustion shortfall.
For multimodal shortfall, include both missing vectors and unauthorized vectors.
Unauthorized items must contribute neither identifiers nor counts to the response.

For section traversal, rerun the existing community journey in `tests/retrieval/test_hierarchy_served.py`. (planned)
Document-section selection must not alter community stages or entity paths.
Rerun `tests/retrieval/test_feedback_served.py::test_uncalibrated_continuation_precedence`. (planned)
Invalid feedback, round exhaustion, other budget exhaustion, no new evidence and saturation must retain their existing precedence.
Neither section selection nor new fusion may claim sufficiency from an uncalibrated terminal result.

Restart before independent readback of published encoding generations, section revisions and retained receipts.
Record exact source revision, enabled features, test command, policy revisions, measured work and result.
Unavailable production bindings prevent served acceptance. Helper-only checks do not establish served acceptance.

## R084 planned ShEx acceptance

These are proposed tests in tests/shex_served.rs. None supplies execution evidence in this definition batch.
Each child has a focused case. The rollup requires every child and the served journey.

| Requirement | Planned proving test |
|---|---|
| MEDULLA-FEDERATED-QUERY-R084 | `served_shex_contract_journey` |
| MEDULLA-FEDERATED-QUERY-R084.1 | `wire_report_preserves_shape_map` |
| MEDULLA-FEDERATED-QUERY-R084.2 | `inline_and_live_data_selection` |
| MEDULLA-FEDERATED-QUERY-R084.3 | `bounded_constraints_report_results` |
| MEDULLA-FEDERATED-QUERY-R084.4 | `semantic_limits_remain_visible` |
| MEDULLA-FEDERATED-QUERY-R084.5 | `real_dispatch_reaches_shex_validator` |
| MEDULLA-FEDERATED-QUERY-R084.6 | `parse_and_dispatch_failures_are_distinct` |
| MEDULLA-FEDERATED-QUERY-R084.7 | `live_validation_obeys_read_authority` |
| MEDULLA-FEDERATED-QUERY-R084.8 | `served_shex_contract_journey` |

Start a real authenticated engine with the shex handler enabled and disposable durable storage.
Send actual ShexValidate requests through the existing native protocol.
Keep transport, authorization, dispatch, data export and medulla-shex validation real.
Observe handle_shex_validate, validate and shex_report_wire without substituting their results.
Record source SHA, binary digest, features, request identity, graph scope and terminal result.

Use a ShExJ schema with two focus nodes, one conforming and one nonconforming.
Assert result order, lexical node identities, labels, per-node reasons and the aggregate.
Repeat duplicate pairs and an empty map. Empty-map success must carry no whole-graph validation claim.
Check START and unknown-label outcomes separately from malformed JSON.
Submit malformed Turtle and an explicitly unsupported expression type.
Exercise a real live-export error or retain its missing proof as an open acceptance item.
A build without the handler must fail dispatch, not return a synthetic conforming report.
Use existing approved build infrastructure for that case; no feature change is requested here.

For live selection, write known authorized graph data and send empty and whitespace-only data_graph.
Compare with a matching inline Turtle request, then a different inline graph.
Prove inline data does not import rows or change stored schema.
Use a second graph and hidden rows to test the authority projection through dispatch.
Read graph and schema state independently before and after successful and refused requests.
A denied request must not disclose hidden triples through a reason or result.

Keep constraint tests bounded: node kinds, datatypes, a value set, facets, cardinality and closed/extra behavior.
Distinguish sequential EachOf from the first-success OneOf implementation.
Include shared-predicate, inverse and recursion-boundary fixtures as explicit semantic-limit evidence.
Record both expected semantics and actual results. Do not rewrite the oracle to hide a discrepancy.
Those cases cannot certify unsupported full-language behavior.
Crate parser tests cannot stand in for served ShExJ syntax, authorization or report projection.

## R085 planned evidence

The following are proving targets, not execution receipts. Runtime delivery requires the real producer and the linked Graft SDK consumer.

- **MEDULLA-FEDERATED-QUERY-R085:** All child tests and linked consumer evidence. Each child must pass; these definitions do not establish runtime delivery.
- **MEDULLA-FEDERATED-QUERY-R085.1:** `crates/medulla-result-types/src/source_query.rs::tests::approval_records_round_trip` (planned). Round trips preserve every binding. Invalid references, parameter types, nonfinite values, absent snapshot identity and zero/unbounded limits refuse.
- **MEDULLA-FEDERATED-QUERY-R085.2:** `crates/medulla-h-jobs/src/work_item/source_query_tests.rs::approval_requires_authority_and_native_commit`. An unregistered source refuses `SOURCE_QUERY_UNAUTHORIZED` and a changed schema digest refuses `SOURCE_QUERY_STALE_SOURCE`. A generic `IssueControlLease` of `source.query.approval` refuses `ACCESS_DENIED`. A wire `admission` is replaced by the one `source_query_authority` derives. A success writes one lease row through `source_query::issue` whose grant holds identity and digests and no SQL text or parameter value; its `query_digest` equals `compute_query_digest()`. No external SQL executes during approval. Registration: `crates/medulla-protocol-types-tests/src/carrier_tests.rs::approve_source_query_cannot_be_hidden_inside_a_generic_carrier` (L1) asserts `CarrierRefusal::NativeAuthority`, and the `crates/medulla-capabilities/tests/consistency/snapshots.rs` lists include `ApproveSourceQuery`.
- **MEDULLA-FEDERATED-QUERY-R085.3:** `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::changed_or_revoked_approval_refuses` (planned). Changing any request field, digest or expiry refuses `SOURCE_QUERY_UNAUTHORIZED`; another principal, agent, delegation chain or graph refuses `SOURCE_QUERY_UNAUTHORIZED`. A revoked or consumed lease refuses `SOURCE_QUERY_APPROVAL_REVOKED`, an expired one `SOURCE_QUERY_APPROVAL_EXPIRED`, a missing one `SOURCE_QUERY_UNAUTHORIZED`, an absent lease store `SOURCE_QUERY_VERIFICATION_UNAVAILABLE`, and a changed observed revision `SOURCE_QUERY_STALE_SOURCE`. Success returns `lease_revision` equal to the lease row revision and `valid_until_ms` equal to the smaller expiry. Verification writes nothing, grants no SQL effect and creates no bearer credential.
- **MEDULLA-FEDERATED-QUERY-R085.4:** `crates/medulla-federation/src/federation_sql_tests.rs::approved_source_query_has_no_write_effects`. Native parameter binding preserves values and query meaning. Supported projections, predicates, ordering and limits match the query oracle. Unknown dialects, functions or effects refuse without issuing approval.
- **MEDULLA-FEDERATED-QUERY-R085.5:** `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::real_dispatch_issues_and_verifies_approval` (planned). Real authenticated dispatch issues through `route_native_lifecycle_ops` → `source_query_approval::try_handle` → `work_item::try_handle` and verifies through `foreign_source_handlers::try_handle`. The foreign-source handler does not handle `ApproveSourceQuery`. No parallel planner, store or client-side approval authority appears.
- **MEDULLA-FEDERATED-QUERY-R085.6:** `crates/medulla-h-query-read/src/federation/source_query_tests.rs::limits_clamp_to_tenant_ceiling` proves the clamp and the knob table. `tests/source_query_approval_served.rs::bounded_stream_preserves_approval` (planned) proves the call site: through real dispatch, limits above the ceiling come back clamped and bound by `operation_digest`, a zero limit refuses `SOURCE_QUERY_LIMIT_EXCEEDED`, and the stub driver verifies at `start`, each `chunk` and `complete` and stops at the approved `max_rows`.
- **MEDULLA-FEDERATED-QUERY-R085.7:** `crates/medulla-result-types/src/source_query.rs::tests::errors_redact_literals_and_round_trip`. No variant formats a literal, the identity must be 64-hex, `code()` is distinct per kind and `SourceQueryError::ALL` lists all ten kinds. Failure after partial output stays failure in the SDK row (`SCION-SOURCE-INGEST-R004.10`).
- **MEDULLA-FEDERATED-QUERY-R085.8:** `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::approval_to_verification_journey` (planned). Two tenants: issue, verify, revoke with `TransitionControlLease`, verify again (`SOURCE_QUERY_APPROVAL_REVOKED`), and one cross-tenant verify refuses. The stub driver records zero database effects. Memory measurement over a real database is `SCION-SOURCE-INGEST-R004.12`.

## Source-backed acceptance targets and explicit holds
All targets below are planned acceptance, not executed tests or receipts. Use the real producer/consumer boundary named for each row and retain existing covered behavior.

- **`MEDULLA-FEDERATED-QUERY-R006.1` / EG:11. Source `2c2ffcf18d947730bc60a935fed942e1f82e9e8547f4509fe2941a34672fb8f3`:** `tests/forward_chain_served.rs::chain_covers_model_order_origin_refusal_restart_and_trace` (planned, L3) drives served `RunTemporalRules`. Two premise edges carry sentence and axiom origins. It exercises matching and nonmatching intervals and reads back the `DerivedFact` node with rule digest, graph generation and origin refs after a restart. Missing origins, unsupported rule versions, conflicting windows, malformed bounds and unauthorized writes refuse without changing the graph version.

- **`MEDULLA-FEDERATED-QUERY-R040.5` / EG:20. Source `07df52b453f0f1b7be7aec7bf790f087c3fc5e13500915011382a9fcd8d9d41a`:** Blocked until the owner binds admission, relation, retention and benchmark semantics. The benchmark compares fixed query-selectivity workloads at multiple corpus sizes. It reports rows/bytes/visits and demonstrates the declared cost bound. Read back new knowledge; prove prior records and model revision remain unchanged. Missing admission authority, relation target or bound refuses. No runnable acceptance is asserted before the missing policy is supplied.

- **`MEDULLA-FEDERATED-QUERY-R083.7` / EG:22:** Extend existing R083 behavior/model/refusal acceptance with the support-margin inputs and invariant that unsupported candidates lose. Add a served counterexample with a higher-confidence unsupported candidate and an evidence-supported lower-confidence candidate. Retain current two-candidate, class, abstention and evidence obligations. Producer/consumer path: Planned MERISTEM-RETRIEVAL-R006 prior probe -> served cross-modal query -> medulla_plan::execute -> arbitrate -> ArbitrationVerdict -> harness. R083.3/.6 identify the producer path. This audit does not claim it is implemented. Source review `544b7b0054e8c7cd9a76aedd0d665589d555a0bcf20d1f00679442574936af36`. Exercise the served Medulla producer and named consumer where that owner contract exists. Assert its defined output/refusal. These are planned cases only, not test or receipt evidence.

- **`MEDULLA-FEDERATED-QUERY-R081.10` / EG:25. Source `fb8d54d8554b8158da64f7c9e8bf02ea846e5b411768a0381c2682b2e6302dac`:** Serve a `RetrievalRound` over a fixture where one evidence node's `event_time`, `narrative_time` and `storage_time` disagree and another node lacks `event_time`. Assert `RoundRow.clock` picks `event_time` for the first (with `disagreement: true`, its source, provenance and policy revision `clock-precedence`, and a `retrieval.clock` premise) and `narrative_time` for the second. With a `second_pass` part of four slots: two filled gives sufficiency 0.5 and no queries; one filled gives three planned queries for the first three unmet slots, `budget_exceeded: false`; none filled gives three queries, `budget_exceeded: true` and the `RETRIEVAL_BUDGET_EXCEEDED` premise. A request without `second_pass` returns no `second_pass` field.

- **`MEDULLA-FEDERATED-QUERY-R028.1` / EG:29. Source `2eb8aadb1b6ccc2d5de77a4d1964fc04a4e944bccf9bcc1793e262f146af7583`:** Create one plain row and one row with resolved evidence/policy frames. Compare both with the same structured KnowledgeSet producer. Verify row id/score/projection are unchanged and both frame states are row-local. Independently omit provenance, policy and snapshot binding. Each case must return the typed refusal without a partial row. Keep R045 foreign-row pushdown behavior unchanged. Tests are acceptance targets only. No UQL implementation or served receipt is claimed.

- **`MEDULLA-FEDERATED-QUERY-R005.1` / EG:31. Source `973de1c3b38646a438d057299d8070070f0ef7a2056bb30acff6d1a3814df513`:** For asymmetry, `(a,p,b)` alone is the clean control. Adding `(b,p,a)` creates a violation. It cites the declared asymmetric axiom, both edge ids and evidence refs at pinned graph/ontology revisions. A missing reverse edge is not a violation. Serve positive/control pairs for temporal conflict, cardinality, self-loop and ontology defect. Combine two independent defects and require both diagnostics. Refuse a stale pinned ontology revision with `ONTOLOGY_REVISION_STALE`; kind-specific fields are required by the `ViolationDetail` type, and an unknown kind fails to decode (L1 `violation_round_trips_and_rejects_unknown_kind`). Read back graph state to prove validation made no mutation. Retraction remains denied absent explicit authorization.

- **`MEDULLA-FEDERATED-QUERY-R078.7` / EG:59. Source `fd5990a7c9f30e1e1aa0eed9aa08efef4e2ebc8f5f34387598f1c9e577c458dc`:** Seed one `Organization`, `Role`, `DataAsset` (with `series_id` and two points, one after the snapshot) and `SecurityClearance` node per tenant, one synced node with `source` and `EXTERNAL_VERSION_PROPERTY`, and one node whose `clearance` exceeds the caller's labels. Serve `COMPANY CONTEXT` and `COMPANY CONTEXT CATEGORY <each>` as two tenants with differing clearances. Assert each row's provenance `category`, `entity_id`, `source_id`, `source_revision`, `clearance`; the time-series row `ts:<series_id>:<timestamp_ms>` is the point at or before the snapshot and carries no value; the over-cleared node and the other tenant's nodes are absent and no time-series read happens for a dropped data asset. Refusals: `PLAN_SCOPE_UNVERIFIED` with zero reads, `COMPANY_MAPPING_MISSING` for a category whose class the schema lacks, `UQL_E_COMPANY_CATEGORY` for an unknown name. `SNAPSHOT_TIME_UNKNOWN` for a time-series read at a revision the commit log does not reach (unit: `crates/medulla-exec/src/exec/company_context.rs::tests::a_revision_without_a_commit_instant_refuses_the_time_series_read`). Unit: `crates/medulla-exec/src/exec/company_context.rs::tests::fixed_category_order_and_clearance_subset` (L1). Current scope-planning acceptance remains covered by R078.1-.6.

- **`MEDULLA-FEDERATED-QUERY-R081.9.7.7` / GRAPHOS:24. Source `b2e5de8386b3ca72b59a81ca5fa3193eaf7736af86aca472a720b9e4511961c0`:** Serve all three granularities over a nested authorized section tree. Compare selected path/span ids with an independent tree oracle. Instrument external model, embedding and vector calls and require zero calls on every positive query. Malformed or stale section records and exhausted depth/visit/token limits refuse before extra dispatch. Tenant isolation and existing community traversal outputs remain unchanged. No runtime proof is claimed.

- **`MEDULLA-FEDERATED-QUERY-R081.9.7.8` / GRAPHOS:25. Source `6797cff839c16c3b9c3877d6bbf48bf8953eae8696087abc99f2b57147daed93`:** Once the owner supplies TOC generation and versioned positive finite `max_lines` and `max_bytes`, index a multisection fixture offline. Read a bounded middle span and verify exact line numbers and source digest. Refuse stale document/TOC revision, invalid or too-wide range, a response above the bound, and whole-file requests. Verify current Arbora space/section links still resolve. Until producer and caps are named, no served acceptance is claimed.

- **`MEDULLA-FEDERATED-QUERY-R040.2.7` / GRAPHOS:28. Source `f7654cd07d4d95f32f09fec742c4172b35c689749b3228aef9424830b1f7cc1b`:** Serve the same corpus/backend with two candidates whose assignments differ. Independently recompute both topic components and final scores. Change only one candidate’s responsibility vector and prove only the expected candidate contribution/order changes. Refuse missing/duplicate document assignment, stale document or corpus revision, backend mismatch and embedding-space mismatch before truncation. Verify hard exclusions still hold and `run_unified_with` records the assignment/backend revision in the existing topic receipt. No implementation or served receipt is claimed.

## Planned mapped acceptance
No test named here has run. Names describe acceptance obligations, not evidence.

- **`MEDULLA-FEDERATED-QUERY-R081.8.100` (AU:77. Source `213700ec5b9e8648657ec47d0c587483a978db10f4661475b467be451d3bb2e1`):** Same-retriever feedback reuse succeeds. Retriever-version changes require validation. Failed, stale or missing transfer receipts refuse retrieval. Verify the receipt binds the strategy digest and target retriever. Keep feedback budgets unchanged. Rejected critiques must not change the active strategy. Producer/consumer boundary: Authenticated crossmodal -> `medulla-plan::exec` R081.8 feedback -> selected retriever. Preserve existing R081.8.1-.6 tiering, feedback and refusal behavior. Require exact source revision, input/output digests, caller and independent readback where specified. These cases are planned only. No implementation or receipt is asserted.

- **`MEDULLA-FEDERATED-QUERY-R053.100` (EG:37. Source `803f4e4ffbcd939af750e23451469835555beaa37e14ce555ffd0a59c0a3ac48`):** Build-time test enters the Cypher query-construction path. Check generated property keys for plain, reserved, spaced, Unicode and embedded-backtick names. Parse safe output against the Cypher grammar. An unquoted or malformed generated key fails the build. Keep values parameterized, preserve ForeignSourceSpec registration and Spark batch-only capability, and add no served API or runtime receipt. Gate evidence binds renderer source revision, fixture digest and test result.

- **`MEDULLA-FEDERATED-QUERY-R032.100` (AU:43. Source `327ced0e0605f34366c662017d82ac892a481c5ca5f40bba2f3693ba6a5f7649`):** Graph fixtures cover ancestors and descendants across three layers (`layer` = `service`, `os`, `hardware`), with `:Observation` nodes of dataset `deploys` (`outcome` `failure`/`success`, `observationTime` inside and outside the window) linked by `:observedEntity`, a cycle boundary and one node with no observations. Verify both directions, the `failure_rate`, `layer_contribution` and `path_risk` values, `partial: true` with `aggregate_risk` null, the `dataset_digest` and `request_digest` byte forms, `HISTORY_DATASET_UNAVAILABLE` for an absent and for a hidden dataset, a `HISTORY_MALFORMED` warning for an unknown `outcome`, and an `impact` channel identical to the same query without the `RISK HISTORY` tail. Unit tests: `crates/medulla-exec/src/exec/propagate_history.rs::tests::path_risk_and_cycles` and `crates/medulla-uql/src/parser/traverse.rs::tests::risk_history_tail_parses_prints_and_refuses`. Producer/consumer boundary: Medulla owns graph impact query/risk decision; Meristem requests and consumes the result. Existing numeric risk helpers are not this two-direction historical impact contract. Require exact source revision, input/output digests, caller and independent readback where specified. These cases are planned only. No implementation or receipt is asserted.

## Final mapped planned acceptance
No cases listed here have run. They describe required future acceptance, not evidence.

- **`MEDULLA-FEDERATED-QUERY-R086.100` / EG:14. Source `7223250e7f899a187aad0b152e597c6174b772c49779ca2bdd12d3ba68f4f5ef`:** Acceptance is blocked until model, evidence-class, authorization and Meristem receipt decisions are published. A served ordered three-source fixture includes an unseen-at-fit entity. Return candidates with tuple order, graph/model/policy revisions and evidence class. Leave graph revision unchanged. Changing source order must change request digest. Refuse unary tuples, unresolved/unauthorized sources, stale revisions and malformed relation constraints. Confirm `GraphLearnPredict` binary results and write authority are unchanged. No producer test is currently defined as runnable. Parent `MEDULLA-FEDERATED-QUERY-R086` is linked to this sole required child. Both remain SPECIFIED.

- **`MEDULLA-FEDERATED-QUERY-R081.101` / AU:126. Source `deca151180a749cb3784d9946da0de17205eca89c92e5eb4f275859e1d4be165`:** Build state once, then rerank under two query contexts and reversed candidate order. Assert the state digest stays identical and per-document scores remain aligned. Assert no decoder/model-generation call. Compare measured interaction cost with the same full-token baseline. Refuse stale document/encoder revisions, malformed segment coverage or any query-time state rewrite. Producer/consumer: Medulla retrieval owns document-state construction and PlanCtx reranking. Query embeddings/context remain query inputs and do not alter the reusable state. Preserve existing FQR R081 tiering and selection bounds. Parent `MEDULLA-FEDERATED-QUERY-R081` remains intact.

- **`MEDULLA-FEDERATED-QUERY-R081.102` / GRAPHOS:27. Source `baac22c9fb42470957b5b91499c6e42e1bb2410d24446d15f6f364638c88138e`:** Distill and read back an artifact meeting held-out quality threshold. Serve queries and assert zero model-service calls plus scorer-digest binding. Below-threshold, missing held-out evidence, stale corpus/index or teacher revision all refuse activation. Verify the prior scorer remains active. Producer/consumer: Medulla owns retrieval learning/ranking and the stored scorer. Meristem may execute evaluation. Arbora catalog ranking is separate. Use the existing authenticated UnifiedQuery -> run_unified_with planning route. Do not invent a public operation name. Parent `MEDULLA-FEDERATED-QUERY-R081` remains intact.

## Mapped retrieval-selection acceptance
No case listed here has run.

- **`MEDULLA-FEDERATED-QUERY-R081.100` / EG:41. Source `bceeed106b5db2933cf5161d58b4203fc7afe9d714503a31d68323992906c23b`:** Compare served retrieval on a tiny fixture with an independent exhaustive nonnegative-sparse oracle. Include two highly correlated documents and an alternative diverse pair. Assert exact selection, coefficients, residual and deterministic order. Refuse embedding-space mismatch, invalid policy and non-convergence. Verify existing tenant and result-count filters still apply. Producer/consumer: Medulla retrieval selection owns the joint objective and set result. The existing served UnifiedQuery/retrieval path consumes it. Preserve R081.1-.9 selection and tenant bounds. No new caller-controlled score authority. Parent `R081` remains intact.

## Planned served acceptance — viewport query

No test in this section has run.

- `MEDULLA-FEDERATED-QUERY-R081.103`: serve scatter and line variants over a real indexed source of at least 1,000,000,000 points. Verify viewport-derived bin caps and `min(requested_byte_ceiling, formula_cap)` encoded-byte behavior at minimum/maximum sizes, source/cardinality/index revision and line gaps. Missing, invalid and too-small requested ceilings refuse before scanning. Pan/zoom changes query digest. Exact-point and aggregate-bin selections remain revision-bound. Stale index/source, denied selection, invalid/exceeded cap and any full-source transfer fail acceptance.
- Pan/zoom and exact/aggregate selection prove viewport-bound tokens. Missing index, stale revision, denied point/bin and invalid/exceeded caps refuse. Verify no full-source payload or silently dropped bins.

## MEDULLA-FEDERATED-QUERY-R058.4 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Model | `MEDULLA-FEDERATED-QUERY-R058.4.1` | A serde round trip keeps every field and rejects `max_steps = 5`. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R058.4.2` | Unit tests cover linking, each dialect choice and one corrected step. |
| Wiring | `MEDULLA-FEDERATED-QUERY-R058.4.3` | A dispatch test observes one schema read per request. |
| Refusal | `MEDULLA-FEDERATED-QUERY-R058.4.4` | Each case returns its code and no rows. |
| Evidence | `MEDULLA-FEDERATED-QUERY-R058.4.5` | A test reads the step list and the digest. |
| Hot-path proof | `MEDULLA-FEDERATED-QUERY-R058.4.6` | `tests/nl_query_bounded_steps.rs::second_step_corrects_parse_error` passes, and the nightly `cargo bench --features server,security,nl-query --bench nl_steps` meets `nl_steps/one_step` (10 ms p99) and `nl_steps/corrected_two_steps` (20 ms p99). |

Snapshot grounding acceptance for `MEDULLA-FEDERATED-QUERY-R058.4.7.1` uses the `medulla-plan` NL context suite. It covers full-snapshot discovery beyond 4096 nodes, attribution property repairs, named-source authority, JOIN scope and mixed fusion scope. Feature-enabled tests check source scope replacement and spatial/tensor layers. Served tests must show that each caller sees only names from its owner-authorized registry.

`MEDULLA-FEDERATED-QUERY-R058.4.7.2` remains open. Acceptance must cover the native identifier schemas named in that row. The parent `MEDULLA-FEDERATED-QUERY-R058.4.7` remains open until both children complete.

Ontology-name acceptance for `MEDULLA-FEDERATED-QUERY-R058.4.8` uses the mapped-property and ambiguity tests in the same suite.

`MEDULLA-FEDERATED-QUERY-R058.4.9` is proven by the served test `tests/nl_query_grounding.rs::inline_adapter_refused_named_source_grounds`: a natural-language plan with an inline HTTP adapter refuses `NL_SCHEMA_UNBOUND_FOREIGN_SOURCE` before any source can run, and a plan naming a source the caller registered grounds.

Hot-path proof for `MEDULLA-FEDERATED-QUERY-R058.4`: `tests/nl_query_bounded_steps.rs::second_step_corrects_parse_error`.

## MEDULLA-FEDERATED-QUERY-R088 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Model | `MEDULLA-FEDERATED-QUERY-R088.1` | A serde round trip keeps every field and the default row shape. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R088.2` | A unit test shows that hidden rows do not displace visible rows. |
| Wiring | `MEDULLA-FEDERATED-QUERY-R088.3` | A dispatch test observes one snapshot for rows and summaries. |
| Refusal | `MEDULLA-FEDERATED-QUERY-R088.4` | The test asserts the code and no partial rows. |
| Evidence | `MEDULLA-FEDERATED-QUERY-R088.5` | A test reads the header fields. |
| Hot-path proof | `MEDULLA-FEDERATED-QUERY-R088.6` | The served test passes, and the measured cost meets the budget. |

Hot-path proof for `MEDULLA-FEDERATED-QUERY-R088`: `tests/uql_governed_summary.rs::governed_rows_carry_summary`.

## MEDULLA-FEDERATED-QUERY-R089 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Model | `MEDULLA-FEDERATED-QUERY-R089.1` | A serde round trip keeps every field and rejects an unknown failure mode. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R089.2` | Unit tests cover each failure mode. |
| Wiring | `MEDULLA-FEDERATED-QUERY-R089.3` | A dispatch test reads the policy node and returns the verdict. |
| Refusal | `MEDULLA-FEDERATED-QUERY-R089.4` | Tests assert the code and a failed verdict with rows. |
| Evidence | `MEDULLA-FEDERATED-QUERY-R089.5` | A test reads the three fields. |
| Hot-path proof | `MEDULLA-FEDERATED-QUERY-R089.6` | The served test passes, and the measured cost meets the budget. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R089.7` | `crates/medulla-h-graph-gateway-graph-ops/src/graph_ops/discover_quality.rs::tests::drift_mode_reads_monitor_and_names_adapter` sets `drift` and names the adapter and shard generations. |

Hot-path proof for `MEDULLA-FEDERATED-QUERY-R089`: `tests/discover_quality_verdict.rs::sparse_index_fails_closed`.

## MEDULLA-FEDERATED-QUERY-R090 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Model | `MEDULLA-FEDERATED-QUERY-R090.1` | A serde round trip keeps every field and rejects `hops = 3`. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R090.2` | Unit tests cover fusion, decay, the neutral date and the frontier cap. |
| Wiring | `MEDULLA-FEDERATED-QUERY-R090.3` | A dispatch test observes one planner call and batched neighbor reads. |
| Refusal | `MEDULLA-FEDERATED-QUERY-R090.4` | Each case returns its code and no rows. |
| Evidence | `MEDULLA-FEDERATED-QUERY-R090.5` | A test reads each field. |
| Hot-path proof | `MEDULLA-FEDERATED-QUERY-R090.6` | `tests/retrieval/test_discover_planning_served.py::test_deep_recency_multihop` passes, and the nightly `cargo bench --features server,security,query --bench discover_planning` meets `discover/standard_1m` (15 ms p99) and `discover/deep_overhead` (40 ms p99). |
| Wiring | `MEDULLA-FEDERATED-QUERY-R090.7` | `tests/retrieval/test_discover_planning_served.py::test_deep_arms_use_scoped_adapter` reads `plan.expansions[].adapter_digest`, one per expansion, and asserts it is absent with no adapter. |

Hot-path proof for `MEDULLA-FEDERATED-QUERY-R090`: `tests/retrieval/test_discover_planning_served.py::test_deep_recency_multihop`.

## MEDULLA-FEDERATED-QUERY-R073.2 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Evidence | `MEDULLA-FEDERATED-QUERY-R073.2` | `crates/medulla-federation/src/federation_opt/tests.rs::protocol_matrix_bounds_pushdown`: A unit test fails when a declared protocol lacks a row. It refuses a pushdown kind outside the row. |

## MEDULLA-FEDERATED-QUERY-R091 acceptance

| Case | Row | Proving test and observation |
|---|---|---|

| Model | `MEDULLA-FEDERATED-QUERY-R091.1` | `crates/medulla-federation/src/federation_opt/plan_evolution.rs::tests::observation_store_bounds` (planned): A serde round trip keeps every field and rejects an unknown kind; the store evicts at its bound. |

| Behavior | `MEDULLA-FEDERATED-QUERY-R091.2` | `crates/medulla-federation/src/federation_opt/plan_evolution.rs::tests::keep_or_revert_by_measurement` (planned): A faster equal candidate is kept, and a slower or unequal candidate is reverted. |

| Wiring | `MEDULLA-FEDERATED-QUERY-R091.3` | `crates/medulla-federation/src/federation_opt/run.rs::tests::kept_plan_overrides_join_choice_but_not_refusal` (planned): a kept `FullFetch` replaces a `BindJoin` choice, a kept `BindJoin` with keys over `max_bind_keys` does not apply, a `Refuse` stays a refusal, and the trace names the kept digest only when the choice changed. |

| Refusal | `MEDULLA-FEDERATED-QUERY-R091.4` | `crates/medulla-federation/src/federation_opt/plan_evolution.rs::tests::evolution_refusals` (planned): Each case returns its code, and the active plan stays the baseline. |

| Evidence | `MEDULLA-FEDERATED-QUERY-R091.5` | `crates/medulla-server/src/downtime_plan_evolution.rs::tests::receipt_names_measurements` (planned): the receipt carries replays, p50 and bytes before and after; a served `EXPLAIN` lists them in `kept_plans`. |

| Hot-path proof | `MEDULLA-FEDERATED-QUERY-R091.6` | `tests/federation/test_plan_evolution_served.py::test_kept_plan_measurably_faster_and_mismatch_reverts` (planned): The kept plan improves p50 by 10% or more, the unequal candidate reverts, and the overhead meets the budget. |

Hot-path proof for `MEDULLA-FEDERATED-QUERY-R091`: `tests/federation/test_plan_evolution_served.py::test_kept_plan_measurably_faster_and_mismatch_reverts` (planned).

## MEDULLA-FEDERATED-QUERY-R653.7 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Citation | `MEDULLA-FEDERATED-QUERY-R653.7` | `tests/retrieval/test_web_citation_served.py::test_hybrid_hit_cites_source_url`: A served fused hit cites the URL, the retrieval time and the query. |

## Context engine and governance query rows

| Row | Proving test |
|---|---|
| `MEDULLA-FEDERATED-QUERY-R703` | See each child. |
| `MEDULLA-FEDERATED-QUERY-R703.1` | `crates/medulla-exec-incremental/src/access_check.rs::request_round_trips` |
| `MEDULLA-FEDERATED-QUERY-R703.2` | `crates/medulla-exec-incremental/src/access_check.rs::timeout_drops_hits` |
| `MEDULLA-FEDERATED-QUERY-R703.3` | `tests/retrieval/test_access_check_served.py::test_denied_hit_never_enters_bundle` |
| `MEDULLA-FEDERATED-QUERY-R703.4` | `tests/retrieval/test_access_check_served.py::test_missing_port_fails_closed` |
| `MEDULLA-FEDERATED-QUERY-R703.5` | `tests/retrieval/test_access_check_served.py::test_drop_reasons_read_back` |
| `MEDULLA-FEDERATED-QUERY-R703.6` | `cargo bench -p medulla-plan --bench access_check` |
| `MEDULLA-FEDERATED-QUERY-R703.100` | `scripts/tests/test_bench_gate_p99.py::test_p99_over_ceiling_fails_and_missing_sample_fails` |
| `MEDULLA-FEDERATED-QUERY-R704` | See each child. |
| `MEDULLA-FEDERATED-QUERY-R704.1` | `crates/medulla-retrieval/src/knowledge_scope.rs::scope_round_trips` |
| `MEDULLA-FEDERATED-QUERY-R704.2` | `crates/medulla-retrieval/src/knowledge_scope.rs::scope_prefilters_before_truncation` |
| `MEDULLA-FEDERATED-QUERY-R704.3` | `tests/retrieval/test_knowledge_scope_served.py::test_agent_sees_only_scoped_sources` |
| `MEDULLA-FEDERATED-QUERY-R704.4` | `tests/retrieval/test_knowledge_scope_served.py::test_scope_refusals` |
| `MEDULLA-FEDERATED-QUERY-R704.5` | `tests/retrieval/test_knowledge_scope_served.py::test_scope_digest_recorded` |
| `MEDULLA-FEDERATED-QUERY-R704.6` | `cargo bench -p medulla-plan --bench knowledge_scope` |
| `MEDULLA-FEDERATED-QUERY-R705` | See each child. |
| `MEDULLA-FEDERATED-QUERY-R705.1` | `crates/medulla-retrieval/src/feedback_boost.rs::feedback_round_trips` |
| `MEDULLA-FEDERATED-QUERY-R705.2` | `crates/medulla-retrieval/src/feedback_boost.rs::boost_decays_and_clamps` |
| `MEDULLA-FEDERATED-QUERY-R705.3` | `tests/retrieval/test_feedback_boost_served.py::test_upvote_raises_rank` |
| `MEDULLA-FEDERATED-QUERY-R705.3` | `crates/medulla-retrieval/src/feedback_boost.rs::tests::implicit_events_map_cited_and_uncited_returned_rows` |
| `MEDULLA-FEDERATED-QUERY-R705.3` | `crates/medulla-h-graph-gateway-graph-ops/src/graph_ops/retrieval_feedback.rs::tests::wire_stamp_is_replaced_and_implicit_kinds_refused` |
| `MEDULLA-FEDERATED-QUERY-R705.4` | `tests/retrieval/test_feedback_boost_served.py::test_feedback_refusals` |
| `MEDULLA-FEDERATED-QUERY-R705.5` | `tests/retrieval/test_feedback_boost_served.py::test_boost_listed_per_hit` |
| `MEDULLA-FEDERATED-QUERY-R705.6` | `cargo bench -p medulla-plan --bench feedback_boost` |
| `MEDULLA-FEDERATED-QUERY-R706` | See each child. |
| `MEDULLA-FEDERATED-QUERY-R706.1` | `crates/medulla-plan/tests/policy_mask.rs::policies_round_trip` |
| `MEDULLA-FEDERATED-QUERY-R706.2` | `crates/medulla-plan/tests/policy_mask.rs::one_rewrite_serves_every_language` |
| `MEDULLA-FEDERATED-QUERY-R706.3` | `tests/federated/test_policy_mask_served.py::test_masked_column_over_sql_and_uql` |
| `MEDULLA-FEDERATED-QUERY-R706.4` | `crates/medulla-exec-incremental/src/policy_mask.rs::tests::loader_refuses_a_policy_naming_an_unregistered_tag`, `tests/federated/test_policy_mask_served.py::test_mask_refusals` |
| `MEDULLA-FEDERATED-QUERY-R706.5` | `tests/federated/test_policy_mask_served.py::test_explain_lists_policies` |
| `MEDULLA-FEDERATED-QUERY-R706.6` | `cargo bench -p medulla-plan --bench policy_mask` |
| `MEDULLA-FEDERATED-QUERY-R707` | See each child. |
| `MEDULLA-FEDERATED-QUERY-R707.1` | `crates/medulla-rdf/tests/sparql_update.rs::update_forms_parse` |
| `MEDULLA-FEDERATED-QUERY-R707.2` | `crates/medulla-rdf/tests/sparql_update.rs::multi_operation_update_is_atomic` |
| `MEDULLA-FEDERATED-QUERY-R707.3` | `tests/federated/test_sparql_update_served.py::test_insert_then_select` |
| `MEDULLA-FEDERATED-QUERY-R707.4` | `tests/federated/test_sparql_update_served.py::test_update_refusals` |
| `MEDULLA-FEDERATED-QUERY-R707.5` | `tests/federated/test_sparql_update_served.py::test_update_receipt_reads_back` |
| `MEDULLA-FEDERATED-QUERY-R707.6` | `cargo bench -p medulla-server --features sparql-http,redb,test-support --bench sparql_update` (p99 key `sparql_update_insert_10k`) |
| `MEDULLA-FEDERATED-QUERY-R708` | See each child. |
| `MEDULLA-FEDERATED-QUERY-R708.1` | `crates/medulla-source-types/src/stored_query.rs::tests::stored_query_round_trips` |
| `MEDULLA-FEDERATED-QUERY-R708.2` | `crates/medulla-plan/tests/stored_query.rs::on_change_refreshes` |
| `MEDULLA-FEDERATED-QUERY-R708.3` | `tests/federated/test_stored_query_served.py::test_put_then_call` |
| `MEDULLA-FEDERATED-QUERY-R708.4` | `tests/federated/test_stored_query_served.py::test_stored_query_refusals` |
| `MEDULLA-FEDERATED-QUERY-R708.5` | `tests/federated/test_stored_query_served.py::test_staleness_reported` |
| `MEDULLA-FEDERATED-QUERY-R708.6` | `cargo bench -p medulla-plan --bench stored_query` |
| `MEDULLA-FEDERATED-QUERY-R709` | See each child. |
| `MEDULLA-FEDERATED-QUERY-R709.1` | `crates/medulla-rdf-geosparql/tests/geosparql.rs::functions_registered` |
| `MEDULLA-FEDERATED-QUERY-R709.2` | `crates/medulla-rdf-geosparql/tests/geosparql.rs::topology_matches_kernel` |
| `MEDULLA-FEDERATED-QUERY-R709.3` | `tests/federated/test_geosparql_served.py::test_within_query` |
| `MEDULLA-FEDERATED-QUERY-R709.4` | `tests/federated/test_geosparql_served.py::test_geo_refusals` |
| `MEDULLA-FEDERATED-QUERY-R709.5` | `tests/federated/test_geosparql_served.py::test_explain_names_spatial_index` |
| `MEDULLA-FEDERATED-QUERY-R709.6` | `cargo bench -p medulla-server --features sparql-http,geosparql,redb,test-support --bench geosparql` |
| `MEDULLA-FEDERATED-QUERY-R709.7` | `crates/medulla-rdf-geosparql/tests/geosparql.rs::indexed_and_scanned_results_are_equal` (planned) |

## Shared query workspace

| Row | Proving test |
|---|---|
| `MEDULLA-FEDERATED-QUERY-R708.7` | `tests/federated/test_stored_query_served.py::test_workspace_share_schedule_and_lint` |

## Agent-memory substrate claims
| Case | Requirement | Proving test |
|---|---|---|
| One UQL plan across graph, vector, SQL, SPARQL and epistemic stages (rollup) | `MEDULLA-FEDERATED-QUERY-R720` | Rollup: satisfied when the test of every child passes. |
| Epistemic row fields | `MEDULLA-FEDERATED-QUERY-R720.1` | `crates/medulla-exec-incremental/src/rowset.rs::tests::epistemic_fields_pass_through` |
| Confidence, bitemporal and time-decay stages | `MEDULLA-FEDERATED-QUERY-R720.2` | `crates/medulla-plan/tests/uql_epistemic_stages.rs::confidence_asof_decay` |
| Embedding-similarity clustering stage | `MEDULLA-FEDERATED-QUERY-R720.3` | `crates/medulla-plan/tests/uql_epistemic_stages.rs::cluster_by_embedding_is_deterministic` |
| Wiring | `MEDULLA-FEDERATED-QUERY-R720.4` | `tests/uql_single_plan_all_modalities.rs::served_program_runs_one_plan` |
| Refusal | `MEDULLA-FEDERATED-QUERY-R720.5` | `crates/medulla-plan/tests/uql_epistemic_stages.rs::decay_and_cluster_refusals` |
| Hot-path proof | `MEDULLA-FEDERATED-QUERY-R720.6` | `tests/uql_single_plan_all_modalities.rs::five_stage_kinds_one_plan` |
| Modalities are views over one RowSet algebra in one store (rollup) | `MEDULLA-FEDERATED-QUERY-R721` | Rollup: satisfied when the test of every child passes. |
| Each modality implements the modality contract | `MEDULLA-FEDERATED-QUERY-R721.1` | `crates/medulla-modality/tests/rowset_views.rs::seven_modalities_implement_contract` |
| Wiring and store authority | `MEDULLA-FEDERATED-QUERY-R721.2` | `crates/medulla-persistence-shardops/src/durable_stores.rs::tests::each_plan_modality_maps_to_one_store` |
| Wiring and store authority (bootstrap registration) | `MEDULLA-FEDERATED-QUERY-R721.2` | `crates/medulla-server/src/plan_modalities.rs::tests::bootstrap_registers_every_plan_modality` |
| Wiring and store authority (fold) | `MEDULLA-FEDERATED-QUERY-R721.2` | `crates/medulla-exec/src/modality_fold.rs::tests::fold_modality_keeps_contract_rows_and_refuses_foreign_kinds` |
| Refusal (retired) | `MEDULLA-FEDERATED-QUERY-R721.3` | No test; retired, see R721.1. |
| Hot-path proof: cross-modal queries with default configuration | `MEDULLA-FEDERATED-QUERY-R721.4` | `tests/advanced_crossmodal_roundtrip.rs::fresh_engine_answers_cross_modal_query` |

- `MEDULLA-FEDERATED-QUERY-R722`: See each child.
- `MEDULLA-FEDERATED-QUERY-R722.1`: `crates/medulla-types/tests/pack_source.rs::access_kinds_map_to_foreign_source_kinds`.
- `MEDULLA-FEDERATED-QUERY-R722.2`: `crates/medulla-h-admin-tests/src/connector_pack_served/pack_source.rs::held_serves_none_approved_serves_rows_and_changed_contract_returns_to_held`; `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::approve_source_requires_current_head_and_contract_digest` proves the admitted approval CAS; `tests/federated/test_pack_source_served.py::test_import_registers_through_the_one_catalog` proves the served catalog import.
- `MEDULLA-FEDERATED-QUERY-R722.4`: `tests/federated/test_pack_source_served.py::test_secret_guard_held_and_unavailable_refuse_with_named_codes`.
- `MEDULLA-FEDERATED-QUERY-R722.5`: `tests/federated/test_pack_source_served.py::test_rows_carry_contract_provenance_and_nothing_is_copied`.
- `MEDULLA-FEDERATED-QUERY-R722.6`: `tests/federated/test_pack_source_served.py::test_uql_joins_native_fact_to_live_connector_rows_with_zero_copy`.

## MEDULLA-FEDERATED-QUERY-R058.5 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Behavior | `MEDULLA-FEDERATED-QUERY-R058.5` | `nl_regressions::planner_sends_configured_extra_body_and_honours_read_timeout` sees the extra body at a stub server and a timeout inside 3 s. |
| Default | `MEDULLA-FEDERATED-QUERY-R058.5` | `nl_regressions::planner_request_defaults_disable_thinking` sees `enable_thinking=false` in the body. |
| Refusal | `MEDULLA-FEDERATED-QUERY-R058.5` | `nl_regressions::planner_refuses_invalid_request_config_with_typed_errors` returns each `NlConfigError` variant. |
| Served refusal | `MEDULLA-FEDERATED-QUERY-R058.5` | `nl_config_refusal_tests::invalid_planner_config_is_refused_with_code_and_key` sees `ENGINE_UNAVAILABLE` and the bad key in the detail. |
| Raw value | `MEDULLA-FEDERATED-QUERY-R058.5` | `nl::tests::unparseable_env_values_are_refused_with_source_and_raw_value` sees the env name or config key and the raw text in the detail. |

## MEDULLA-FEDERATED-QUERY-R040.5 planned acceptance — low-storage ANN

These are planned acceptance cases. They have not run. They establish no native, served, deployed, or benchmark evidence. Each case uses a fresh temporary durable engine and two authorized tenants. It uses the real source and index lifecycle and a separate evidence reader. Each case pins the source-text snapshot and digest. It pins the `EmbeddingSpaceRef` model, revision, tokenizer, and preprocessing identity. It also pins the `DocumentEncodingPolicy`, the compact graph policy, the lane-private build workspace, and every finite budget. Each case enters through the existing `UnifiedQuery`, `run_unified_with`, and `PlanCtx` path. No case injects a finished ranking or receipt.

| Row | Planned proving case | Required positive and negative observations |
|---|---|---|
| `MEDULLA-FEDERATED-QUERY-R040.5.1` | `crates/medulla-ann` accounting and manifest tests | The test round-trips source reference, space, policy, generation, build workspace, byte components, and ceilings. It compares the recorded sum with an independent checked-add oracle. It refuses a missing source digest, a mixed space or policy, overflow, and persisted or peak over-budget values. The active generation stays unchanged. |
| `MEDULLA-FEDERATED-QUERY-R040.5.2` | `crates/medulla-ann` compact-artifact and exact-oracle tests | The test builds one fixture in compact and compatibility modes. It decodes bounded adjacency, codes, and tombstones and keeps stable IDs. It compares candidate membership with the exact full-vector oracle. It refuses a malformed version, degree, code shape, duplicate ID, dangling edge, and source-generation mismatch. |
| `MEDULLA-FEDERATED-QUERY-R040.5.3` | Core `EmbeddingProvider::regenerate_eligible` plus embeddingless compact query and rescore integration | The test changes one source revision and verifies selective regeneration. A compact query makes no source fetch. Exact rescore stays under source, byte, and item ceilings. The provider refuses a stale digest, model space, encoding policy, generation, or failed replacement. The prior complete generation stays active. |
| `MEDULLA-FEDERATED-QUERY-R040.5.4` | Core `EmbeddingProvider` multi-source batch and cache seam | The test sends duplicate source rows and verifies one counted provider effect. It exercises bounded batches and the exact-key cache. It verifies that keys hold tenant, source digest, space, and policy. It refuses exhausted budgets, wrong vectors, provider failures, stale keys, and foreign-tenant lookups. `TextEmbedder` stays unchanged. |
| `MEDULLA-FEDERATED-QUERY-R040.5.5` | Compact graph pruning tests | With pruning disabled, the topology is byte-identical. With a pinned policy, edges are deterministic, hubs stay, no edge dangles, and the graph stays connected. The test refuses invalid bounds, missing digests, policy mismatch, and disconnected output. It reports measured recall and storage per fixture. |
| `MEDULLA-FEDERATED-QUERY-R040.5.6` | `tests/retrieval/test_low_storage_ann_served.py::test_selectivity_bound_and_readback` | The test builds, updates, restarts, queries, and reads the receipt independently through authenticated `UnifiedQuery`. It compares fixed corpus and selectivity workloads with the exact full-scan oracle. It reads source-text, model, and build-space digests and the generation. It reads bytes, rows, visits, p50, p99, rescore, batch, and cache counters. It reads recall@k. It refuses budget exhaustion, a stale generation, unauthorized source, and an incomplete receipt before any effect. No external storage-savings claim serves as acceptance. |

The benchmark matrix records actual results under declared ceilings. It sets no storage or accuracy target. A deterministic hash embedder serves seam and refusal tests. Semantic quality needs a pinned real model and independent readback. These cases do not replace R039.1.1, R039.2.1, R040.3, R040.4 or R059. Those rows stay required.

### R722.1 import-held registration slice

- `source::tests::access_kinds_map_to_foreign_source_kinds` checks the closed source kinds.
- `sources::tests::imported_contract_is_held_and_identifies_its_authoritative_body` checks source claims and absent declarations.
- `sources::tests::publisher_approval_and_literal_credentials_refuse` checks admission authority and credential references.
- `ontology::source_claims_persist_held_and_old_or_other_tenant_members_stay_unbound` exercises signed import, tenant isolation, unchanged import and store reopen.

These tests do not prove live source execution or completion of R722.2 through R722.6.

### R722.2 admitted source approval contract

- `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::approve_source_requires_current_head_and_contract_digest` sends the existing `ConnectorPackOp::ApproveSource` / `approve_source` operation with a read-only admitted context. It proves the `agent:pack-control` action, tenant/current-head/body-digest CAS, and the approved `ConnectorPackSourceApprovalResult` batch evidence.
- The same test retries an exact approved target and gets the idempotent result. It then imports a changed contract and proves the new current member is held. The old approval cannot be reused. It also refuses an absent registration, stale `PackHeadRef`, and mismatched current member digest without changing the head.
- `tests/federated/test_pack_source_served.py::test_import_registers_through_the_one_catalog` remains the served catalog proof. Arbora's R042.2 policy id/reason is recorded by Arbora; EG's approval result carries only the engine-owned registration/head/digest and durable batch evidence. (planned)

This contract does not add a human approval step, a new capability scope, a publisher-supplied approval bit, a second source registry, or live driver execution. No acceptance claim is made until native execution and the served test pass.

### R722.3 owner-bound execution seam (tracked, pending)

The following matrix names the required evidence for the first runtime binding.
The tests are planned and remain open; the existing R722.1/R722.2 tests do not
prove any of these rows.

| Case | Requirement | Planned proving test | Required observation |
|---|---|---|---|
| Registry identity and precedence | R722.9.1 (used by R722.3) | `crates/medulla-federation/src/federation_registry_tests.rs::eg722_bound_driver_resolves_naively_and_retains_spec`; `crates/medulla-federation/src/federation_opt/remote.rs::bound_driver_tests::bound_driver_precedes_spec_and_preserves_identity` | The bound driver retains the registered source kind, operation and fingerprint. Naive and optimized resolution select the same bound source; the spec fallback is never used. |
| Registration and context binding | R722.3/R042/R085 | `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs::binding_requires_verified_owner_tenant_and_current_registration` | Verified context supplies tenant, owner, actor and delegation. Wrong tenant/owner, missing approval, stale head, changed body or contract digest refuse before a driver call. Revoked authority and changed plan/query digest also refuse. |
| Four-phase lifecycle | R722.3/R043.7; SDK-SOURCE-INGEST-R004.7-.10 invariants mapped by the SDK owner | `tests/federated/test_pack_source_served.py::test_approved_source_open_chunk_complete_abort_is_bounded` | `ForeignReadOpen` issues one opaque bound handle. Chunks use monotone sequence and finite row/byte/deadline caps. Complete or Abort is the only terminal transition. Replay, expiry, cancellation and over-limit cases return named errors. Existing R004.7-.10 alone do not prove a generic pack receiver. |
| Governed source call | R043.7/R722.3 | `tests/federated/test_pack_source_served.py::test_approved_source_reaches_fleet_call_once` | The served path calls `FleetSourceExecutor` through `fleet.call` with read effect and never opens a direct URL or second transport. (planned) |
| Provenance and zero copy | R722.5 | `tests/federated/test_pack_source_served.py::test_rows_carry_contract_provenance_and_nothing_is_copied` | Live rows carry connector, contract, mapping and fetch-time provenance. A store audit finds no source-row writes for a non-materialised source. The read counts once in `asset_usage.reads` for the source name. |
| Refusal and partial availability | R722.4 | `tests/federated/test_pack_source_served.py::test_bound_source_refusals_and_unavailable_gap` | Held/unbound, forbidden destination and stale/revoked cases return stable typed errors. Source-down cases return an explicit source gap. Native rows remain correct. No silent empty result occurs. The path never falls back. (planned) |
| Cross-source hot path | R722.6 | `tests/federated/test_pack_source_served.py::test_uql_dag_joins_native_and_live_bound_rows` | Served UQL/DAG joins native facts and live connector rows. It preserves dependency concurrency and cancellation. It produces equal answers for naive and optimized resolution. (planned) |

No row above is an acceptance result yet. The named native and served tests must
run against the same reviewed source tree and record positive and refusal
evidence. R722.2 approval evidence remains separate from this runtime proof.

### R722.3 EG native leaf evidence (tracked, pending served integration)

These tests bind the current EG DTO, query-pin and mapped-cell implementation to
the R722.3 contract. They record evidence for the EG leaf only. They do not
mark the cross-owner rows above complete. They do not replace the served
`FleetSourceExecutor`/SDK tests.

| Case | Requirement | Proving test | Evidence boundary |
|---|---|---|---|
| Lifecycle DTO and bounded limits | R722.3 | `crates/medulla-catalog-types/src/foreign_read.rs::tests::lifecycle_dtos_round_trip_with_digest_and_optional_provenance`; `::tests::bounded_limits_reject_zero_and_over_cap`; `crates/medulla-server-ops/src/api/query_txn/foreign_read.rs::tests::foreign_read_rows_match_sdk_msgpack_golden_fixture` | MessagePack fields, mapped cells and provenance round-trip. Zero and over-cap limits refuse. Rust `rmp_serde` bytes and SHA match the connector SDK golden fixture. |
| Historical ExplainPlan compatibility | R722.3 | `crates/medulla-protocol-types-result-contract/src/support_01.rs::explain_plan_result_tests::historical_response_without_plan_digest_still_decodes` | A response without the additive optional digest decodes as `None`; a foreign client must fail closed. |
| Canonical plan/query binding pin | R722.3 | `crates/medulla-server-ops/src/api/query_txn/foreign_read.rs::tests::canonical_plan_digest_is_the_query_binding_pin`; `crates/medulla-h-query-read/src/query/planning.rs::foreign_query_digest_tests::uql_query_digest_binds_text_and_typed_parameters`; `crates/medulla-h-query/src/query/uql_statement.rs::served_tests::explain_returns_server_owned_foreign_query_pins`; `crates/medulla-h-query/src/query/uql_statement.rs::served_tests::prepare_returns_pins_for_the_exact_executable_text`; `tests/advanced_crossmodal_roundtrip.rs::explain_plan_surfaces_the_optimizer_rewrite` | The server helper and ExplainPlan use identical named-MessagePack bytes. Authenticated UQL `prepare=true` returns server-owned plan/query pins for the exact executable statement. This still does not prove a served host exchange or source approval. |
| Owner/sequence/expiry refusal | R722.3/R085 | `crates/medulla-server-ops/src/api/query_txn/foreign_read.rs::tests::owner_digest_and_sequence_are_checked_before_page_acceptance`; adjacent abort/expiry tests in the same module | Wrong owner, digest or sequence refuse before page acceptance. Expired or terminal handles do likewise. Served paths must revalidate durable approval. |
| Existing mapped-cell projection | R722.3/R722.5 | `crates/medulla-server-ops/src/api/query_txn/foreign_read.rs::tests::mapped_cells_use_existing_foreign_rows_residual_and_projection` | Existing `ForeignRows`/`ColumnPlan` keeps the approved `contract_iri` mapping and provenance through residual filtering and projection. Live connector rows and zero-copy store audit remain open. |

No row in this leaf promotes R722.3--R722.6. Record positive tests and refusal
cases against the same frozen source archive before composing this evidence.

## MEDULLA-FEDERATED-QUERY-R058.6 to R058.9 acceptance

| Case | Row | Proving test and observation |
|---|---|---|
| Behavior | `MEDULLA-FEDERATED-QUERY-R058.6` | `tests/nl_query_certified_definitions.rs::mismatch_is_corrected_then_disclosed`: one feedback step, the certified terms in the result, and `NL_DEFINITION_CONFLICT` when the loop ends; beside it, the L1 `crates/medulla-nlq/src/nl/certified_tests.rs::candidate_without_the_whole_lineage_is_a_mismatch`. (planned: the test file does not exist yet) |
| Behavior | `MEDULLA-FEDERATED-QUERY-R058.7` | `tests/nl_query_certified_definitions.rs::recorded_correction_grounds_the_next_plan`: the approved pair is in the next planning context; no scope returns `NL_CORRECTION_UNAUTHORIZED`; beside it, the L1 `crates/medulla-h-graph-gateway/src/graph_ops/nl_correction.rs::a_correction_needs_a_parsable_distinct_approved_query` and `crates/medulla-nlq/src/nl/certified_tests.rs::only_the_same_question_matches_its_corrections`. (planned: the test file does not exist yet) |
| Behavior | `MEDULLA-FEDERATED-QUERY-R058.8` | `tests/nl_query_bounded_steps.rs::follow_up_is_rewritten_and_disclosed`: the rewritten question is disclosed; without history the question is unchanged. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R058.9` | `tests/nl_query_certified_definitions.rs::conflicting_sources_record_one_conflict`: two `SourceSync` runs on two connections write one conflict node in the second sync batch, none on a repeat sync; planning does not treat the term as certified. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R058.9` | `crates/medulla-nlq/src/nl/certified.rs::tests::reconcile_term_nodes_reads_catalog_terms_and_skips_existing`: a `CatalogGlossaryTerm` pair from two sources yields one conflict; an existing conflict id yields none. |

## Planned bindings, range 1

Each row below names the test that proves it as `path::name`. State `exists` means the test is in the tree today and the implementation lane adds the `spec:` annotation that binds it; state `planned` means the test is written by the implementation lane at exactly this path.

| Row | Test | State |
|---|---|---|
| MEDULLA-FEDERATED-QUERY-R001 | `crates/medulla-reasoner/src/owl/budget.rs::exact_budget_completes_and_one_less_is_exhausted` | exists |
| MEDULLA-FEDERATED-QUERY-R002 | `crates/medulla-query-types/src/wire_query_core.rs::kernel_row_schema_carries_no_rejection_reason_field` | exists |
| MEDULLA-FEDERATED-QUERY-R003 | `crates/medulla-reasoner/src/owl/budget.rs::exact_budget_completes_and_one_less_is_exhausted` | exists |
| MEDULLA-FEDERATED-QUERY-R004 | `crates/medulla-h-retrieve/src/reasoning_projection.rs::a_dead_lettered_claim_rebuilds_the_projection_before_further_reads` | exists |
| MEDULLA-FEDERATED-QUERY-R007 | `crates/medulla-semantic-index-service/src/reconciliation_regression.rs::missing_sources_become_tombstones_only_after_complete_snapshot_proof` | exists |
| MEDULLA-FEDERATED-QUERY-R009 | `crates/medulla-edge-index/src/edge_index/tests.rs::the_lifecycle_is_visible_in_the_index_manager_and_a_drop_is_fenced` | exists |
| MEDULLA-FEDERATED-QUERY-R010 | `crates/medulla-h-admin/src/graph_schema/world_model_tests.rs::full_corpus_stays_within_the_recorded_reasoning_budgets` | exists |
| MEDULLA-FEDERATED-QUERY-R010.1 | `crates/medulla-reasoner/src/tableau/module.rs::tests::module_decisions_equal_whole_ontology_decisions` | L1 |
| MEDULLA-FEDERATED-QUERY-R010.2 | `crates/medulla-reasoner/benches/tableau_latency.rs` | bench |
| MEDULLA-FEDERATED-QUERY-R010.2 | `crates/medulla-reasoner/src/tableau/engine.rs::tests::repeated_calls_over_one_core_build_it_once` | L1 |
| MEDULLA-FEDERATED-QUERY-R010.2 | `crates/medulla-reasoner/src/tableau/engine.rs::tests::an_abox_delta_reuses_the_tbox_module_index` | L1 |
| MEDULLA-FEDERATED-QUERY-R010.3 | `crates/medulla-reasoner/src/tableau/module.rs::tests::a_warm_decision_cache_changes_no_answer` | L1 |
| MEDULLA-FEDERATED-QUERY-R010.3 | `crates/medulla-reasoner/src/tableau/engine.rs::tests::each_reasoner_keeps_its_own_decisions_and_zero_disables_its_cache` | L1 |
| MEDULLA-FEDERATED-QUERY-R010.3 | `crates/medulla-reasoner/src/tableau/engine.rs::tests::the_built_once_core_answers_alike_cold_and_warm` | L1 |
| MEDULLA-FEDERATED-QUERY-R011 | `crates/medulla-server-api/src/schema_compose.rs::shipped_core_corpus_is_coherent_under_the_el_rl_reasoner` | exists |
| MEDULLA-FEDERATED-QUERY-R012 | `crates/medulla-h-admin/src/graph_schema/world_model_tests.rs::a_taxon_is_never_an_organism` | exists |
| MEDULLA-FEDERATED-QUERY-R013 | `crates/medulla-server-served-tests/src/tests/foreign_tenancy.rs::foreign_source_resolves_only_for_the_registering_principal` | exists |
| MEDULLA-FEDERATED-QUERY-R014 | `crates/medulla-server-ops/src/api/query_txn/foreign_share.rs::a_shared_source_needs_an_exact_grant_and_revocation_stops_use` | exists |
| MEDULLA-FEDERATED-QUERY-R015 | `crates/medulla-sql/src/sql/read_only.rs::only_a_single_read_statement_passes` | exists |
| MEDULLA-FEDERATED-QUERY-R016 | `crates/medulla-plan-uql/src/uql/tests/legacy.rs::as_of_rejects_iso_date_and_cypher_shaped_text` | exists |
| MEDULLA-FEDERATED-QUERY-R017 | `crates/medulla-core/tests/dependency_scoped_edges.rs::typed_traversal_survives_an_edge_of_another_type` | exists |
| MEDULLA-FEDERATED-QUERY-R018 | `crates/medulla-h-query-read-explain-handlers/src/query/foreign_watermarks.rs::a_stale_watermark_refuses_caching` | exists |
| MEDULLA-FEDERATED-QUERY-R019 | `crates/medulla-finance-market/src/market/record_tests.rs::a_revision_appends_revision_records_and_never_rewrites` | exists |
| MEDULLA-FEDERATED-QUERY-R020 | `crates/medulla-capabilities/tests/contract_registry.rs::retired_methods_never_reappear` | exists |
| MEDULLA-FEDERATED-QUERY-R021 | `crates/medulla-exec-incremental/src/pred_eval.rs::the_sql_leg_and_the_row_evaluator_keep_identical_rows` | exists |
| MEDULLA-FEDERATED-QUERY-R022.1 | `crates/medulla-exec/src/exec.rs::scan_matches_every_label_field_writers_store` | exists |
| MEDULLA-FEDERATED-QUERY-R023 | `crates/medulla-plan-uql/src/uql/tests/contract.rs::every_grammar_example_parses_or_names_its_missing_feature` | exists |
| MEDULLA-FEDERATED-QUERY-R024 | `crates/medulla-plan-uql/src/uql/tests/legacy.rs::outbound_traversal_spellings_compile_to_the_same_canonical_plan` | exists |
| MEDULLA-FEDERATED-QUERY-R025 | `tests/test_uql_client_result.py::test_uql_binds_hostile_value_from_python_client_through_engine` | exists |
| MEDULLA-FEDERATED-QUERY-R026 | `crates/medulla-plan-uql/src/uql/tests/contract.rs::every_uql_block_in_the_docs_parses` | exists |
| MEDULLA-FEDERATED-QUERY-R027 | `crates/medulla-plan-uql/src/uql/tests/serve.rs::a_program_explains_node_by_node` | exists |
| MEDULLA-FEDERATED-QUERY-R029 | `crates/medulla-plan-uql/src/uql/tests/scrubber.rs::the_temporal_scrubber_query_template_parses_under_the_current_grammar` | exists |
| MEDULLA-FEDERATED-QUERY-R030 | `crates/medulla-plan-uql/src/tsdb_scan_tests.rs::tsscan_keeps_both_series_at_a_shared_timestamp` | exists |
| MEDULLA-FEDERATED-QUERY-R031 | `crates/medulla-finance/src/attribution/tests.rs::exact_matches_brute_force_permutations` | exists |
| MEDULLA-FEDERATED-QUERY-R033 | `crates/medulla-numeric-risk/src/barrier/tests.rs::closed_form_matches_bridge_corrected_monte_carlo` | exists |
| MEDULLA-FEDERATED-QUERY-R034 | `crates/medulla-numeric/tests/motif_search.rs::the_matrix_profile_equals_brute_force` | exists |
| MEDULLA-FEDERATED-QUERY-R035 | `crates/medulla-plan-uql/src/text_tests.rs::filtered_rank_text_equals_the_brute_force_restricted_ranking` | exists |
| MEDULLA-FEDERATED-QUERY-R036 | `crates/medulla-server-store-tests/src/split_tests/restart_reopen_partial_materialization.rs::reads_refused_until_ready` | planned |
| MEDULLA-FEDERATED-QUERY-R037 | `crates/medulla-numeric/src/series/streaming_tests.rs::a_flat_window_reports_exactly_zero_spread_after_any_history` | exists |
| MEDULLA-FEDERATED-QUERY-R038.1 | `crates/medulla-federation-engine/src/federation_opt/capability.rs::same_source_join_is_refused_without_an_explicit_proof` | exists |
| MEDULLA-FEDERATED-QUERY-R041 | `crates/medulla-federation/src/federation_opt/tests.rs::protocol_matrix_bounds_pushdown` | exists |
| MEDULLA-FEDERATED-QUERY-R042 | `crates/medulla-virtual-graph/src/obda/pushdown/tests.rs::the_semi_join_ships_only_anchor_keys` | exists |
| MEDULLA-FEDERATED-QUERY-R043 | `crates/medulla-federation-engine/src/federation_ssrf.rs::sql_dsn_hosts_are_vetted_like_http_destinations` | exists |
| MEDULLA-FEDERATED-QUERY-R044 | `crates/medulla-plan-uql/src/uql/tests/serve.rs::explain_has_redacted_remote_and_local_sections_without_running_source` | exists |
| MEDULLA-FEDERATED-QUERY-R045 | `crates/medulla-federation-engine/src/federation_opt/columns.rs::unsupported_filter_stays_local_and_unexposed_column_fails` | exists |
| MEDULLA-FEDERATED-QUERY-R046 | `crates/medulla-virtual-graph/src/obda.rs::eh573_direct_ordered_slice_matches_materialized_results_and_ships_less` | exists |
| MEDULLA-FEDERATED-QUERY-R047 | `crates/medulla-federation/src/federation_opt/tests.rs::parallel_batches_share_a_source_cap_across_queries` | exists |
| MEDULLA-FEDERATED-QUERY-R048.1 | `crates/medulla-federation/src/federation_stats.rs::rejects_statistic_without_provenance` | exists |
| MEDULLA-FEDERATED-QUERY-R049 | `crates/medulla-federation-engine/src/federation_opt/cache.rs::hit_miss_watermark_expiry_and_owner_are_isolated` | exists |
| MEDULLA-FEDERATED-QUERY-R050 | `crates/medulla-rdf/src/sparql/service_tests.rs::a_bind_join_ships_the_distinct_local_keys_and_matches_the_full_fetch` | exists |
| MEDULLA-FEDERATED-QUERY-R051 | `crates/medulla-sql-tests/tests/iceberg_federation_scan.rs::a_partitioned_table_is_scanned_through_the_provider_with_files_pruned` | exists |
| MEDULLA-FEDERATED-QUERY-R052 | `crates/medulla-plan/src/engine_peer_tests.rs::a_verified_pushdown_narrows_the_transfer_without_changing_the_answer` | exists |
| MEDULLA-FEDERATED-QUERY-R054 | `crates/medulla-h-sparql/src/federation/mod.rs::service_and_peer_fanout_refuse_one_disallowed_target_through_the_one_guard` | exists |
| MEDULLA-FEDERATED-QUERY-R055 | `crates/medulla-rdf/src/sparql/multivalue_tests.rs::both_values_of_one_property_bind` and `::a_list_valued_node_property_projects_one_triple_per_element` | exists |
| MEDULLA-FEDERATED-QUERY-R056 | `crates/medulla-mining/src/mining/causal_impact.rs::two_sided_p_keeps_relative_accuracy_in_the_far_tail` | exists |
| MEDULLA-FEDERATED-QUERY-R057 | `tests/test_federated_query_file_size.py::test_sql_provider_module_is_within_file_size_limit` | exists |
| MEDULLA-FEDERATED-QUERY-R058.1 | `crates/medulla-nlq/src/nl.rs::r058_plan_only_returns_candidate_without_executing` | exists |
| MEDULLA-FEDERATED-QUERY-R058.2.1 | `crates/medulla-nlq/src/nl.rs::r058_2_1_budget_check_refuses_over_budget_text_before_parsing` | exists |
| MEDULLA-FEDERATED-QUERY-R058.2.2.1 | `crates/medulla-server-served-tests/src/tests/nl_explain.rs::nl_query_explain_returns_planner_uql_and_nl_query_rows` | exists |
| MEDULLA-FEDERATED-QUERY-R058.2.2.2 | `crates/medulla-server-served-tests/src/tests/nl_explain.rs::nl_query_plan_returns_pins_without_executing_rows` | exists |
| MEDULLA-FEDERATED-QUERY-R058.3.1 | `crates/medulla-h-query/src/query/nl.rs::nl_query_handler_never_touches_result_cache` | exists |
| MEDULLA-FEDERATED-QUERY-R058.3.2 | `crates/medulla-nlq/src/nl_regressions.rs::nl_entry_points_refuse_mutating_statements` | exists |
| MEDULLA-FEDERATED-QUERY-R059 | `crates/medulla-sql/src/sql/ann_authority_tests.rs::a_restart_serves_the_persisted_generation_without_a_rebuild` | exists |
| MEDULLA-FEDERATED-QUERY-R060 | `tests/leiden_community_detection_served.rs::served_cpm_differs_from_modularity_on_the_same_graph` | exists |
| MEDULLA-FEDERATED-QUERY-R061 | `crates/medulla-plan-uql/src/uql/tests/contract.rs::dispatch_table_and_grammar_name_the_same_keywords` | exists |
| MEDULLA-FEDERATED-QUERY-R062 | `crates/medulla-plan/tests/result_stream_memory.rs::million_row_scan_streams_with_flat_memory` | exists |
| MEDULLA-FEDERATED-QUERY-R063 | `crates/medulla-graph-community/src/leiden/stability.rs::highest_degree_names_are_stable_across_repeated_runs` | exists |
| MEDULLA-FEDERATED-QUERY-R064 | `crates/medulla-plan-uql/src/uql/tests/lexing.rs::scientific_notation_and_exact_text` | exists |
| MEDULLA-FEDERATED-QUERY-R065 | `tests/uql_dag_served.rs::served_dag_explain_and_profile_report_each_node` | exists |
| MEDULLA-FEDERATED-QUERY-R066 | `tests/test_federated_query_file_size.py::test_sparql_evaluator_modules_are_within_file_size_limit` | exists |
| MEDULLA-FEDERATED-QUERY-R067 | `crates/medulla-plan-uql/src/uql/tests/serve.rs::two_scoring_stages_keep_both_channels` | exists |
| MEDULLA-FEDERATED-QUERY-R068 | `crates/medulla-plan-uql/src/uql/tests/annotations.rs::a_sparql_source_proves_each_row_with_its_witness` | exists |
| MEDULLA-FEDERATED-QUERY-R069 | `crates/medulla-federation/src/federation_opt/sql.rs::a_statement_that_swallows_the_key_predicate_is_refused` | exists |
| MEDULLA-FEDERATED-QUERY-R070 | `crates/medulla-exec-incremental/src/budget.rs::budgets_refuse_with_a_typed_code` | exists |
| MEDULLA-FEDERATED-QUERY-R071 | `crates/medulla-federation/src/federation_opt/http.rs::keys_are_percent_encoded_and_comma_joined` | exists |
| MEDULLA-FEDERATED-QUERY-R072.1 | `crates/medulla-virtual-graph/src/source_selection/tests.rs::direct_mapping_is_covered_with_source_generation_premise` | exists |
| MEDULLA-FEDERATED-QUERY-R073.1 | `crates/medulla-federation-engine/src/federation.rs::each_new_source_kind_wire_round_trips_with_its_declared_capability` | exists |
| MEDULLA-FEDERATED-QUERY-R073.2 | `crates/medulla-federation/src/federation_opt/tests.rs::protocol_matrix_bounds_pushdown` | exists |
| MEDULLA-FEDERATED-QUERY-R077.1 | `crates/medulla-sql/src/sql/ann.rs::r0771_column_vector_binding_round_trips_and_rejects_zero_dimension` | exists |
| MEDULLA-FEDERATED-QUERY-R077.2 | `tests/retrieval/test_column_vector_served.py::test_bind_text_refuse_integer` | exists |
| MEDULLA-FEDERATED-QUERY-R077.5 | `crates/medulla-server-served-handler-tests/src/split_tests/medulla_h_query_column_vector_tests.rs::bound_column_nearest_neighbour` | exists |
| MEDULLA-FEDERATED-QUERY-R078.1 | `crates/medulla-table-scope/src/plan_scope.rs::plan_scope_round_trips_and_rejects_empty_tenant` | exists |
| MEDULLA-FEDERATED-QUERY-R078.2 | `crates/medulla-table-scope/src/plan_scope.rs::three_leaf_plan_all_scoped` | planned |
| MEDULLA-FEDERATED-QUERY-R078.3 | `tests/plan_scope_tenant.rs::planned_statement_executes_only_with_predicate` | planned |
| MEDULLA-FEDERATED-QUERY-R078.4 | `tests/plan_scope_tenant.rs::unverified_tenant_refused_zero_reads` | exists |
| MEDULLA-FEDERATED-QUERY-R078.5 | `tests/plan_scope_tenant.rs::trace_and_explain_show_scope` | exists |
| MEDULLA-FEDERATED-QUERY-R078.6 | `tests/plan_scope_tenant.rs::only_own_rows_return` | exists |
| MEDULLA-FEDERATED-QUERY-R079.1 | `crates/medulla-catalog-source-types/src/lake_catalog.rs::manifest_publication_round_trips_every_field` | exists |
| MEDULLA-FEDERATED-QUERY-R079.3 | `tests/lake_catalog_schema_evolution.rs::graph_mutation_reaches_catalog_read` | planned |
| MEDULLA-FEDERATED-QUERY-R079.4 | `tests/lake_catalog_schema_evolution.rs::every_refusal_keeps_visible_versions` | planned |
| MEDULLA-FEDERATED-QUERY-R079.5 | `tests/lake_catalog_schema_evolution.rs::evidence_correlates_commit_publication_load` | planned |
| MEDULLA-FEDERATED-QUERY-R079.6 | `tests/lake/test_pyiceberg_reader.py::test_reader_sees_committed_rows` (pyiceberg `RestCatalog` with `py-io-impl` `lake_file_io.LakeFileIO`, every file fetched through `GET /v1/files/<lake path>`) | exists |
| MEDULLA-FEDERATED-QUERY-R079.6 | `crates/medulla-server-lake/src/lake/rest/mod.rs::tests::file_route_serves_visible_bytes_and_hides_others` (byte-identical manifest list; 404 for another tenant, an unindexed path and a non-`lake://` path) | exists |
| MEDULLA-FEDERATED-QUERY-R080.1 | `crates/medulla-lake/src/catalog.rs::every_registered_entry_is_read_only` | exists |
| MEDULLA-FEDERATED-QUERY-R080.2 | `crates/medulla-lake/src/catalog.rs::refuse_projection_write_classifies_each_operation` | exists |
| MEDULLA-FEDERATED-QUERY-R080.3 | `crates/medulla-server-lake/src/lake/rest/mod.rs::every_write_route_is_refused_as_projection_read_only` | planned |
| MEDULLA-FEDERATED-QUERY-R080.4 | `crates/medulla-server-lake/src/lake/rest/mod.rs::projection_write_returns_405_and_leaves_graph_version` | planned |
| MEDULLA-FEDERATED-QUERY-R080.5 | `crates/medulla-server-lake/src/lake/rest/mod.rs::refusal_and_read_leave_audit_records` | planned |
| MEDULLA-FEDERATED-QUERY-R080.6 | `tests/lake_projection_read_only.rs::projection_writes_are_refused_and_graph_writes_appear` (real listener; commit and drop refused 405, snapshot and LSN unchanged, next engine publication visible) | planned |
| MEDULLA-FEDERATED-QUERY-R081.1 | `crates/medulla-result-types/src/retrieval_verdict.rs::verdict_round_trips_and_rejects_unknown` | exists |
| MEDULLA-FEDERATED-QUERY-R081.2 | `crates/medulla-retrieval/src/retrieval_verdict_tests.rs::repair_order_ends_at_round_limit` | exists |
| MEDULLA-FEDERATED-QUERY-R081.3 | `crates/medulla-plan/src/retrieval_round.rs::run_round_returns_verdict_for_rule_plan` | planned |
| MEDULLA-FEDERATED-QUERY-R081.4 | `crates/medulla-retrieval/src/retrieval_verdict_tests.rs::strict_insufficient_abstains` | exists |
| MEDULLA-FEDERATED-QUERY-R081.5 | `tests/retrieval_round_served.rs::sufficiency_premise_lists_all_six_fields` | exists |
| MEDULLA-FEDERATED-QUERY-R081.6 | `tests/retrieval/test_sufficiency_served.py::test_insufficient_returns_boost_k` | planned |
| MEDULLA-FEDERATED-QUERY-R081.7.1 | `crates/medulla-result-types/src/retrieval_verdict.rs::selection_contract_round_trips_and_refuses_invalid_inputs` | exists |
| MEDULLA-FEDERATED-QUERY-R073.2 | `tests/federation/test_stream_pushdown_served.py::test_stream_pushes_time_range_only` | planned |
| MEDULLA-FEDERATED-QUERY-R078.2 | `tests/plan_scope_tenant.rs::only_own_rows_return` | planned |
| MEDULLA-FEDERATED-QUERY-R079.6 | `tests/lake_manifest_interoperability.rs::external_reader_loads_v2_manifests` | exists |
| MEDULLA-FEDERATED-QUERY-R081.3 | `tests/retrieval_round_served.rs::served_round_returns_verdict_beside_rows` | planned |
| MEDULLA-FEDERATED-QUERY-R081.6 | `tests/retrieval_round_served.rs::served_round_returns_verdict_beside_rows` | planned |

## Planned bindings, range 2

Each test below is planned: its path is the post-split location and its name is exact. A row binds it with a `// spec:` comment when it lands.

| Row | Planned test | Level |
|---|---|---|
| `MEDULLA-FEDERATED-QUERY-R081.7.3` | `tests/retrieval_round_served.rs::adaptive_selection_rescues_low_embedding_chunk` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.7.5` | `tests/retrieval_round_served.rs::selection_receipt_and_benchmark_gate` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.7.6` | `tests/retrieval/test_adaptive_selection_served.py::test_rescue_and_dual_low_refusal` | L4 |
| `MEDULLA-FEDERATED-QUERY-R081.7.6` | `tests/retrieval_round_served.rs::adaptive_selection_rescues_low_embedding_chunk` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.8` | `tests/retrieval_round_served.rs::feedback_continuation_is_validated_and_bounded` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.8` | `crates/medulla-server-served-handler-tests/src/split_tests/medulla_h_query_retrieval_round_two_tenant_tests.rs::feedback_reads_only_the_callers_tenant_in_one_store` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.8.1` | `crates/medulla-result-types/src/retrieval_round.rs::tests::round_feedback_round_trips_and_clamps_limits` | L1 |
| `MEDULLA-FEDERATED-QUERY-R081.8.1` | `tests/retrieval_round_served.rs::feedback_continuation_is_validated_and_bounded` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.8.2` | `crates/medulla-plan/src/retrieval_feedback.rs::tests::terms_reinforce_suppress_and_critique_cannot_promote` | L1 |
| `MEDULLA-FEDERATED-QUERY-R081.8.3` | `tests/retrieval_round_served.rs::feedback_continuation_is_validated_and_bounded` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.8.4` | `tests/retrieval_round_served.rs::feedback_refusals_dispatch_nothing` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.8.5` | `tests/retrieval_round_served.rs::feedback_premise_links_next_query_to_feedback` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.8.6` | `tests/retrieval/test_feedback_served.py::test_uncalibrated_continuation_precedence` | L4 |
| `MEDULLA-FEDERATED-QUERY-R081.8.6` | `tests/retrieval_round_served.rs::terminal_feedback_continuation_executes_nothing` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9` | `tests/retrieval_round_served.rs::community_descent_returns_entities_with_receipt` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9` | `tests/retrieval_round_served.rs::section_traversal_returns_spans_with_paths` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.3` | `tests/retrieval_round_served.rs::community_descent_returns_entities_with_receipt` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.5` | `tests/retrieval_round_served.rs::hierarchy_premise_accounts_for_every_stage` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.6` | `tests/retrieval/test_hierarchy_served.py::test_descent_and_budget_refusals` | L4 |
| `MEDULLA-FEDERATED-QUERY-R081.9.6` | `tests/retrieval_round_served.rs::community_descent_returns_entities_with_receipt` | L3 |
| `MEDULLA-FEDERATED-QUERY-R082` | `tests/retrieval_round_served.rs::stop_precedence_follows_the_declared_order` | L3 |
| `MEDULLA-FEDERATED-QUERY-R082.1` | `crates/medulla-result-types/src/retrieval_round.rs::tests::stop_request_round_trips_and_caller_cannot_raise_limits` | L1 |
| `MEDULLA-FEDERATED-QUERY-R082.2` | `crates/medulla-plan/src/retrieval_stop.rs::tests::repeat_and_margin_stops` | L1 |
| `MEDULLA-FEDERATED-QUERY-R082.3` | `tests/retrieval_round_served.rs::stop_precedence_follows_the_declared_order` | L3 |
| `MEDULLA-FEDERATED-QUERY-R082.4` | `tests/retrieval_round_served.rs::uncalibrated_rounds_keep_the_refusal_marker` | L3 |
| `MEDULLA-FEDERATED-QUERY-R082.5` | `tests/retrieval_round_served.rs::stop_premise_lists_margin_and_reason` | L3 |
| `MEDULLA-FEDERATED-QUERY-R082.6` | `tests/retrieval/test_stop_rule_served.py::test_repeat_with_margin_stops` | L4 |
| `MEDULLA-FEDERATED-QUERY-R082.6` | `tests/retrieval_round_served.rs::terminal_stop_runs_no_later_retrieval` | L3 |
| `MEDULLA-FEDERATED-QUERY-R083` | `tests/retrieval_round_served.rs::support_precedes_confidence_and_small_gap_abstains` | L3 |
| `MEDULLA-FEDERATED-QUERY-R083.1` | `crates/medulla-result-types/src/retrieval_arbitration.rs::tests::verdict_carries_both_candidates_and_support` | L1 |
| `MEDULLA-FEDERATED-QUERY-R083.2` | `crates/medulla-plan/src/retrieval_arbitration.rs::tests::support_precedence_precedes_confidence_margin` | L1 |
| `MEDULLA-FEDERATED-QUERY-R083.3` | `tests/retrieval_round_served.rs::arbitration_part_returns_verdict_or_none` | L3 |
| `MEDULLA-FEDERATED-QUERY-R083.3` | `crates/medulla-server-served-handler-tests/src/split_tests/medulla_h_query_retrieval_round_two_tenant_tests.rs::arbitration_verifies_only_the_callers_tenant_in_one_store` | L3 |
| `MEDULLA-FEDERATED-QUERY-R083.4` | `tests/retrieval_round_served.rs::abstain_returns_both_candidates` | L3 |
| `MEDULLA-FEDERATED-QUERY-R083.5` | `tests/retrieval_round_served.rs::arbitration_premise_lists_both_origins` | L3 |
| `MEDULLA-FEDERATED-QUERY-R083.6` | `tests/retrieval/test_arbitration_served.py::test_small_gap_abstains_with_both` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.1` | `tests/retrieval/test_multimodal_served.py::test_sixteen_modality_pairs` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.1.1` | `crates/medulla-index-types/src/embedding.rs::tests::modality_bindings_round_trip` | L1 |
| `MEDULLA-FEDERATED-QUERY-R039.1.2` | `crates/medulla-exec-incremental/src/exec/vector_rank.rs::tests::sixteen_pairs_match_oracle` | L2 |
| `MEDULLA-FEDERATED-QUERY-R039.1.2` | `tests/retrieval/test_multimodal_served.py::test_sixteen_modality_pairs` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.1.3` | `tests/retrieval/test_multimodal_served.py::test_registry_encoders_reach_index` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.1.4` | `tests/retrieval/test_multimodal_served.py::test_missing_embedding_shortfall_and_refusals` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.1.5` | `tests/retrieval/test_multimodal_served.py::test_receipt_matches_model_calls` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.1.6` | `tests/retrieval/test_multimodal_served.py::test_sixteen_modality_pairs` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.1.7` | `crates/medulla-semantic-index/src/semantic.rs::tests::check_space_declaration_matches_declare_space` | L1 |
| `MEDULLA-FEDERATED-QUERY-R039.1.7` | `tests/retrieval/test_multimodal_served.py::test_declared_space_is_durable_and_refuses_a_different_one` | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.1` | `tests/retrieval/test_constraints_served.py::test_constraints_before_ranking` | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.1.1` | `crates/medulla-query-types/src/wire_query_core.rs::tests::retrieval_constraints_round_trip_and_refuse_unknown_operator` | L1 |
| `MEDULLA-FEDERATED-QUERY-R040.1.2` | `crates/medulla-exec-incremental/src/exec/constraints.rs::tests::failed_constraint_excludes_top_candidate` | L2 |
| `MEDULLA-FEDERATED-QUERY-R040.1.7` | `crates/medulla-index-types/src/retrieval_request.rs::tests::request_round_trips_and_refuses_unknown_fields` | L1 |
| `MEDULLA-FEDERATED-QUERY-R040.1.7` | `crates/medulla-h-query-read/src/query/planning.rs::tests::retrieval_request_binds_plan_ctx` | L2 |
| `MEDULLA-FEDERATED-QUERY-R040.1.7` | `crates/medulla-h-query-read/src/query/sql_read.rs::tests::retrieval_request_salts_the_cache_key` | L2 |
| `MEDULLA-FEDERATED-QUERY-R040.1.3` | `tests/retrieval/test_constraints_served.py::test_optimized_and_unoptimized_plans_agree` | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.1.4` | `tests/retrieval/test_constraints_served.py::test_refusals_rank_nothing`, `::test_unsatisfiable_constraints_return_eligible_exhausted` | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.1.5` | `tests/retrieval/test_constraints_served.py::test_excluded_never_reappears` | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.1.6` | `tests/retrieval/test_constraints_served.py::test_constraints_before_ranking` | L4 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7` | `tests/retrieval_round_served.rs::section_traversal_returns_spans_with_paths` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.1` | `crates/medulla-result-types/src/retrieval_verdict.rs::tests::section_tree_validation_rejects_cycles_and_bad_spans` | L1 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.1` | `tests/retrieval_round_served.rs::section_traversal_returns_spans_with_paths` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.2` | `crates/medulla-retrieval/src/leanrag.rs::tests::vector_free_matches_tree_oracle` | L1 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.3` | `tests/retrieval_round_served.rs::section_traversal_returns_spans_with_paths` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.4` | `tests/retrieval_round_served.rs::malformed_trees_and_limits_refuse` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.5` | `tests/retrieval_round_served.rs::section_receipt_reconstructs_all_paths` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.6` | `tests/retrieval/test_section_tree_served.py::test_descent_three_granularities_zero_inference` | L4 |
| `MEDULLA-FEDERATED-QUERY-R081.9.7.6` | `tests/retrieval_round_served.rs::section_traversal_returns_spans_with_paths` | L3 |
| `MEDULLA-FEDERATED-QUERY-R039.2` | `tests/retrieval/test_chunk_encoding_served.py::test_chunked_document_one_vector` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.2.1` | `crates/medulla-index-types/src/embedding.rs::tests::document_encoding_policy_round_trips_and_refuses_invalid` | L1 |
| `MEDULLA-FEDERATED-QUERY-R039.2.2` | `crates/medulla-core-lifecycle/src/compute/chunk_windows.rs::tests::golden_boundaries` | L1 |
| `MEDULLA-FEDERATED-QUERY-R039.2.2` | `tests/retrieval/test_chunk_encoding_served.py::test_chunked_document_one_vector` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.2.3` | `crates/medulla-core-lifecycle/src/compute/chunk_windows.rs::tests::one_call_per_chunk_no_shared_state` | L2 |
| `MEDULLA-FEDERATED-QUERY-R039.2.3` | `tests/retrieval/test_chunk_encoding_served.py::test_chunked_document_one_vector` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.2.4` | `crates/medulla-core-lifecycle/src/compute/chunk_windows.rs::tests::mean_matches_numeric_oracle` | L1 |
| `MEDULLA-FEDERATED-QUERY-R039.2.4` | `tests/retrieval/test_chunk_encoding_served.py::test_chunked_document_one_vector` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.2.5` | `tests/retrieval/test_chunk_encoding_served.py::test_ingest_and_query_share_policy_generation` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.2.6` | `tests/retrieval/test_chunk_encoding_served.py::test_failed_chunk_keeps_prior_generation` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.2.7` | `tests/retrieval/test_chunk_encoding_served.py::test_receipt_accounts_every_chunk` | L4 |
| `MEDULLA-FEDERATED-QUERY-R039.2.8` | `tests/retrieval/test_chunk_encoding_served.py::test_chunked_document_one_vector` | L4 |
| `MEDULLA-FEDERATED-QUERY-R077.6` | `tests/retrieval/test_column_advice_served.py::test_workload_changes_advice` | L4 |
| `MEDULLA-FEDERATED-QUERY-R077.6.1` | `crates/medulla-table-catalog/src/embedding_binding.rs::tests::advice_round_trip` | L1 |
| `MEDULLA-FEDERATED-QUERY-R077.6.1` | `tests/retrieval/test_column_advice_served.py::test_workload_changes_advice` | L4 |
| `MEDULLA-FEDERATED-QUERY-R077.6.2` | `crates/medulla-table-catalog/src/column_advice.rs::tests::traffic_changes_rank_not_statistics` (planned) | L2 |
| `MEDULLA-FEDERATED-QUERY-R077.6.2` | `tests/retrieval/test_column_advice_served.py::test_workload_changes_advice` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R077.6.3` | `tests/retrieval/test_column_advice_served.py::test_advice_relation_reads_production_observations` | L4 |
| `MEDULLA-FEDERATED-QUERY-R077.6.4` | `tests/retrieval/test_column_advice_served.py::test_unembeddable_types_refuse_without_side_effects` | L4 |
| `MEDULLA-FEDERATED-QUERY-R077.6.5` | `tests/retrieval/test_column_advice_served.py::test_receipt_matches_observations_binding_unchanged` | L4 |
| `MEDULLA-FEDERATED-QUERY-R077.6.6` | `tests/retrieval/test_column_advice_served.py::test_workload_changes_advice` | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.2` | `tests/retrieval/test_topic_fusion_served.py::test_topic_fusion_over_stored_centroids` | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.2.1` | `crates/medulla-exec-incremental/src/exec/topic.rs::tests::two_backends_one_result_contract` | L1 |
| `MEDULLA-FEDERATED-QUERY-R040.2.2` | `crates/medulla-exec-incremental/src/exec/topic.rs::tests::order_matches_oracle_w0_w1_mid` (planned) | L2 |
| `MEDULLA-FEDERATED-QUERY-R040.2.2` | `tests/retrieval/test_topic_fusion_served.py::test_topic_fusion_over_stored_centroids` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.2.3` | `tests/retrieval/test_topic_fusion_served.py::test_dense_and_topic_both_exercised` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.2.4` | `tests/retrieval/test_topic_fusion_served.py::test_incompatible_topics_refuse_before_fusion` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.2.5` | `tests/retrieval/test_topic_fusion_served.py::test_receipt_reproduces_final_score` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R040.2.6` | `tests/retrieval/test_topic_fusion_served.py::test_topic_fusion_over_stored_centroids` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R084` | `tests/shex_served.rs::served_shex_contract_journey` | L3 |
| `MEDULLA-FEDERATED-QUERY-R084.1` | `tests/shex_served.rs::wire_report_preserves_shape_map` | L3 |
| `MEDULLA-FEDERATED-QUERY-R084.3` | `tests/shex_served.rs::bounded_constraints_report_results` | L3 |
| `MEDULLA-FEDERATED-QUERY-R084.5` | `tests/shex_served.rs::real_dispatch_reaches_shex_validator` | L3 |
| `MEDULLA-FEDERATED-QUERY-R084.6` | `tests/shex_served.rs::parse_and_dispatch_failures_are_distinct` | L3 |
| `MEDULLA-FEDERATED-QUERY-R084.7` | `tests/shex_served.rs::live_validation_obeys_read_authority` | L3 |
| `MEDULLA-FEDERATED-QUERY-R084.8` | `tests/shex_served.rs::served_shex_contract_journey` | L3 |
| `MEDULLA-FEDERATED-QUERY-R085` | `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::approval_to_verification_journey` | L3 |
| `MEDULLA-FEDERATED-QUERY-R085.2` | `crates/medulla-h-jobs/src/work_item/source_query_tests.rs::approval_requires_authority_and_native_commit` | L3 |
| `MEDULLA-FEDERATED-QUERY-R085.3` | `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::changed_or_revoked_approval_refuses` | L3 |
| `MEDULLA-FEDERATED-QUERY-R085.4` | `crates/medulla-federation/src/federation_sql_tests.rs::approved_source_query_has_no_write_effects` | L1 |
| `MEDULLA-FEDERATED-QUERY-R085.5` | `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::real_dispatch_issues_and_verifies_approval` | L3 |
| `MEDULLA-FEDERATED-QUERY-R085.6` | `tests/source_query_approval_served.rs::bounded_stream_preserves_approval` (planned) | L3 |
| `MEDULLA-FEDERATED-QUERY-R085.7` | `crates/medulla-result-types/src/source_query.rs::tests::errors_redact_literals_and_round_trip` | L1 |
| `MEDULLA-FEDERATED-QUERY-R085.8` | `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::approval_to_verification_journey` | L3 |
| `MEDULLA-FEDERATED-QUERY-R006.1` | `tests/forward_chain_served.rs::chain_covers_model_order_origin_refusal_restart_and_trace` | L3 |
| `MEDULLA-FEDERATED-QUERY-R040.5` | `tests/retrieval/test_low_storage_ann_served.py::test_selectivity_bound_and_readback` | L4 |
| `MEDULLA-FEDERATED-QUERY-R081.10` | `tests/retrieval_round_served.rs::clock_basis_and_second_pass_are_bounded` | L3 |
| `MEDULLA-FEDERATED-QUERY-R028.1` | `tests/query/test_knowledge_set_uql_served.py::test_frames_resolved_missing_stale` (planned) | L4 |
| `MEDULLA-FEDERATED-QUERY-R005.1` | `crates/medulla-types/src/shape_report.rs::tests::violation_round_trips_and_rejects_unknown_kind` | L1 |
| `MEDULLA-FEDERATED-QUERY-R005.1` | `crates/medulla-exec/src/exec/dispatch/consistency.rs::tests::five_kinds_and_their_controls` | L2 |
| `MEDULLA-FEDERATED-QUERY-R005.1` | `tests/query/test_validate_shape_served.py::test_violation_matrix_five_kinds` | L4 |
| `MEDULLA-FEDERATED-QUERY-R078.7` | `tests/query/test_company_context_served.py::test_two_tenants_two_clearances` | L4 |
| `MEDULLA-FEDERATED-QUERY-R078.7` | `crates/medulla-exec/src/exec/company_context.rs::tests::fixed_category_order_and_clearance_subset` | L1 |
| `MEDULLA-FEDERATED-QUERY-R040.2.7` | `tests/retrieval/test_topic_fusion_served.py::test_document_responsibilities_change_order` | L4 |
| `MEDULLA-FEDERATED-QUERY-R081.8.100` | `crates/medulla-plan/src/retrieval_feedback.rs::tests::strategy_reuse_needs_matching_retriever_or_receipt` | L1 |
| `MEDULLA-FEDERATED-QUERY-R081.8.100` | `tests/retrieval_round_served.rs::transfer_receipt_gates_strategy_reuse` | L3 |
| `MEDULLA-FEDERATED-QUERY-R053.100` | `crates/medulla-federation/src/federation_cypher_unbound.rs::tests::key_quoting_fixtures` | L2 |
| `MEDULLA-FEDERATED-QUERY-R053.100` | `tests/query/test_foreign_kinds_served.py::test_cypher_keys_quoted` | L4 |
| `MEDULLA-FEDERATED-QUERY-R032.100` | `tests/query/test_propagate_served.py::test_historical_risk_both_directions` | L4 |
| `MEDULLA-FEDERATED-QUERY-R032.100` | `crates/medulla-exec/src/exec/propagate_history.rs::tests::path_risk_and_cycles` | L1 |
| `MEDULLA-FEDERATED-QUERY-R032.100` | `crates/medulla-uql/src/parser/traverse.rs::tests::risk_history_tail_parses_prints_and_refuses` | L1 |
| `MEDULLA-FEDERATED-QUERY-R086` | `tests/graphlearn_nary_served.rs::nary_hypotheses_are_read_only_and_ordered` | L3 |
| `MEDULLA-FEDERATED-QUERY-R086.100` | `tests/graphlearn_nary_served.rs::nary_hypotheses_are_read_only_and_ordered` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.101` | `tests/retrieval_round_served.rs::compressed_state_rerank_is_order_independent` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.102` | `tests/retrieval_round_served.rs::distilled_head_activates_only_above_threshold` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.100` | `crates/medulla-decision-stats/src/sparse_select.rs::tests::matches_exhaustive_oracle_on_tiny_fixture` | L2 |
| `MEDULLA-FEDERATED-QUERY-R081.100` | `tests/retrieval_round_served.rs::joint_selection_prefers_diverse_pair` | L3 |
| `MEDULLA-FEDERATED-QUERY-R081.103` | `tests/viewport_served.rs::viewport_bins_are_bounded_and_pinned` | L3 |
| `MEDULLA-FEDERATED-QUERY-R087.3` | `tests/test_viz_client.py::test_render_round_trip` | L4 |
| `MEDULLA-FEDERATED-QUERY-R058.4` | `tests/nl_query_bounded_steps.rs::second_step_corrects_parse_error` | L3 |
| `MEDULLA-FEDERATED-QUERY-R058.4.1` | `crates/medulla-nlq/src/nl/context.rs::tests::context_round_trips` | L1 |
| `MEDULLA-FEDERATED-QUERY-R058.4.1` | `tests/nl_query_bounded_steps.rs::second_step_corrects_parse_error` | L3 |
| `MEDULLA-FEDERATED-QUERY-R087.1` | `tests/viz_dispatch.rs::capability_matrix_is_reachable_over_the_wire` | L3 |
| `MEDULLA-FEDERATED-QUERY-R087.2` | `tests/viz_dispatch.rs::an_identical_repeat_render_request_is_served_from_the_cache` | L3 |
| `MEDULLA-FEDERATED-QUERY-R087.2` | `tests/viz_dispatch.rs::inline_columns_scatter_resolves_at_direct_tier` | L3 |
| `MEDULLA-FEDERATED-QUERY-R087.4` | `tests/viz_dispatch.rs::invalid_spec_json_is_a_typed_error_not_a_panic` | L3 |
| `MEDULLA-FEDERATED-QUERY-R087.4` | `tests/viz_dispatch.rs::omitting_dataset_against_an_unknown_dataset_ref_is_an_explicit_unavailable_error` | L3 |
| `MEDULLA-FEDERATED-QUERY-R087.6` | `tests/viz_dispatch.rs::served_render_supports_png_svg_pdf_and_refuses_unknown_dataset` | L3 |

## Planned bindings, range 3

Proving targets for rows `MEDULLA-FEDERATED-QUERY-R058.4.2` to `MEDULLA-FEDERATED-QUERY-R005.701`. Each path is where the test will live after the crate split; none is an execution receipt.

- **MEDULLA-FEDERATED-QUERY-R058.4.2:** `crates/medulla-nlq/src/nl/context_tests.rs::linking_dialect_and_one_correction`. NL planning context: behavior. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R058.4.3:** `tests/nl_query_bounded_steps.rs::one_schema_read_per_request`. NL planning context: wiring. A served NlQuery with a scripted planner asserts one schema read.
- **MEDULLA-FEDERATED-QUERY-R058.4.4:** `tests/nl_query_bounded_steps.rs::refusals_return_code_and_no_rows` (planned). NL planning context: refusal. Each case returns its code and no rows.
- **MEDULLA-FEDERATED-QUERY-R058.4.5:** `tests/nl_query_bounded_steps.rs::served_response_carries_steps_and_digest`. NL planning context: evidence. It reads the step list and digest from the served response.
- **MEDULLA-FEDERATED-QUERY-R058.4.7:** `tests/nl_query_grounding.rs::unknown_identifier_returns_feedback_not_execution` (planned). Schema grounding of planner output (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R058.4.7.1:** `context_tests.rs::evidence_questions_are_grounded_or_refused_over_servicenow_data` (planned), `nl_explain.rs::nl_query_grounds_names_on_the_graph_schema_before_running` (planned). Snapshot graph and authorized foreign-source grounding. A table holds the 26 validation-run questions over ingested ServiceNow fixture data. Each row asserts grounded UQL and the expected rows. A question with no graph data asserts the typed refusal (). A served test refuses an unknown property with its reason and runs a repaired name ().
- **MEDULLA-FEDERATED-QUERY-R058.4.7.2:** `tests/nl_query_grounding.rs::source_native_identifiers_grounded` (planned). Source-native identifier grounding (rollup). The child acceptance criteria apply. Root journey test.
- **MEDULLA-FEDERATED-QUERY-R058.4.9:** `tests/nl_query_grounding.rs::inline_adapter_refused_named_source_grounds`. Inline foreign adapter grounding. It asserts the refusal for an inline HTTP adapter and success for a registered source.
- **MEDULLA-FEDERATED-QUERY-R058.4.10:** `crates/medulla-nlq/src/nl/sql_planner.rs::tests::select_grounds_and_mutation_refuses` (L1) and `tests/nl_query_sql_served.rs::sql_dialect_plans_and_runs_a_select` (L3). Natural-language to SQL planner.
- **MEDULLA-FEDERATED-QUERY-R058.4.11:** `crates/medulla-nlq/src/nl/sparql_planner.rs::tests::select_grounds_and_update_refuses` (L1) and `tests/nl_query_sparql_served.rs::sparql_dialect_plans_and_runs_a_select` (L3) and `crates/medulla-server-served-handler-tests/src/split_tests/medulla_h_query_nl_sparql_tenant_tests.rs::nl_sparql_returns_only_the_callers_tenant_rows` (L3, two tenants in one store). Natural-language to SPARQL planner.
- **MEDULLA-FEDERATED-QUERY-R088:** `tests/uql_governed_summary.rs::governed_rows_carry_knowledge_and_header` (planned). UQL rows apply visibility before limits and carry a snapshot header (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R088.1:** `crates/medulla-query-types/src/wire_query_core.rs::tests::uql_header_round_trips_with_defaults` (planned). Model. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R088.2:** `tests/uql_governed_summary.rs::hidden_rows_do_not_displace_visible_rows` (planned). Behavior. Runs through Method::Uql with two principals and LIMIT 5.
- **MEDULLA-FEDERATED-QUERY-R088.3:** `tests/uql_governed_summary.rs::rows_and_header_share_one_snapshot` (planned). Wiring. Writes between two reads and asserts the header matches the rows.
- **MEDULLA-FEDERATED-QUERY-R088.6:** `tests/uql_governed_summary.rs::governed_rows_carry_knowledge_and_header` (planned). Hot-path proof. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R089.2:** `crates/medulla-h-graph-gateway-graph-ops/src/graph_ops/discover_quality.rs::tests::each_mode_fires_on_its_trigger` (planned). Behavior: failure modes. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R089.3:** `tests/discover_quality_verdict.rs::policy_node_overrides_defaults`. Wiring and policy node. Reads the policy node and returns the verdict.
- **MEDULLA-FEDERATED-QUERY-R089.4:** `tests/discover_quality_verdict.rs::unknown_policy_refuses_and_failed_verdict_keeps_rows` (planned). Refusal. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R089.5:** `tests/discover_quality_verdict.rs::verdict_carries_revision_generation_and_thresholds` (planned). Evidence. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R089.6:** `tests/test_discover.py::test_discover_returns_verdict` (planned). Hot-path proof. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R089.7:** `tests/discover_quality_verdict.rs::drift_mode_names_adapter_and_shard_generations` (planned). Behavior: drift mode. Starts a firing monitor and serves Discover.
- **MEDULLA-FEDERATED-QUERY-R090.1:** `crates/medulla-ingestion-types/src/ingestion_wire.rs::tests::discover_plan_round_trips` (planned). Model. Keeps every field and rejects hops = 3 and a 2,049-byte query_text. The Python client passes the same Rust vector.
- **MEDULLA-FEDERATED-QUERY-R090.2:** `crates/medulla-h-graph-gateway-graph-ops/src/graph_ops/discover_plan.rs::tests::fusion_decay_and_neutral_date` (planned). Behavior: arm fusion and recency. Checks fusion order, decay and the 1.0 cases. covers the served path.
- **MEDULLA-FEDERATED-QUERY-R090.3:** `tests/retrieval/test_discover_planning_served.py::test_deep_mode_calls_one_provider_per_request` (planned). Wiring: planner entry. Counts provider calls through a scripted provider and asserts exactly one.
- **MEDULLA-FEDERATED-QUERY-R090.4:** `tests/retrieval/test_discover_planning_served.py::test_discover_refusals` (planned). Refusal. Asserts each code, an empty result, and the degraded path with a failing provider.
- **MEDULLA-FEDERATED-QUERY-R090.5:** `tests/retrieval/test_discover_planning_served.py::test_discover_evidence_fields` (planned). Evidence. Reads every field and recomputes each digest.
- **MEDULLA-FEDERATED-QUERY-R091.3:** `tests/federation/test_plan_evolution_served.py::test_served_query_records_and_later_query_reads_kept_plan` (planned). Wiring. Runs the served foreign query until the shape has `min_replays` observations, lets the downtime tick (`downtime.tick_secs` 1) run the `plan_evolution` job, reads the job's `receipts`, and asserts a later query's `FragmentTrace.kept_plan`; then unregisters the source, ticks again and asserts outcome `authority_expired` and no kept plan.
- **MEDULLA-FEDERATED-QUERY-R091.4:** `tests/federation/test_plan_evolution_served.py::test_evolution_refusals` (planned). Refusal. Asserts each code and that the active plan stays the baseline.
- **MEDULLA-FEDERATED-QUERY-R091.5:** `tests/federation/test_plan_evolution_served.py::test_explain_names_kept_plan_and_receipt` (planned). Evidence. Reads the kept plan and its measurements through EXPLAIN (`kept_plans`).
- **MEDULLA-FEDERATED-QUERY-R607:** `tests/reasoning/test_topology_served.py::test_each_analytic_is_served` (planned). Topology analytics find partitions, analogies, synergy and hyperedge scores (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R607.1:** `crates/medulla-types/src/topology.rs::tests::result_round_trips_and_rejects_bad_ids` (planned). Model. Round-trips each type and rejects an empty id.
- **MEDULLA-FEDERATED-QUERY-R607.2:** `crates/medulla-graph-algos/src/graph_algos/spectral.rs::tests::planted_partition_is_recovered_and_ids_are_stable` (planned), `tests/reasoning/test_topology_served.py::test_spectral_and_mincut_served` (planned). Behavior: partitions. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R607.3:** `tests/reasoning/test_topology_served.py::test_method_is_registered_and_reaches_kernels`. Wiring. Asserts the dispatch result equals the kernel output.
- **MEDULLA-FEDERATED-QUERY-R607.4:** `tests/reasoning/test_topology_served.py::test_topology_refusals`. Refusal. Asserts each code and an empty result.
- **MEDULLA-FEDERATED-QUERY-R607.5:** `tests/reasoning/test_topology_served.py::test_evidence_fields_after_success_and_refusal`. Evidence. Reads the field set and the captured spans.
- **MEDULLA-FEDERATED-QUERY-R607.6:** `tests/reasoning/test_topology_served.py::test_each_analytic_is_served` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-graph-algos --bench topology meets the thresholds.
- **MEDULLA-FEDERATED-QUERY-R608:** `tests/reasoning/test_rules_causal_served.py::test_bounded_rules_and_causal_verdict` (planned). Rule fixpoint bound and causal verification on the served reasoning methods (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R608.1:** `crates/medulla-query-types/src/rdf_report.rs::tests::rule_response_round_trips_with_bound_fields` (planned), `crates/medulla-types/src/causal_wire.rs::tests::verdict_round_trips` (planned). Model. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R608.2:** `crates/medulla-reasoner-datalog/src/rules.rs::tests::fixpoint_stops_at_bound_with_partial_facts` (planned), `crates/medulla-epistemic/src/causal.rs::tests::fit_verdict_at_boundary_nrmse` (planned). Behavior: fixpoint bound and causal fit. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R608.3:** `tests/reasoning/test_rules_causal_served.py::test_both_methods_reach_the_kernels`. Wiring. Compares served output with the kernel output.
- **MEDULLA-FEDERATED-QUERY-R608.4:** `tests/reasoning/test_rules_causal_served.py::test_rule_bound_flag_and_causal_refusals`. Refusal. Asserts the flag, both codes and zero writes.
- **MEDULLA-FEDERATED-QUERY-R608.5:** `tests/reasoning/test_rules_causal_served.py::test_evidence_after_success_and_bound`. Evidence. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R608.6:** `tests/reasoning/test_rules_causal_served.py::test_bounded_rules_and_causal_verdict` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-reasoner-datalog --bench rule_fixpoint meets the key.
- **MEDULLA-FEDERATED-QUERY-R650:** `tests/retrieval/test_context_compile_served.py::test_bundle_end_to_end` (planned). Context bundle compilation under a certified token budget (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R650.1:** `crates/medulla-plan/src/context_bundle/tests.rs::bundle_types_round_trip_and_reject_unknown_reason` (planned). Model. The Python client passes the same Rust vector.
- **MEDULLA-FEDERATED-QUERY-R650.2:** `crates/medulla-plan/src/context_bundle/tests.rs::cut_select_and_exclusion_reasons` (planned), `crates/medulla-plan/src/context_bundle/tests.rs::result_is_deterministic_across_thread_counts` (planned). Behavior: fuse, cut and select. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R650.3:** `tests/retrieval/test_context_compile_served.py::test_method_is_served_and_no_second_implementation` (planned). Wiring and the new-method recipe. Asserts the served bundle equals compile output, and a source scan finds no other knapsack.
- **MEDULLA-FEDERATED-QUERY-R650.4:** `tests/retrieval/test_context_compile_served.py::test_context_refusals` (planned). Refusal. Asserts each code, an empty result and a cross-tenant negative case.
- **MEDULLA-FEDERATED-QUERY-R650.5:** `tests/retrieval/test_context_compile_served.py::test_evidence_matches_inputs` (planned). Evidence. Recomputes the key and compares every field. A second tenant gets a different key.
- **MEDULLA-FEDERATED-QUERY-R650.6:** `tests/retrieval/test_context_compile_served.py::test_bundle_end_to_end` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-plan --bench context_bundle meets the key.
- **MEDULLA-FEDERATED-QUERY-R651:** `tests/retrieval/test_query_understanding_served.py::test_filters_intent_and_expansion` (planned). Query understanding and the one expansion port (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R651.1:** `crates/medulla-plan/src/query_understanding.rs::tests::types_round_trip_and_reject_unknown_kind` (planned). Model. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R651.2:** `crates/medulla-plan/src/query_understanding.rs::tests::filters_phrases_and_single_relation_intent` (planned). Behavior: model-free analysis. Covers positive and boundary cases.
- **MEDULLA-FEDERATED-QUERY-R651.3:** `tests/retrieval/test_query_understanding_served.py::test_one_port_serves_discover_and_feedback` (planned). Wiring: the expansion port. Counts provider calls from both callers.
- **MEDULLA-FEDERATED-QUERY-R651.4:** `tests/retrieval/test_query_understanding_served.py::test_expansion_refusals` (planned). Refusal. Asserts each code and that no retrieval ran.
- **MEDULLA-FEDERATED-QUERY-R651.5:** `tests/retrieval/test_query_understanding_served.py::test_analysis_and_expansion_evidence`. Evidence. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R651.6:** `tests/retrieval/test_query_understanding_served.py::test_filters_intent_and_expansion` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-plan --bench query_understanding meets the key.
- **MEDULLA-FEDERATED-QUERY-R652:** `tests/retrieval/test_rerank_served.py::test_rerank_calibrate_and_fallback` (planned). Reranking and calibrated scores (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R652.1:** `crates/medulla-plan/src/rerank.rs::tests::types_round_trip_and_reject_non_monotone_knots` (planned). Model. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R652.2:** `crates/medulla-plan/src/rerank.rs::tests::bm25_order_and_interpolation` (planned), `crates/medulla-plan/src/rerank.rs::tests::calibration_is_monotone` (planned). Behavior: lexical scoring and calibration. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R652.3:** `tests/retrieval/test_rerank_served.py::test_context_compile_reranks_before_boost`. Wiring. Asserts the receipt order of stages.
- **MEDULLA-FEDERATED-QUERY-R652.4:** Retired; no test. The rerank `k` is knob-bounded (R652.2) and a curve applies only to its own scorer (R652.7).
- **MEDULLA-FEDERATED-QUERY-R652.5:** `tests/retrieval/test_rerank_served.py::test_receipt_fields` (planned). Evidence. Reads and compares every field.
- **MEDULLA-FEDERATED-QUERY-R652.6:** `tests/retrieval/test_rerank_served.py::test_rerank_calibrate_and_fallback` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-plan --bench rerank meets the key.
- **MEDULLA-FEDERATED-QUERY-R653:** `tests/retrieval/test_corpus_retrieve_served.py::test_each_mode_is_served` (planned). Corpus grep, entity neighbourhood, session history and answer lineage (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R653.1:** `crates/medulla-plan/src/corpus_retrieval.rs::tests::types_round_trip_and_reject_oversize_pattern` (planned). Model. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R653.2:** `crates/medulla-plan/src/corpus_retrieval.rs::tests::grep_order_limit_and_snippet` (planned). Behavior: grep. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R653.3:** `tests/retrieval/test_corpus_retrieve_served.py::test_method_reaches_each_mode` (planned). Wiring. Compares served output with the mode functions.
- **MEDULLA-FEDERATED-QUERY-R653.4:** `tests/retrieval/test_corpus_retrieve_served.py::test_corpus_refusals` (planned). Refusal. Asserts each code, no rows and a cross-tenant negative case.
- **MEDULLA-FEDERATED-QUERY-R653.5:** `tests/retrieval/test_corpus_retrieve_served.py::test_corpus_evidence` (planned). Evidence. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R653.6:** `tests/retrieval/test_corpus_retrieve_served.py::test_each_mode_is_served`. Hot-path proof. Served test passes. cargo bench -p medulla-plan --bench corpus_retrieval meets the key.
- **MEDULLA-FEDERATED-QUERY-R654:** `tests/retrieval/test_code_context_served.py::test_code_context_and_diagnose` (planned). Code, operations and deployment context (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R654.1:** `crates/medulla-plan/src/code_context.rs::tests::types_round_trip_and_reject_unknown_stage` (planned). Model. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R654.2:** `crates/medulla-plan/src/code_context.rs::tests::depth_cap_and_hub_order` (planned). Behavior: code context. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R654.3:** `tests/retrieval/test_code_context_served.py::test_methods_reach_kernels`. Wiring. Compares served output with the kernel.
- **MEDULLA-FEDERATED-QUERY-R654.4:** `tests/retrieval/test_code_context_served.py::test_ambiguous_degraded_and_refusals` (planned). Refusal and degraded answers. Asserts the status values, both codes and zero writes.
- **MEDULLA-FEDERATED-QUERY-R654.5:** `tests/retrieval/test_code_context_served.py::test_evidence_fields` (planned). Evidence. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R654.6:** `tests/retrieval/test_code_context_served.py::test_code_context_and_diagnose` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-plan --bench code_context meets the key.
- **MEDULLA-FEDERATED-QUERY-R700:** `tests/reasoning/test_aif_dung_served.py::test_grounded_extension_matches_fixture` (planned). Argument maps with a Dung projection (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R700.1:** `crates/medulla-result-types/src/argument_map.rs::tests::interchange_golden_vector_round_trips_and_projects`. Model. Compile-time test: the types reject the invalid shapes named in .4; golden serialization vector round-trips.
- **MEDULLA-FEDERATED-QUERY-R700.2:** `crates/medulla-result-types/src/argument_map.rs::tests::grounded_and_preferred_extensions`, `crates/medulla-result-types/src/argument_map.rs::tests::grounded_is_linear_on_10_1000_100000_items` (planned). Behavior. Unit tests cover the stated complexity bound on fixtures of 10, 1,000 and 100,000 items.
- **MEDULLA-FEDERATED-QUERY-R700.3:** `tests/reasoning/test_aif_dung_served.py::test_put_get_round_trip_and_evaluate` (planned). Wiring. Stores the golden vector, exports it byte-equal and evaluates it.
- **MEDULLA-FEDERATED-QUERY-R700.4:** `tests/reasoning/test_aif_dung_served.py::test_dangling_edge_refused_and_budget_returns_gap` (planned). Refusal. Negative tests assert each refusal code and that durable state is unchanged.
- **MEDULLA-FEDERATED-QUERY-R700.5:** `tests/reasoning/test_aif_dung_served.py::test_digest_binds_map` (planned). Evidence. Recomputes the digest from ArgumentMapGet and re-derives the extension.
- **MEDULLA-FEDERATED-QUERY-R700.6:** `tests/reasoning/test_aif_dung_served.py::test_grounded_extension_matches_fixture` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-result-types --bench dung_grounded meets the key.
- **MEDULLA-FEDERATED-QUERY-R701:** `tests/query/test_live_artifact_served.py::test_failed_refresh_preserves_prior_data` (planned). Live artifacts re-derive from a query and keep the prior value on failure (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R701.1:** `crates/medulla-source-types/src/live_artifact.rs::tests::live_artifact_golden_vector_round_trips_and_bounds_hold`. Model. Compile-time test: the types reject the invalid shapes named in .4; golden serialization vector round-trips.
- **MEDULLA-FEDERATED-QUERY-R701.2:** `crates/medulla-source-types/src/live_artifact.rs::tests::refresh_is_compare_and_set_and_interpolation_is_one_pass`. Behavior. Unit tests cover the stated complexity bound on fixtures of 10, 1,000 and 100,000 items.
- **MEDULLA-FEDERATED-QUERY-R701.3:** `tests/query/test_live_artifact_served.py::test_put_refresh_get_and_scheduled_refresh` (planned). Wiring. Drives all three methods and one scheduler tick.
- **MEDULLA-FEDERATED-QUERY-R701.4:** `tests/query/test_live_artifact_served.py::test_executable_template_refused_and_failed_refresh_keeps_data` (planned). Refusal. Negative tests assert each refusal code and that durable state is unchanged.
- **MEDULLA-FEDERATED-QUERY-R701.5:** `tests/query/test_live_artifact_served.py::test_refresh_records_success_and_failure` (planned). Evidence. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R701.6:** `tests/query/test_live_artifact_served.py::test_failed_refresh_preserves_prior_data` (planned). Hot-path proof. Served test passes. cargo bench -p medulla-plan --bench live_artifact_refresh meets the key.
- **MEDULLA-FEDERATED-QUERY-R702:** `tests/query/test_search_task_synthesis_served.py::test_single_clue_task_is_rejected` (planned). Search-task synthesis with shortcut-risk diagnostics (rollup). The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R702.1:** `crates/medulla-work-types/src/search_task.rs::tests::records_round_trip_and_reject_invalid_shapes`. Model. Compile-time test: the types reject the invalid shapes named in .4; golden serialization vector round-trips.
- **MEDULLA-FEDERATED-QUERY-R702.2:** `crates/medulla-plan/src/search_task.rs::tests::detector_complexity_on_10_1000_100000_items` (planned). Behavior: detectors and refinement. Tests::each_detector_threshold_boundary.
- **MEDULLA-FEDERATED-QUERY-R702.3:** `tests/query/test_search_task_synthesis_served.py::test_task_feeds_ranking_evaluation`. Wiring. Synthesizes a task and submits it to DecisionEval.
- **MEDULLA-FEDERATED-QUERY-R702.4:** `tests/query/test_search_task_synthesis_served.py::test_risky_task_refused_with_detector_name`. Refusal. Negative tests assert each refusal code and that durable state is unchanged.
- **MEDULLA-FEDERATED-QUERY-R702.5:** `tests/query/test_search_task_synthesis_served.py::test_risk_report_lists_values`. Evidence. Reads the report for one accepted and one rejected task.
- **MEDULLA-FEDERATED-QUERY-R702.6:** `tests/query/test_search_task_synthesis_served.py::test_single_clue_task_is_rejected`. Hot-path proof. Served test passes. cargo bench -p medulla-plan --bench shortcut_detectors meets the key.
- **MEDULLA-FEDERATED-QUERY-R053.700:** `crates/medulla-federation/src/federation_spark.rs::tests::submission_id_idempotent_and_fenced` (planned), `tests/query/test_spark_trino_sources_served.py::test_resubmission_returns_same_submission` (L4); `crates/medulla-server-ops/src/api/query_txn/foreign_read.rs::tests::identical_submission_resumes_one_execution_per_owner` (L2). Trino and Spark sources with idempotent submission: model and behavior. The fixture and expected result are stated in the row's Test cell.
- **MEDULLA-FEDERATED-QUERY-R053.701:** `tests/query/test_spark_trino_sources_served.py::test_resubmission_returns_same_submission` (L4); `crates/medulla-server-ops/src/api/query_txn/foreign_read.rs::tests::identical_submission_resumes_one_execution_per_owner` (L2). Trino and Spark sources: refusal, evidence and hot-path proof. It asserts one id for two identical submissions, both refusals, and a cross-tenant negative.
- **MEDULLA-FEDERATED-QUERY-R005.700:** `crates/medulla-exec/src/exec/dispatch/shape_integrity.rs::tests::finding_per_shape_and_bound`, `tests/query/test_graph_integrity_shapes_served.py::test_violating_rows_carry_shape_columns` (planned). Graph integrity validation as named shapes: model and behavior. The L1 test builds one violation per shape, asserts severity and the blocking flag, and asserts one visit per element; the L4 test reads `shape.severity` and `shape.blocks` from `UqlRow.provenance` of the kept rows (no refusal; `FAIL ON FATAL` is R005.701).
- **MEDULLA-FEDERATED-QUERY-R005.701:** `tests/query/test_graph_integrity_shapes_served.py::test_fatal_finding_blocks` (planned). Graph integrity validation: refusal, evidence and hot-path proof. It asserts `FAIL ON FATAL` refuses `SHAPE_FATAL_FINDING` with the shape id for a fatal shape, does not refuse a warn shape, and does not refuse the gap result over a budget-exceeding graph. The L1 test `crates/medulla-uql/src/parser/shape.rs::tests::fail_on_fatal_round_trips` covers the grammar. The benchmark receipt meets the budget.

## Planned bindings, range 4

Each entry names the test the row binds once its code lands; the path is the post-split location.

| Kind | Requirement | Test |
|---|---|---|
| Retired | `MEDULLA-FEDERATED-QUERY-R008.1` | retired; proven by MEDULLA-TYPED-PACKS-R108.16 |
| Planned | `MEDULLA-FEDERATED-QUERY-R703` | `tests/retrieval/test_access_check_served.py::test_denied_hit_never_enters_bundle` |
| Planned | `MEDULLA-FEDERATED-QUERY-R703.3` | `tests/retrieval/test_access_check_served.py::test_denied_hit_never_enters_bundle` |
| Planned | `MEDULLA-FEDERATED-QUERY-R703.4` | `tests/retrieval/test_access_check_served.py::test_missing_port_fails_closed` |
| Planned | `MEDULLA-FEDERATED-QUERY-R703.5` | `tests/retrieval/test_access_check_served.py::test_drop_reasons_read_back` |
| Planned | `MEDULLA-FEDERATED-QUERY-R703.6` | `cargo bench -p medulla-plan --bench access_check` |
| Planned | `MEDULLA-FEDERATED-QUERY-R703.100` | `scripts/tests/test_bench_gate_p99.py::test_p99_over_ceiling_fails_and_missing_sample_fails` |
| Planned | `MEDULLA-FEDERATED-QUERY-R704` | `tests/retrieval/test_knowledge_scope_served.py::test_agent_sees_only_scoped_sources` |
| Planned | `MEDULLA-FEDERATED-QUERY-R704.3` | `tests/retrieval/test_knowledge_scope_served.py::test_agent_sees_only_scoped_sources` |
| Planned | `MEDULLA-FEDERATED-QUERY-R704.4` | `tests/retrieval/test_knowledge_scope_served.py::test_scope_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R704.5` | `tests/retrieval/test_knowledge_scope_served.py::test_scope_digest_recorded` |
| Planned | `MEDULLA-FEDERATED-QUERY-R704.6` | `cargo bench -p medulla-plan --bench knowledge_scope` |
| Planned | `MEDULLA-FEDERATED-QUERY-R705` | `tests/retrieval/test_feedback_boost_served.py::test_upvote_raises_rank` |
| Planned | `MEDULLA-FEDERATED-QUERY-R705.3` | `tests/retrieval/test_feedback_boost_served.py::test_upvote_raises_rank` |
| Planned | `MEDULLA-FEDERATED-QUERY-R705.4` | `tests/retrieval/test_feedback_boost_served.py::test_feedback_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R705.5` | `tests/retrieval/test_feedback_boost_served.py::test_boost_listed_per_hit` |
| Planned | `MEDULLA-FEDERATED-QUERY-R705.6` | `cargo bench -p medulla-plan --bench feedback_boost` |
| Planned | `MEDULLA-FEDERATED-QUERY-R706` | `tests/federated/test_policy_mask_served.py::test_masked_column_over_sql_and_uql` |
| Planned | `MEDULLA-FEDERATED-QUERY-R706.2` | `crates/medulla-plan/tests/policy_mask.rs::masks_and_filters_rewrite_the_plan` |
| Planned | `MEDULLA-FEDERATED-QUERY-R706.3` | `tests/federated/test_policy_mask_served.py::test_masked_column_over_sql_and_uql` |
| Planned | `MEDULLA-FEDERATED-QUERY-R706.4` | `tests/federated/test_policy_mask_served.py::test_mask_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R706.5` | `tests/federated/test_policy_mask_served.py::test_explain_lists_policies` |
| Planned | `MEDULLA-FEDERATED-QUERY-R706.6` | `cargo bench -p medulla-plan --bench policy_mask` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707` | `tests/federated/test_sparql_update_served.py::test_insert_then_select` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707.1` | `crates/medulla-rdf/tests/sparql_update.rs::update_forms_parse` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707.2` | `crates/medulla-rdf/tests/sparql_update.rs::multi_operation_update_is_atomic` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707.2` | `tests/federated/test_sparql_update_served.py::test_graph_store_verbs` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707.3` | `tests/federated/test_sparql_update_served.py::test_insert_then_select` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707.4` | `tests/federated/test_sparql_update_served.py::test_update_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707.5` | `tests/federated/test_sparql_update_served.py::test_update_receipt_reads_back` |
| Planned | `MEDULLA-FEDERATED-QUERY-R707.6` | `cargo bench -p medulla-server --features sparql-http,redb,test-support --bench sparql_update` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708` | `tests/federated/test_stored_query_served.py::test_put_then_call` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.2` | `crates/medulla-plan/tests/stored_query.rs::on_change_refreshes` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.3` | `tests/federated/test_stored_query_served.py::test_put_then_call` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.4` | `tests/federated/test_stored_query_served.py::test_stored_query_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.5` | `tests/federated/test_stored_query_served.py::test_staleness_reported` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.6` | `cargo bench -p medulla-plan --bench stored_query` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.7` | `tests/federated/test_stored_query_served.py::test_workspace_share_schedule_and_lint` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709` | `tests/federated/test_geosparql_served.py::test_within_query` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709.1` | `crates/medulla-rdf-geosparql/tests/geosparql.rs::functions_registered` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709.2` | `crates/medulla-rdf-geosparql/tests/geosparql.rs::topology_matches_kernel` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709.3` | `tests/federated/test_geosparql_served.py::test_within_query` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709.4` | `tests/federated/test_geosparql_served.py::test_geo_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709.5` | `tests/federated/test_geosparql_served.py::test_explain_names_spatial_index` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709.6` | `cargo bench -p medulla-server --features sparql-http,geosparql,redb,test-support --bench geosparql` |
| Planned | `MEDULLA-FEDERATED-QUERY-R709.7` | `crates/medulla-rdf-geosparql/tests/geosparql.rs::indexed_and_scanned_results_are_equal` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720` | `tests/uql_single_plan_all_modalities.rs::five_stage_kinds_one_plan` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720.1` | `crates/medulla-exec-incremental/src/rowset.rs::tests::epistemic_fields_survive_traversal_and_vector` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720.2` | `crates/medulla-plan/tests/uql_epistemic_stages.rs::confidence_asof_decay` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720.3` | `crates/medulla-plan/tests/uql_epistemic_stages.rs::cluster_by_embedding_is_deterministic` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720.4` | `tests/uql_single_plan_all_modalities.rs::program_runs_under_one_plan_id` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720.5` | `tests/uql_single_plan_all_modalities.rs::decay_and_cluster_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720.6` | `tests/uql_single_plan_all_modalities.rs::five_stage_kinds_one_plan` |
| Planned | `MEDULLA-FEDERATED-QUERY-R721` | `tests/advanced_crossmodal_roundtrip.rs::fresh_engine_answers_cross_modal_query` |
| Planned | `MEDULLA-FEDERATED-QUERY-R721.1` | `crates/medulla-modality/tests/rowset_views.rs::seven_modalities_implement_contract` |
| Planned | `MEDULLA-FEDERATED-QUERY-R721.2` | `crates/medulla-persistence-shardops/src/durable_stores.rs::tests::each_plan_modality_maps_to_one_store` |
| Retired | `MEDULLA-FEDERATED-QUERY-R721.3` | No test; unbuilt and unknown clauses refuse with the existing `UQL_FEATURE_NOT_IN_BUILD` / `UQL_UNKNOWN_STAGE`. |
| Planned | `MEDULLA-FEDERATED-QUERY-R721.4` | `tests/advanced_crossmodal_roundtrip.rs::fresh_engine_answers_cross_modal_query` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R722` | `tests/federated/test_pack_source_served.py::test_uql_joins_native_fact_to_live_connector_rows_with_zero_copy` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R722.2` | `crates/medulla-h-admin-tests/src/connector_pack_served/pack_source.rs::held_serves_none_approved_serves_rows_and_changed_contract_returns_to_held` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.3` | `tests/federated/test_pack_source_served.py::test_import_registers_through_the_one_catalog` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.4` | `tests/federated/test_pack_source_served.py::test_secret_guard_held_and_unavailable_refuse_with_named_codes` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.5` | `tests/federated/test_pack_source_served.py::test_rows_carry_contract_provenance_and_nothing_is_copied` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.6` | `tests/federated/test_pack_source_served.py::test_uql_joins_native_fact_to_live_connector_rows_with_zero_copy` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R040.5.1` | `crates/medulla-ann/src/low_storage.rs::tests::manifest_round_trip_and_sum` |
| Planned | `MEDULLA-FEDERATED-QUERY-R040.5.2` | `crates/medulla-ann/src/low_storage.rs::tests::compact_decode_and_refusals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R040.5.3` | `tests/retrieval/test_low_storage_ann_served.py::test_selective_regeneration_and_rescore` |
| Planned | `MEDULLA-FEDERATED-QUERY-R040.5.4` | `crates/medulla-semantic-index/src/semantic_embedding_batch.rs::tests::budgets_keys_and_duplicates` |
| Planned | `MEDULLA-FEDERATED-QUERY-R040.5.5` | `crates/medulla-ann/src/low_storage.rs::tests::pruning_disabled_identical_enabled_connected` |
| Planned | `MEDULLA-FEDERATED-QUERY-R040.5.6` | `tests/retrieval/test_low_storage_ann_served.py::test_selectivity_bound_and_readback` |
| Planned | `MEDULLA-FEDERATED-QUERY-R058.4.7.2.1` | `tests/nl_query_grounding.rs::decision_record_identifiers` |
| Planned | `MEDULLA-FEDERATED-QUERY-R058.4.7.2.2` | `tests/nl_query_grounding.rs::timeseries_identifiers` |
| Planned | `MEDULLA-FEDERATED-QUERY-R058.4.7.2.3` | `tests/nl_query_grounding.rs::cep_identifiers` |
| Planned | `MEDULLA-FEDERATED-QUERY-R058.4.7.2.4` | `tests/nl_query_grounding.rs::udf_identifiers` |
| Planned | `MEDULLA-FEDERATED-QUERY-R058.4.7.2.5` | `tests/nl_query_grounding.rs::rdf_identifiers` |
| Retired | `MEDULLA-FEDERATED-QUERY-R072.2` | No test; selection is proven by the `MEDULLA-SRC-AUTH-R004.6.1` served test. |
| Planned | `MEDULLA-FEDERATED-QUERY-R073.3` | `crates/medulla-federation/src/federation_opt/tests.rs::mcp_remote_delegates_to_connector_row_source` |
| Planned | `MEDULLA-FEDERATED-QUERY-R073.3` | `tests/federation/test_web_metasearch_served.py::test_mcp_source_resolves` |
| Planned | `MEDULLA-FEDERATED-QUERY-R079.2.1` | `tests/lake_manifest_interoperability.rs::append_compaction_cow_delete` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.11` | `tests/retrieval_round_served.rs::round_with_no_parts_returns_rows_only` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.11` | `tests/retrieval/test_round_client.py::test_round_request_round_trips` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.101.1` | `crates/medulla-types/src/retrieval_round.rs::tests::document_state_round_trips_and_checks_coverage` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.101.2` | `crates/medulla-plan/src/doc_state.rs::tests::state_digest_is_stable_for_same_content` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.101.3` | `tests/retrieval_round_served.rs::compressed_state_rerank_is_order_independent` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.103.1` | `crates/medulla-types/src/viewport.rs::tests::request_bounds_and_token_union_round_trip` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.103.2` | `crates/medulla-decision-stats/src/viewport.rs::tests::bins_match_oracle_and_caps_hold` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.103.3` | `tests/viewport_served.rs::selection_tokens_resolve_only_within_pinned_revisions` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.103.4` | `tests/viewport_served.rs::viewport_bins_are_bounded_and_pinned` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.103.4` | `tests/test_viewport_client.py::test_viewport_round_trip` |
| Planned | `MEDULLA-FEDERATED-QUERY-R081.103.5` | `crates/medulla-tsdb/src/store.rs::ordered_chunk_tests::block_aggregates_match_point_scan` |
| Planned | `MEDULLA-FEDERATED-QUERY-R086.100.1` | `crates/medulla-types/src/graphlearn_nary.rs::tests::order_changes_digest_and_arity_is_bounded` |
| Planned | `MEDULLA-FEDERATED-QUERY-R086.100.2` | `crates/medulla-graph-algos/src/graphlearn/nary.rs::tests::unseen_member_scores_inductively` |
| Planned | `MEDULLA-FEDERATED-QUERY-R086.100.3` | `tests/graphlearn_nary_served.rs::refusals_and_unchanged_graph_revision` |
| Planned | `MEDULLA-FEDERATED-QUERY-R086.100.4` | `tests/graphlearn_nary_served.rs::nary_hypotheses_are_read_only_and_ordered` |
| Planned | `MEDULLA-FEDERATED-QUERY-R090.8` | `crates/medulla-graph-core/src/graph/core_expand.rs::tests::hop_cap_and_order` |
| Planned | `MEDULLA-FEDERATED-QUERY-R090.8` | `tests/retrieval/test_discover_planning_served.py::test_two_hop_neighbour_is_returned_with_path` |
| Planned | `MEDULLA-FEDERATED-QUERY-R091.7` | `crates/medulla-federation/src/federation_opt/plan_evolution.rs::tests::cache_and_materialize_candidates_respect_capability` (planned) |
| Planned | `MEDULLA-FEDERATED-QUERY-R091.7` | `tests/federation/test_plan_evolution_served.py::test_cache_candidate_kept_when_faster` (planned) |
| Planned | `MEDULLA-FEDERATED-QUERY-R091.8` | `crates/medulla-federation/src/federation_opt/plan_evolution.rs::tests::index_suggestion_threshold` (planned) |
| Planned | `MEDULLA-FEDERATED-QUERY-R091.8` | `tests/federation/test_plan_evolution_served.py::test_index_suggestion_is_a_fact_only` (planned) |
| Planned | `MEDULLA-FEDERATED-QUERY-R607.7` | `crates/medulla-graph-algos/src/graph_algos/analogy.rs::tests::isomorphic_subgraphs_match_and_boundary_score` |
| Planned | `MEDULLA-FEDERATED-QUERY-R607.7` | `tests/reasoning/test_topology_served.py::test_analogy_served` |
| Planned | `MEDULLA-FEDERATED-QUERY-R607.8` | `crates/medulla-graph-algos/src/graph_algos/synergy.rs::tests::two_community_bridge_ranks_first` |
| Planned | `MEDULLA-FEDERATED-QUERY-R607.8` | `tests/reasoning/test_topology_served.py::test_synergy_served` |
| Planned | `MEDULLA-FEDERATED-QUERY-R607.9` | `crates/medulla-graph-algos/src/graph_algos/positional.rs::tests::connected_set_outscores_scattered_set` |
| Planned | `MEDULLA-FEDERATED-QUERY-R607.9` | `tests/reasoning/test_topology_served.py::test_hyperedge_score_served` |
| Planned | `MEDULLA-FEDERATED-QUERY-R651.7` | `crates/medulla-h-query-read/src/query/expansion.rs::tests::parse_drops_duplicates_and_oversize` |
| Planned | `MEDULLA-FEDERATED-QUERY-R651.7` | `tests/retrieval/test_query_understanding_served.py::test_expansion_generation_with_scripted_provider` |
| Planned | `MEDULLA-FEDERATED-QUERY-R652.7` | `crates/medulla-plan/src/rerank.rs::tests::model_scorer_unavailable_falls_back` |
| Planned | `MEDULLA-FEDERATED-QUERY-R652.7` | `tests/retrieval/test_rerank_served.py::test_model_scorer_when_artifact_bound` |
| Planned | `MEDULLA-FEDERATED-QUERY-R653.8` | `crates/medulla-plan/src/corpus_retrieval.rs::tests::entity_context_order` |
| Planned | `MEDULLA-FEDERATED-QUERY-R653.8` | `tests/retrieval/test_corpus_retrieve_served.py::test_entity_mode` |
| Planned | `MEDULLA-FEDERATED-QUERY-R653.9` | `crates/medulla-plan/src/corpus_retrieval.rs::tests::session_hits_order` |
| Planned | `MEDULLA-FEDERATED-QUERY-R653.9` | `tests/retrieval/test_corpus_retrieve_served.py::test_session_mode` |
| Planned | `MEDULLA-FEDERATED-QUERY-R653.10` | `crates/medulla-plan/src/corpus_retrieval.rs::tests::lineage_depth_and_cycles` |
| Planned | `MEDULLA-FEDERATED-QUERY-R653.10` | `tests/retrieval/test_corpus_retrieve_served.py::test_lineage_mode` |
| Planned | `MEDULLA-FEDERATED-QUERY-R654.7` | `crates/medulla-plan/src/code_context.rs::tests::diagnose_orders_chain_by_stage` |
| Planned | `MEDULLA-FEDERATED-QUERY-R654.7` | `tests/retrieval/test_code_context_served.py::test_diagnose_chain` |
| Planned | `MEDULLA-FEDERATED-QUERY-R703.7` | `tests/retrieval/test_access_check_served.py::test_discover_excludes_checked_at_read_sources` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R706.7` | `tests/federated/test_policy_mask_served.py::test_cross_tenant_policy_not_applied` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.8` | `tests/federated/test_stored_query_served.py::test_share_scope_limits_calls` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.9` | `tests/federated/test_stored_query_served.py::test_workspace_share_schedule_and_lint` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.11` | `crates/medulla-source-types/src/stored_query.rs::tests::period_floor_is_the_supplied_minimum` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.10` | `crates/medulla-source-types/src/stored_query.rs::tests::sql_and_sparql_text_binds_typed_literals` |
| Planned | `MEDULLA-FEDERATED-QUERY-R708.10` | `tests/federated/test_stored_query_served.py::test_sql_and_sparql_stored_queries_call` |
| Planned | `MEDULLA-FEDERATED-QUERY-R720.7` | `crates/medulla-plan/tests/uql_epistemic_stages.rs::require_nonempty_refuses_with_code` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.9` | `tests/test_uql_foreign_execution.py::test_driver_binding_rejects_payload_authority` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R722.9.1` | `crates/medulla-federation/src/federation_registry_tests.rs::eg722_bound_driver_resolves_naively_and_retains_spec`; `crates/medulla-federation/src/federation_registry_tests.rs::eg722_unbound_operation_spec_refuses_in_naive_path`; `crates/medulla-federation/src/federation_opt/remote.rs::bound_driver_tests::bound_driver_precedes_spec_and_preserves_identity` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.10` | `tests/test_uql_foreign_execution.py::test_lifecycle_sequence_replay_expiry_and_terminal` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.11` | `tests/test_uql_foreign_execution.py::test_uql_forwards_many_server_issued_foreign_executions` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.11` | `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::uql_joins_two_approved_sources_in_one_query` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.11` | `crates/medulla-h-query/src/query/uql_statement.rs::tests::foreign_executions_check_every_digest_and_refuse_duplicates` |
| Planned | `MEDULLA-FEDERATED-QUERY-R722.11` | `crates/medulla-protocol-types-tests/src/protocol_tests.rs::uql_decodes_foreign_executions_and_refuses_the_singular_field` |
| Planned | `MEDULLA-FEDERATED-QUERY-R724` | `tests/served_schema_projections.rs::projections_follow_caller_grants_and_hide_other_boundaries` |
| Planned | `MEDULLA-FEDERATED-QUERY-R725` | `tests/served_viewport_bins.rs::bins_match_independent_reference_and_obey_limits` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R726` | `crates/medulla-uql/src/parser/evaluate.rs::tests::parses_every_kernel_and_refuses_unknown` |
| Retired | `MEDULLA-FEDERATED-QUERY-R727` | retired; `AtomContext` is proven by MEDULLA-INGEST-WORKER-R003.3 |
| Planned | `MEDULLA-FEDERATED-QUERY-R729` | `tests/federation/test_raw_pushdown_served.py::test_raw_source_search_is_budgeted_and_refuses_over_ceiling` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R730` | `tests/test_unified_planner_gate.py::test_failed_gate_records_the_freeze_decision` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R731` | `tests/query/test_latency_classes_served.py::test_interactive_budget_refuses_and_analytical_runs_as_job` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R731` | `crates/medulla-exec-incremental/src/budget.rs::tests::interactive_meter_refuses_past_bound` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.1` | `crates/medulla-exec-incremental/src/learned_cost.rs::tests::plan_record_store_bounds_and_shadow_error` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.1` | `crates/medulla-exec-incremental/src/rowset.rs::tests::result_digest_is_order_and_bit_exact` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.2` | `crates/medulla-exec-incremental/src/learned_cost.rs::tests::champion_revision_digest_names_the_corrections_in_use` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.3` | `crates/medulla-exec/src/exec.rs::tests::shadow_challenger_never_serves_its_result` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.4` | `crates/medulla-server/src/downtime_plan_evolution.rs::tests::planner_evolution_refits_corrections_from_records` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.5` | `tests/query/test_planner_evolution_served.py::test_recorded_plans_train_a_challenger_that_promotes_only_on_improvement` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.5` | `crates/medulla-server/src/planner_promotion.rs::tests::a_challenger_that_improves_both_p95s_with_equal_rows_is_accepted` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.5` | `crates/medulla-server/src/planner_promotion.rs::tests::a_challenger_that_loses_a_measure_or_differs_once_stays_a_challenger` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.5` | `crates/medulla-server/src/planner_promotion.rs::tests::fewer_comparisons_than_the_minimum_are_not_judged` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.5` | `crates/medulla-server/src/planner_promotion.rs::tests::the_service_principal_holds_exactly_the_promotion_scopes` |
| Planned | `MEDULLA-FEDERATED-QUERY-R732.5` | `crates/medulla-decision-statistical-types/src/decision/planner_cost_head.rs::tests::a_cost_head_body_verifies_only_against_its_own_digest` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R722.7` | `crates/medulla-h-admin-tests/src/connector_pack_served/source_approval.rs::approve_source_requires_current_head_and_contract_digest` |
| Behavior | `MEDULLA-FEDERATED-QUERY-R733` | `crates/medulla-uql/tests/group_stage.rs::group_by_label_counts_rows`, `crates/medulla-uql/tests/group_stage.rs::unknown_field_is_refused` and `tests/query/test_uql_group_served.py::test_node_type_counts_over_the_wire` (L2, L4). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R734` | `crates/medulla-uql/tests/order_skip_stage.rs::order_is_stable_with_row_id_tiebreak` and `crates/medulla-uql/tests/order_skip_stage.rs::skip_past_the_cap_is_refused` (L2). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R735` | `crates/medulla-uql/tests/edges_source.rs::edges_rows_carry_source_target_rel_and_properties` (L2: rel and predicate filter, typed cells, key order, non-relational refusal, print round-trip) and `tests/query/test_uql_edges_served.py::test_edge_rows_respect_edge_read_scope` (L4: an edge to a node hidden by the caller's read authority is absent). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R736` | Satisfied only when every child is satisfied. Root journey: `tests/query/test_evidence_forest_served.py::test_forest_fits_budget_and_keeps_supported_evidence` (planned) (L4). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R736.1` | `crates/medulla-result-types/tests/evidence_forest.rs::scores_stay_separate_and_bounded` (planned) (L2). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R736.2` | `crates/medulla-plan/tests/evidence_forest.rs::expansion_respects_hops_and_cap` (planned) (L2). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R736.2` | `crates/medulla-plan/src/evidence_forest.rs::tests::plan_forest_graph_reads_projected_view_and_similarity` (planned) (L2): `PlanForestGraph` schema and similarity relations over a projected view, no hidden target. |
| Behavior | `MEDULLA-FEDERATED-QUERY-R736.3` | `crates/medulla-plan/tests/evidence_forest.rs::selection_is_a_forest_within_budget_and_drops_redundant_and_conflicting` (planned) (L2). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R736.4` | `tests/query/test_evidence_forest_served.py::test_round_with_budget_returns_forest_rows` (L4). |
| Behavior | `MEDULLA-FEDERATED-QUERY-R736.5` | `tests/query/test_evidence_forest_served.py::test_forest_fits_budget_and_keeps_supported_evidence` (planned) (L4). |

- **MEDULLA-FEDERATED-QUERY-R737:** `crates/medulla-exec/tests/rowset_columns.rs::group_and_projection_share_one_typed_row_shape`. Proves the row at its entry point; no receipt is asserted.
- **MEDULLA-FEDERATED-QUERY-R737.1:** `crates/medulla-exec/tests/rowset_columns.rs::return_projects_node_properties_through_read_authority` (planned) (L2): a property name in `RETURN` becomes a typed column, an unreadable property is a null cell, an unknown name refuses with `UQL_UNKNOWN_CHANNEL`.
- **MEDULLA-FEDERATED-QUERY-R720.8:** `crates/medulla-h-query/tests/explain_plan_dag.rs::explain_reports_nodes_and_root_count`. Proves the row at its entry point; no receipt is asserted.
- **MEDULLA-FEDERATED-QUERY-R720.9:** `crates/medulla-uql/tests/union_and_window.rs::union_and_valid_as_of_window_compile_into_one_plan`. Proves the row at its entry point; no receipt is asserted.

## Explicit state machine rows (Article XXXI)

- `MEDULLA-FEDERATED-QUERY-R738`: see each child (rollup).
- `MEDULLA-FEDERATED-QUERY-R738.1`: `crates/medulla-types/src/capability_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-types/src/capability_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-types/src/capability_machine.rs::tests::no_writer_sets_status_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::capability_machine_matches_edge_table` (planned, L1): proves: CapabilityEntry/CapabilityStatus state machine: route 2 census findings through CapabilityStatus::apply.
- `MEDULLA-FEDERATED-QUERY-R738.3`: `crates/medulla-types/src/claim_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-types/src/claim_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-types/src/claim_machine.rs::tests::no_writer_sets_state_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::claim_machine_matches_edge_table` (planned, L1): proves: ClaimRecord/ClaimState state machine: route 1 census findings through ClaimState::apply.
- `MEDULLA-FEDERATED-QUERY-R738.5`: `crates/medulla-types/src/contradiction_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-types/src/contradiction_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-types/src/contradiction_machine.rs::tests::no_writer_sets_status_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::contradiction_machine_matches_edge_table` (planned, L1): proves: ContradictionRecord/ContradictionStatus state machine: route 1 census findings through ContradictionStatus::apply.
- `MEDULLA-FEDERATED-QUERY-R738.7`: `crates/medulla-types/src/gap_topic_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-types/src/gap_topic_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-types/src/gap_topic_machine.rs::tests::no_writer_sets_status_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::gap_topic_machine_matches_edge_table` (planned, L1): proves: GapTopic/GapStatus state machine: route 1 census findings through GapStatus::apply.
- `MEDULLA-FEDERATED-QUERY-R738.8`: `crates/medulla-types/src/geo_task_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-types/src/geo_task_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-geo/src/geotask.rs::tests::status_moves_only_through_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::geo_task_machine_matches_edge_table` (L1): proves `GeoTask.status` is `TaskStatusKind` and moves only through `GeoTask::apply`.
- `MEDULLA-FEDERATED-QUERY-R738.10`: `crates/medulla-result-types/src/retrieval_verdict.rs::tests::descent_level_is_a_classification_not_a_lifecycle` (L1): proves: the DescentStage census finding is fixed by renaming to DescentLevel; the text form is unchanged and the old name is gone.
- `MEDULLA-FEDERATED-QUERY-R738.11`: `crates/medulla-result-types/src/retrieval_round.rs::tests::solver_outcome_is_a_result_value_not_a_lifecycle` (L1): proves: the SolverStatus census finding is fixed by renaming to SolverOutcome; the text form is unchanged and the old name is gone.
- `MEDULLA-FEDERATED-QUERY-R738.12`: `crates/medulla-catalog-source-types/src/distribution.rs::tests::rng_word_is_not_a_lifecycle_field` (L1): proves: Non-lifecycle fields named `state`: the generator word of six `SplitMix64` pseudo-random generators.
- `MEDULLA-FEDERATED-QUERY-R738.13`: `crates/medulla-geo/src/gpx.rs::tests::tag_kind_is_one_enum_and_both_flags_are_gone` (L1): proves: Tag kind flags: `is_close` and `is_self_closing` in the GPX tag parser.
- `MEDULLA-FEDERATED-QUERY-R738.14`: `crates/medulla-result-types/src/source_query.rs::tests::source_query_boundary_is_a_position_not_a_lifecycle` (L1): proves: the SourceQueryPhase census finding is fixed by renaming to SourceQueryBoundary; the text form is unchanged and the old name is gone.
- `MEDULLA-FEDERATED-QUERY-R738.15`: `crates/medulla-catalog-source-types/src/embedding_promotion.rs::tests::promotion_probe_point_is_a_label_not_a_lifecycle` (L1): proves: the PromotionStage census finding is fixed by renaming to PromotionProbePoint; the text form is unchanged and the old name is gone.
- `MEDULLA-FEDERATED-QUERY-R738.16`: `crates/medulla-result-types/src/epistemic_operations/trace_outcome_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-result-types/src/epistemic_operations/trace_outcome_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-result-types/src/epistemic_operations/trace_outcome_machine.rs::tests::no_writer_sets_status_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::trace_outcome_machine_matches_edge_table` (L1): proves: TraceOutcome/TraceOutcomeStatus state machine: route 1 census findings through TraceOutcomeStatus::apply.
- `MEDULLA-FEDERATED-QUERY-R738.17`: `crates/medulla-query-types/src/uql_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-query-types/src/uql_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-query-types/src/uql_machine.rs::tests::no_writer_sets_stage_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::uql_machine_matches_edge_table` (L1): proves: UqlStageReport/UqlStage state machine: route 1 census findings through UqlStage::apply.
- `MEDULLA-FEDERATED-QUERY-R738.18`: retired; see `MEDULLA-FEDERATED-QUERY-R738.11`.
- `MEDULLA-FEDERATED-QUERY-R739`: see each child (rollup).
- `MEDULLA-FEDERATED-QUERY-R739.1`: `crates/medulla-h-decide-base/src/decide/drift_registry.rs::tests::every_legal_transition_applies`, `crates/medulla-h-decide-base/src/decide/drift_registry.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-h-decide-base/src/decide/drift_registry.rs::tests::no_writer_sets_state_outside_transition`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::shard_monitor_machine_matches_edge_table` (L1): proves: ShardMonitor/ShardMonitorState state machine: holder-level transition delegating to ShardMonitorState::apply.
- `MEDULLA-FEDERATED-QUERY-R739.2`: `crates/medulla-result-types/src/source_query.rs::tests::source_query_failure_step_is_not_a_lifecycle_field` (L1): proves: SourceQueryFailure/SourceQueryStage is a failure position, not a lifecycle: rename, no machine.
- `MEDULLA-FEDERATED-QUERY-R739.3`: `tests/test_wire_mirror_state_words.py::test_uql_proof_step_field_is_clause_not_stage` (L1): proves each generated `UqlProofStep*Body` mirror carries `clause` and no `stage` or `kind` field, and that a body keyed `stage` is refused.

## Graph media types, guided retrieval, shape policies and builtins (R740, R741, R706.8 to R706.12, R742)

- `MEDULLA-FEDERATED-QUERY-R740`: `tests/federated/test_graph_media_types_served.py::test_each_media_type_round_trips` (planned, L4): proves the engine reads and writes each graph in six rdf media types (rollup). The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R740.1`: `crates/medulla-server-blob/tests/graph_store_media_types.rs::each_media_type_parses_and_each_refusal_leaves_store_unchanged` (planned, L3): proves behavior: write parses by exact media type. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R740.2`: `crates/medulla-rdf/tests/graph_media_types.rs::construct_result_serializes_in_each_type` (planned, L2): proves behavior: graph reads serialize in the requested media type. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R740.3`: `tests/federated/test_graph_media_types_served.py::test_write_event_and_http_route_share_one_parser` (planned, L4): proves wiring: one write path for the http route and the served event. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R740.4`: `tests/federated/test_graph_media_types_served.py::test_each_media_type_round_trips` (planned, L4): proves hot-path proof: each media type round-trips through the served entry. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R740.5`: `crates/medulla-server-graph/tests/rdf_graph_write_graph_field.rs::graph_field_targets_one_graph_and_delete_clears_it` (planned, L3); `tests/federated/test_graph_media_types_served.py::test_graph_field_addresses_one_named_graph` (planned, L4): proves behavior: an optional graph names the target of a served graph write, graph delete and graph read. The owning change adds them at these exact paths.
- `MEDULLA-FEDERATED-QUERY-R740.6`: `crates/medulla-server-blob/tests/graph_store_read_auth.rs::an_authorised_get_returns_the_graph_and_an_unauthorised_one_refuses` (planned, L3): proves behavior: graph-store http get and head read the named graph for an authorised bearer and refuse otherwise. The `+`, `@` and `#` path decode is asserted by `crates/medulla-server-blob/src/sparql_http.rs::tests::gsp_target_resolves_indirect_and_direct` (L1). The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R741`: `tests/retrieval/test_guided_discover_served.py::test_seeded_walk_respects_hop_filter_and_rls` (planned, L4): proves discover accepts caller seeds and per-hop restrictions (rollup). The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R741.1`: `crates/medulla-graph-core/tests/hop_filter.rs::each_axis_filters_one_hop` (planned, L2): proves model and behavior: seeds and hop filter. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R741.2`: `crates/medulla-h-graph-gateway-graph-ops/src/graph_ops/discover_seed_tests.rs::each_refusal_names_its_code_and_hides_the_cause` (planned, L2): proves refusal: seed and filter errors. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R741.3`: `crates/medulla-h-graph-gateway-graph-ops/src/graph_ops/discover_seed_tests.rs::discover_routes_filter_to_expand_hops` (planned, L3): proves wiring: the walk takes the filter at the one expansion call. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R741.4`: `tests/retrieval/test_guided_discover_served.py::test_seeded_walk_respects_hop_filter_and_rls` (planned, L4): proves hot-path proof: a seeded, filtered walk through served `discover`. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R706.8`: `crates/medulla-exec-incremental/src/policy_mask.rs::tests::shape_policy_round_trips_and_empty_set_is_identity` (planned, L1): proves model: a query policy may be a shape with a closed effect. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R706.9`: `crates/medulla-exec/tests/shape_policy.rs::three_outcomes_on_a_fixed_graph` (planned, L2): proves behavior: each result node gets one of three outcomes. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R706.10`: `crates/medulla-exec/tests/shape_policy.rs::invalid_shape_and_violation_refuse_without_values` (planned, L2): proves refusal: invalid shapes and violations. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R706.11`: `crates/medulla-exec/tests/shape_policy.rs::evaluation_appends_one_audit_record_with_counts_only` (planned, L3): proves evidence: one audit record per evaluation. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R706.12`: `tests/federated/test_policy_shape_served.py::test_filter_and_refuse_shapes_over_uql_and_sparql` (planned, L4): proves wiring and hot-path proof: shape policies apply to every query language. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R742`: `tests/federated/test_sparql_builtins_served.py::test_identifier_building_query` (planned, L4): proves the sparql evaluator implements the complete sparql 1.1 builtin function set (rollup). The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R742.1`: `crates/medulla-rdf/tests/sparql_builtin_conformance.rs::every_builtin_matches_its_w3c_vector` (planned, L2): proves behavior: the builtin set and its error rule. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R742.2`: `tests/federated/test_sparql_builtins_served.py::test_identifier_building_query` (planned, L4): proves hot-path proof: an identifier-building query through the served method. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R742.3`: `crates/medulla-rdf/tests/sparql_builtin_conformance.rs::typed_terms_match_the_w3c_vectors` (planned, L2): proves behavior: a solution binding carries an rdf term. The owning change adds it at this exact path.

## Graph visualization reads (R743, R744)

- `MEDULLA-FEDERATED-QUERY-R743`: `tests/federated/test_graph_viz_algorithms_served.py::test_a_hidden_node_answers_byte_identically_to_an_unknown_one` (L4): proves: graph algorithms accept a visibility-limited `node_ids` scope and answer typed views (rollup).
- `MEDULLA-FEDERATED-QUERY-R743.1`: `crates/medulla-result-types/src/compute_result/algorithms.rs::tests::a_scope_is_serialized_only_when_the_request_carried_one` (L1): proves: model: the `node_ids` field and the typed result views.
- `MEDULLA-FEDERATED-QUERY-R743.2`: `crates/medulla-graph-core/src/graph/view.rs::restrict_tests::restricting_keeps_the_induced_subgraph_and_drops_incident_edges` (L1), `crates/medulla-server-served-tests-observability/src/split_tests/graph_algorithm_scope_tests.rs::a_node_the_caller_cannot_see_answers_byte_identically_to_an_unknown_one` (L3): proves: behavior: the induced subgraph, limited to the visible set, with no existence oracle.
- `MEDULLA-FEDERATED-QUERY-R743.3`: `crates/medulla-server-served-tests-observability/src/split_tests/graph_algorithm_scope_tests.rs::a_scope_runs_on_the_induced_subgraph_and_reports_what_it_selected` (L3): proves: wiring: the scope reaches the three served handlers.
- `MEDULLA-FEDERATED-QUERY-R743.4`: `crates/medulla-server-served-tests-observability/src/split_tests/graph_algorithm_scope_tests.rs::a_scope_above_the_batch_bound_is_refused_whole` (L3), `tests/federated/test_graph_viz_algorithms_served.py::test_a_scope_above_the_batch_bound_is_refused` (L4): proves: refusal: a scope above the batch bound.
- `MEDULLA-FEDERATED-QUERY-R743.5`: `tests/test_graph_algorithm_scope_client.py::test_pagerank_sends_node_ids_only_when_scoped_and_decodes_the_view` (L1), `tests/federated/test_graph_viz_algorithms_served.py::test_python_client_marshals_node_ids_and_decodes_the_typed_views` (L4): proves: python mirror: the typed views and the `node_ids` argument.
- `MEDULLA-FEDERATED-QUERY-R743.6`: `tests/federated/test_graph_viz_algorithms_served.py::test_a_hidden_node_answers_byte_identically_to_an_unknown_one` (L4): proves: hot-path proof: a hidden node and an unknown node answer identically through the served client.
- `MEDULLA-FEDERATED-QUERY-R743.7`: `crates/medulla-capabilities/src/scopes/tests.rs::a_graph_algorithm_scope_is_chosen_by_whether_the_request_names_node_ids` (L1), `crates/medulla-server-served-tests-observability/src/split_tests/graph_algorithm_scope_tests.rs::a_graph_read_principal_is_allowed_a_scoped_call_and_refused_a_whole_graph_call` (L3): proves: wiring: the scope of a graph algorithm follows the request shape.
- `MEDULLA-FEDERATED-QUERY-R744`: `tests/federated/test_graph_viz_algorithms_served.py::test_cluster_hierarchy_reads_answer_the_published_views` (L4): proves: the cluster hierarchy reads answer the published `ClusterLevelView` and `ClusterExpansion` (rollup).
- `MEDULLA-FEDERATED-QUERY-R744.1`: `crates/medulla-result-types/src/compute_result/algorithms.rs::tests::the_published_cluster_views_round_trip_with_their_wire_field_names` (L1): proves: model: the published views compare and round-trip.
- `MEDULLA-FEDERATED-QUERY-R744.2`: `tests/test_cluster_hierarchy_client.py::test_clusters_sends_level_and_optional_parent` (L1): proves: python mirror: the client returns the published views.
- `MEDULLA-FEDERATED-QUERY-R744.3`: `crates/medulla-server-served-tests-observability/src/split_tests/cluster_hierarchy_served_tests.rs::refresh_then_reads_answer_the_published_level_and_expansion_views` (L3), `tests/federated/test_graph_viz_algorithms_served.py::test_cluster_hierarchy_reads_answer_the_published_views` (L4): proves: wiring: the served reads answer the typed views from the cached hierarchy.
- `MEDULLA-FEDERATED-QUERY-R745`: `crates/medulla-h-query/src/query/observer_feed_tests.rs::one_event_per_query_with_digest_and_no_text` (L1); `tests/federated/test_query_observer_feed_served.py::test_a_query_appends_one_query_event` (L3) (planned): proves a refused query emits state `refused`; the event attrs hold no query text; a full queue drops the event and the query still answers.
- `MEDULLA-FEDERATED-QUERY-R746`: Rollup closes when its children are verified. Root L4 journey `tests/federated/test_sparql_dataset_served.py::test_a_join_across_three_graphs_answers_from_one_snapshot` (planned, L4): proves served SPARQL evaluates over a bounded set of named graphs (rollup).
- `MEDULLA-FEDERATED-QUERY-R746.1`: `crates/medulla-protocol-types-tests/src/sparql_dataset_tests.rs::sparql_dataset_fields_default_empty_and_round_trip` (planned, L1): proves model: the dataset parameters of `Method::Sparql`.
- `MEDULLA-FEDERATED-QUERY-R746.2`: `crates/medulla-h-sparql/src/rdf/dataset.rs::tests::a_denied_graph_and_an_unknown_graph_refuse_identically` (planned, L1); `crates/medulla-server-served-tests/src/split_tests/sparql_dataset_served_tests.rs::two_writers_between_graphs_never_split_one_query_snapshot` (planned, L3): proves behavior: one snapshot of the graphs the caller may read.
- `MEDULLA-FEDERATED-QUERY-R746.3`: `crates/medulla-server-served-tests/src/split_tests/sparql_dataset_served_tests.rs::a_mask_policy_masks_a_value_read_through_a_named_graph` (planned, L3): proves wiring: the caller's policies reach every graph of the dataset.
- `MEDULLA-FEDERATED-QUERY-R746.4`: `tests/test_client_sparql_dataset.py::test_dataset_arguments_reach_the_request_and_a_relative_iri_refuses` (planned, L1): proves python mirror: the client names the dataset.
- `MEDULLA-FEDERATED-QUERY-R746.5`: `tests/federated/test_sparql_dataset_served.py::test_a_join_across_three_graphs_answers_from_one_snapshot` (planned, L4): proves hot-path proof: a join across three graphs through the served client.
- `MEDULLA-FEDERATED-QUERY-R747`: Rollup closes when its children are verified. Root L4 journey `tests/federated/test_rdf_chunked_write_served.py::test_a_graph_larger_than_one_frame_commits_atomically` (planned, L4): proves a bulk RDF write is staged in chunks and committed once (rollup).
- `MEDULLA-FEDERATED-QUERY-R747.1`: `crates/medulla-server-graph-served-methods/src/dispatch/rdf_stage.rs::tests::every_legal_transition_applies_and_every_illegal_pair_is_refused` (planned, L1): proves model: the stage record and its state machine.
- `MEDULLA-FEDERATED-QUERY-R747.2`: `crates/medulla-server-graph-served-methods/src/dispatch/rdf_stage.rs::tests::a_gap_a_wrong_digest_and_an_oversized_chunk_each_refuse_and_abort` (planned, L1): proves behavior: chunks append in order and the commit verifies before it writes.
- `MEDULLA-FEDERATED-QUERY-R747.3`: `crates/medulla-server-served-tests/src/split_tests/rdf_stage_served_tests.rs::a_caller_without_the_write_scope_is_refused_on_both_methods` (planned, L3): proves wiring: the router reaches the stage handlers and the scopes are declared.
- `MEDULLA-FEDERATED-QUERY-R747.4`: `crates/medulla-server-served-tests/src/split_tests/rdf_stage_served_tests.rs::each_oversized_body_refuses_with_the_limit_and_the_alternative` (planned, L3): proves refusal: an oversized single body names its limit and its alternative.
- `MEDULLA-FEDERATED-QUERY-R747.5`: `tests/test_client_rdf_chunked.py::test_chunks_carry_a_rising_seq_and_the_commit_carries_the_digest` (planned, L1): proves python mirror: one call writes a large graph in chunks.
- `MEDULLA-FEDERATED-QUERY-R747.6`: `tests/federated/test_rdf_chunked_write_served.py::test_a_graph_larger_than_one_frame_commits_atomically` (planned, L4): proves hot-path proof: a graph larger than one frame commits atomically.
- `MEDULLA-FEDERATED-QUERY-R748`: `tests/federated/test_entailments_served.py::test_each_entailment_kind_answers_served_sparql_and_a_revision_marks_it_stale` (planned, L4): proves verify: materialized entailments of every rule kind answer served SPARQL.
- `MEDULLA-FEDERATED-QUERY-R749`: Rollup closes when its children are verified. Root L4 journey `tests/federated/test_sparql_update_served.py::test_two_guarded_updates_on_one_prior_state_cannot_both_commit` (planned, L4): proves a guarded update commits only on the snapshot it was planned on (rollup).
- `MEDULLA-FEDERATED-QUERY-R749.1`: `crates/medulla-server-graph-served-methods/src/dispatch/sparql_update.rs::tests::a_commit_on_a_moved_graph_refuses_base_stale_and_writes_nothing` (planned, L1): proves behavior: the planned graph versions are checked at commit.
- `MEDULLA-FEDERATED-QUERY-R749.2`: `tests/federated/test_sparql_update_served.py::test_two_guarded_updates_on_one_prior_state_cannot_both_commit` (planned, L4): proves hot-path proof: two concurrent guarded updates, exactly one commits.
- `MEDULLA-FEDERATED-QUERY-R750`: `tests/federated/test_graph_names_and_tls_served.py::test_fragment_and_percent_encoded_graph_names_and_mutual_tls_hold` (planned, L4): proves verify: any absolute IRI names a graph, one connection addresses several, and the native transport secures them.
- `MEDULLA-FEDERATED-QUERY-R751`: Rollup closes when its children are verified. Root L4 journey `tests/federated/test_discover_rdf_literals_served.py::test_a_node_loaded_from_rdf_is_found_by_its_label` (planned, L4): proves hybrid discovery ranks RDF nodes by their label and description literals (rollup).
- `MEDULLA-FEDERATED-QUERY-R751.1`: `crates/medulla-retrieval/src/candidate_rank.rs::tests::label_and_description_literals_feed_the_lexical_score` (planned, L1): proves behavior: the lexical text falls back to the RDF literals.
- `MEDULLA-FEDERATED-QUERY-R751.2`: `tests/federated/test_discover_rdf_literals_served.py::test_a_node_loaded_from_rdf_is_found_by_its_label` (planned, L4): proves hot-path proof: an RDF-only node is found by keyword.
- `MEDULLA-FEDERATED-QUERY-R752`: Rollup closes when its children are verified. Root L4 journey `tests/federated/test_add_triples_datasets_served.py::test_nquads_and_trig_split_into_their_graphs` (planned, L4): proves addTriples accepts N-Quads and TriG (rollup).
- `MEDULLA-FEDERATED-QUERY-R752.1`: `crates/medulla-h-sparql/src/rdf/triples.rs::tests::quads_group_by_graph_and_one_refusal_writes_nothing` (planned, L1); `tests/test_client_add_triples_formats.py::test_exactly_one_of_four_formats_is_required` (planned, L1): proves behavior: the two new formats parse through the existing parsers.
- `MEDULLA-FEDERATED-QUERY-R752.2`: `tests/federated/test_add_triples_datasets_served.py::test_nquads_and_trig_split_into_their_graphs` (planned, L4): proves hot-path proof: one TriG body fills two graphs.
- `MEDULLA-FEDERATED-QUERY-R753`: Rollup closes when its children are verified. Root L4 journey `tests/federated/test_shacl_stored_graphs_served.py::test_validation_by_stored_graph_names_matches_inline_validation` (planned, L4): proves shaclValidate validates stored graphs by name (rollup).
- `MEDULLA-FEDERATED-QUERY-R753.1`: `crates/medulla-h-sparql/src/rdf/validation.rs::tests::stored_and_inline_sources_give_equal_reports_and_bad_combinations_refuse` (planned, L1): proves behavior: stored graphs are exported and validated on the engine.
- `MEDULLA-FEDERATED-QUERY-R753.2`: `tests/federated/test_shacl_stored_graphs_served.py::test_validation_by_stored_graph_names_matches_inline_validation` (planned, L4): proves hot-path proof: validation by name equals inline validation.

## Document intelligence row proofs

Each row names a planned test at an exact path; the owning change adds it there.

- `MEDULLA-FEDERATED-QUERY-R653.11`: `crates/medulla-plan/src/corpus_retrieval.rs::tests::entity_passages_follow_same_as_and_rank_by_pattern` (planned, L1): proves behavior: entity mode returns the source passages, joining the entity and lexical layers.
- `MEDULLA-FEDERATED-QUERY-R653.12`: `tests/retrieval/test_corpus_retrieve_served.py::test_entity_question_returns_passages` (planned, L4): proves hot-path proof: one question returns entities and their passages through the wire.
- `MEDULLA-FEDERATED-QUERY-R754`: `crates/medulla-exec/src/exec/path.rs::tests::shortest_path_is_deterministic_and_bounded` and `tests/query/test_path_served.py::test_path_names_each_hop_and_refuses_over_bound` (planned, L3).

## Failure modes

The matrix covers the document intelligence rows. A cell names the covering row or gives the reason it does not apply.

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-FEDERATED-QUERY-R653.11` | `MEDULLA-FEDERATED-QUERY-R653.11` | `MEDULLA-FEDERATED-QUERY-R653.11` | n/a: a read writes nothing | n/a: a read writes nothing | n/a: a read writes nothing | `MEDULLA-FEDERATED-QUERY-R653.11` | `MEDULLA-FEDERATED-QUERY-R653.11` | `MEDULLA-FEDERATED-QUERY-R653.11` |
| `MEDULLA-FEDERATED-QUERY-R653.12` | `MEDULLA-FEDERATED-QUERY-R653.11` | `MEDULLA-FEDERATED-QUERY-R653.11` | n/a: a read writes nothing | n/a: a read writes nothing | n/a: a read writes nothing | `MEDULLA-FEDERATED-QUERY-R653.11` | `MEDULLA-FEDERATED-QUERY-R653.11` | `MEDULLA-FEDERATED-QUERY-R653.11` |
| `MEDULLA-FEDERATED-QUERY-R754` | MEDULLA-FEDERATED-QUERY-R754 | n/a: no-prerequisite | n/a: one-snapshot | n/a: all-or-nothing | n/a: read-only | MEDULLA-FEDERATED-QUERY-R754 | n/a: scope-bound | n/a: additive |
| `MEDULLA-FEDERATED-QUERY-R756` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.1` | `MEDULLA-FEDERATED-QUERY-R756.1` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.2` | `MEDULLA-FEDERATED-QUERY-R756.2` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.3` | `MEDULLA-FEDERATED-QUERY-R756.3` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.8` | `MEDULLA-FEDERATED-QUERY-R756.8` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.9` | `MEDULLA-FEDERATED-QUERY-R756.9` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R756.10` | `MEDULLA-FEDERATED-QUERY-R756.10` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.7` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.6` | `MEDULLA-FEDERATED-QUERY-R756.5` | `MEDULLA-FEDERATED-QUERY-R756.4` | `MEDULLA-FEDERATED-QUERY-R756.6` |
| `MEDULLA-FEDERATED-QUERY-R077.2` | `MEDULLA-FEDERATED-QUERY-R077.2` | `MEDULLA-FEDERATED-QUERY-R077.2` | n/a: admission commits through the one semantic store | n/a: the check runs before any write | n/a: a refused admission writes nothing | n/a: one schema read per admission | `MEDULLA-FEDERATED-QUERY-R077.2` | n/a: no new method or table |
| `MEDULLA-FEDERATED-QUERY-R085.3` | `MEDULLA-FEDERATED-QUERY-R085.3` | `MEDULLA-FEDERATED-QUERY-R085.3` | `MEDULLA-FEDERATED-QUERY-R085.3` | n/a: a read writes nothing | n/a: a read writes nothing | `MEDULLA-FEDERATED-QUERY-R085.3` | `MEDULLA-FEDERATED-QUERY-R085.3` | n/a: a read method with no stored state |
| `MEDULLA-FEDERATED-QUERY-R707.3` | `MEDULLA-FEDERATED-QUERY-R707.3` | `MEDULLA-FEDERATED-QUERY-R707.2` | `MEDULLA-FEDERATED-QUERY-R707.3` | n/a: the coordinated update commits or refuses as a whole | `MEDULLA-FEDERATED-QUERY-R707.3` | n/a: bounded by the served request deadline | `MEDULLA-FEDERATED-QUERY-R707.3` | n/a: no new code or stored shape |
| `MEDULLA-FEDERATED-QUERY-R722.11` | `MEDULLA-FEDERATED-QUERY-R722.11` | `MEDULLA-FEDERATED-QUERY-R722.11` | n/a: a read writes nothing | n/a: a read writes nothing | n/a: a read writes nothing | `MEDULLA-FEDERATED-QUERY-R722.11` | `MEDULLA-FEDERATED-QUERY-R722.11` | `MEDULLA-FEDERATED-QUERY-R722.11` |
- `MEDULLA-FEDERATED-QUERY-R755`: `crates/medulla-server-served-tests/src/split_tests/node_count_by_source_tests.rs::node_count_by_source_groups_readable_nodes_by_provenance_source` (planned, L3): proves behavior: node counts group by the connector that produced each node. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R755.1`: `crates/medulla-server-served-tests/src/split_tests/node_count_by_source_tests.rs::node_count_by_source_also_groups_readable_nodes_by_class` (planned, L3): proves behavior: the per-source count also answers the count by class. The owning change adds it at this exact path.
- `MEDULLA-FEDERATED-QUERY-R756.9`: `crates/medulla-server-served-tests/src/split_tests/semantic_stage_worker_tests.rs::code_explanation_becomes_searchable_with_no_stage_calls` (L3): proves hot-path proof: one binding is admitted through `SemanticIndexOp::AdmitBinding` over a `CodeExplanation` node's `text` property, one node is written through `Method::AddNode`, the engine's stage worker makes it searchable with no stage call from the test, the node's entity id is the first hit of a live search, and a second write of changed text advances the live generation.
- `MEDULLA-FEDERATED-QUERY-R756.9`: `crates/medulla-server-served-tests/src/split_tests/semantic_stage_worker_tests.rs::design_becomes_searchable_with_no_stage_calls` (L3): proves hot-path proof: the same proof over a `Design` node.
- `MEDULLA-FEDERATED-QUERY-R756.9`: `crates/medulla-server-served-tests/src/split_tests/semantic_stage_worker_tests.rs::an_unbound_type_wakes_nothing` (L3): proves a node of an unbound type wakes nothing: the commit records no source-dirty intent, and once a binding covers the type the next write of it emits exactly one wakeup.
