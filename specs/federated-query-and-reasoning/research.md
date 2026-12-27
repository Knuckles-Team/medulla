# MEDULLA-FEDERATED-QUERY — Research

Governing plan: [plan.md](plan.md). Each entry describes a capability that rows `MEDULLA-FEDERATED-QUERY-R058.6` to `MEDULLA-FEDERATED-QUERY-R058.9` adopt. The entries describe techniques, not products.

## 1. How an NL answer stays consistent with approved meaning

**Decision.** A governed term carries one certified definition and its lineage. The engine checks each candidate query against the certified definitions of the terms it uses before it runs the query. The result lists those terms, so the caller sees which approved meaning produced the answer (`MEDULLA-FEDERATED-QUERY-R058.6`).

**Technique.** Treat the check as one more typed feedback step in the existing bounded correction loop. A mismatch costs one planner step and never a separate service.

**Rejected.** A second metadata store for definitions. The definitions are graph facts on `:GlossaryTerm`, in the one engine.

## 2. How approved corrections improve later answers

**Decision.** A certifier records a correction as a fact: the question, the rejected query and the approved query (`MEDULLA-FEDERATED-QUERY-R058.7`). Planning context includes matching approved pairs as examples.

**Technique.** Corrections ground planning; they never edit a certified definition. A definition changes only by its own certification.

**Rejected.** Learning from every answer the caller did not reject. Silence is not approval.

## 3. How a multi-turn question becomes plannable

**Decision.** A follow-up is rewritten into one standalone question before planning, and the result discloses the rewrite (`MEDULLA-FEDERATED-QUERY-R058.8`).

**Technique.** One extra planner call, bounded by a turn count. Without history the step is skipped.

## 4. How two sources that disagree on a term are handled

**Decision.** The engine records a conflict fact and treats the term as uncertified until a certifier resolves it (`MEDULLA-FEDERATED-QUERY-R058.9`).

**Rejected.** Automatic merging of definitions. A silent merge produces answers whose meaning nobody approved.

## Evidence forests for context selection

Rows `MEDULLA-FEDERATED-QUERY-R736` to `MEDULLA-FEDERATED-QUERY-R736.5` adopt this technique.

**Decision.** The engine builds a candidate graph from the seed memories. It follows schema relations and semantic relations for a small number of hops. It scores each candidate twice. The first score is direct support: how well the candidate answers the query. The second score is verification cost: how costly it is to check the relation that links the candidate to its parent. The engine keeps the two scores apart so a cheap, well supported candidate wins over a costly one.

**Technique.** Selection is greedy by gain per token. Gain is support minus verification cost. The engine lowers the gain of a candidate that repeats chosen evidence. It zeroes the gain of a candidate that conflicts with chosen evidence. Each chosen candidate hangs from one chosen parent. The result is a forest, and each tree shows how its evidence connects to a seed. Selection stops at the token budget.

**Why.** A flat top-k list repeats near-duplicate facts. It also hides how a fact connects to the query. A forest is compact and explains itself. The sufficiency judge of `MEDULLA-FEDERATED-QUERY-R081` reads the same rows, so no second consumer is needed.

**Rejected.**
- A flat top-k list with a larger k. It spends the budget on duplicates.
- A model call to verify every relation. It adds latency and cost per candidate.
- A second retrieval store for forests. The candidates are graph facts in the one engine.

**Values.** Two hops, a 2000-candidate cap and the penalty weights are starting defaults. The nightly benchmark group `retrieval/evidence_forest` replaces them with measured values. The target is at least 20 percent fewer tokens than top-k at equal recall, p99 150 ms and 128 MiB.

## Decision: One result shape for GROUP and projections

**Decision.** RowSet gains a typed tabular channel (named variables plus typed values per row) used by GROUP and every projection (`MEDULLA-FEDERATED-QUERY-R737`). Id and score stay as ordinary columns. A parallel group-result type would give every consumer two shapes to read.

**Built (R737, R733).** The value channels and the text columns stopped being two side tables:
both are typed views of one cell table in `RowSet`, so `GROUP` (keys as text, `COUNT` as int, the
other aggregates as float) and `RETURN` read and write the same thing. `RETURN` keeps text
columns because they are the row's source provenance, which the encoder returns beside the
channels. `label` as a GROUP key reads the node label from the same fields `Scan` reads. A
served answer with `GROUP` and no `RETURN` returns its aggregate columns, so a graph view needs
no projection to see its counts. The `uql.group.max_groups` knob reaches the executor through
`Budget::max_groups`, set by the served planner, so the executor reads no registry itself.

## Decisions: stored-query serving (MEDULLA-FEDERATED-QUERY-R708.3, R708.4, R708.8)

- **Template.** `StoredQueryPut` and `StoredQueryCall` follow the live-artifact methods end to end: handler family in `crates/medulla-h-query/src/query/stored_query.rs` routed by an `is_stored_query_method` check in `dispatch_query_family`; node writes through the staged query gateway (`is_query_gateway_method`, `GATEWAY_ROUTED`, `query_method_name`); write classification; capability descriptors with the `query:write` and `query:read` scopes; result contract entries; `ServerErrorCode` variants and the `STORED_QUERY_` method prefix; audit control line; capability snapshot lists; wire vector fixture; served Python test.
- **Where the model lives.** The wire request carries `StoredQuery`, and `medulla-protocol-types` cannot depend on `medulla-exec`. The model moves to `crates/medulla-source-types/src/stored_query.rs` beside `LiveArtifact`, which already depends on `medulla-identity-types` for the sharing enum. `medulla-exec` drops its copy; the R708.1 test binding moves with it.
- **Sharing enum.** The sharing enum is `ShareScope` in `crates/medulla-identity-core-types-relations/src/segment.rs`; the row text "SharingScope" names it. Visibility reuses `owner_or_matching_scope` with the author's tenant and placement stored on the node, so a stored query follows the same rule as every other unit. When MEDULLA-IDENTITY-R610 renames the values to `private`, `org` and `commons`, the codemod covers this field.
- **Languages.** The call executes UQL through `handle_uql` with typed `UqlParam` values bound by name; text never splices. SQL and SPARQL stored queries (row MEDULLA-FEDERATED-QUERY-R708.10) run through the served SQL and SPARQL handlers; neither language has native parameters, so each `$name` outside quoted text and comments is replaced by one typed literal (a string quoted and escaped, a number or boolean as its canonical token), which keeps the value one literal and never query text. A put refuses text that does not parse, that names an undeclared `$name`, or that is a SQL write. Rows come back as one object per row keyed by column, as UQL rows do.
- **Materialized reads.** `MEDULLA-FEDERATED-QUERY-R708.6` benches a materialized result, so it follows `MEDULLA-FEDERATED-QUERY-R708.2` (materialization and refresh) and `MEDULLA-FEDERATED-QUERY-R708.5` (staleness evidence).
- **A call can write.** `StoredQueryCall` rewrites the materialized result when it recomputes, so it is a gateway-routed, write-classified method with scope `query:write`, like `LiveArtifactRefresh`; it is not a read method. The record is one node per (version, argument binding): `stored_query_result:<name>:<version>:<args digest>`.
- **Reuse and recompute.** `serve_materialized` (`crates/medulla-source-types/src/stored_query.rs`) is the one decision. The input generation is the snapshot revision the UQL result reports. `OnChange` runs the query on every call through `handle_uql`; the dependency-keyed result cache (MEDULLA-FEDERATED-QUERY-R017) answers without work while no input changed and reports the old revision, and the record is rewritten only when the revision differs. A graph-wide revision would rewrite the result on every call, because the handler's own result write advances it. `Period` returns the stored record untouched until the period has elapsed. The engine has no maintenance tick, so due-ness is decided on the call; a scheduled job that calls the same function can be added without changing the model.
- **Versions.** Every put publishes one immutable version (`stored_query:<name>:<version>`); a head node (`stored_query_head:<name>`) holds the first author and the highest version. Only the first author publishes later versions of a name (`ACCESS_DENIED` otherwise). A call without a version reads the head. An unknown name or version refuses `STORED_QUERY_NOT_FOUND`.
- **UQL form.** `CALL STORED name@version(arg = literal, ...)` is a statement of its own, not a pipeline stage: `medulla_uql::parse_call_stored` recognises it before `parse_statement`, and `handle_uql` hands it to the same `handle_stored_call` as the method. Arguments are string, number or boolean literals, never text spliced into a query.
- **Retrieval chain.** `MEDULLA-FEDERATED-QUERY-R653.8` needs `expand_hops` below `medulla-plan`: it moves from `crates/medulla-h-graph-ops/src/graph_ops/discover_plan.rs` to `crates/medulla-graph-core/src/hop_expand.rs` (both crates depend on graph-core), and its R090.8 unit test moves with it. Its L4 test needs the served `CorpusRetrieve` method of R653.3. `MEDULLA-FEDERATED-QUERY-R650.6` and `MEDULLA-FEDERATED-QUERY-R703.5` need the served `ContextCompile` method and `context_compile.rs`.

## Context bundle compile decisions (R650.1, R650.2, R652.2, DECISION-ENGINE R137.8)

- One selection kernel: `select` in `medulla-decision-policy` is the only knapsack; `compile` and the package decision family both call it. A solver result that is not a verified optimum is refused, so a greedy fallback never qualifies.
- A candidate is one resolution of one hit. Its value is the fused value times its token share of the widest resolution, so a smaller resolution is a real trade-off rather than a free choice.
- Fusion is `medulla_text::rrf_fuse`, the function the plan executor already uses; `medulla-text` is always linked, its Tantivy index stays behind the `text` feature.
- `certificate` is absent only for an empty candidate set; every other bundle carries the verified selection.
- Calibration consumes a pinned curve when the source has one and falls back to min-max scaling with a `no_calibration` reason; fitting curves is `MEDULLA-DECISION-ENGINE-R822`.

## Served context compile decisions (R650.3 to R650.6)

- The wire records move below the protocol crate (`medulla-decision-types`, beside the package records) so `Method::ContextCompile` can carry the request and answer the bundle; `medulla-plan` re-exports them and keeps only the compile. One definition, no mirror.
- The engine measures tokens itself: bytes divided by the registered knob `context_facts.bytes_per_token`, rounded up and at least one, the same estimator `ContextFacts` uses. The request's `tokenizer_id` and `tokenizer_version` name the tokenizer the caller's model uses; they are carried into every candidate and the bundle key, and an empty one refuses `CONTEXT_BUDGET_MISSING` together with a zero window.
- Resolutions are real text spans of a node: the name, the name with the first 240 bytes of description, and the name with the whole description. Repeated spans are not offered twice. The citation is the covered byte range of the node text at the graph revision read, with the SHA-256 of that text.
- Arms are the lexical keyword overlap and the semantic store search over the caller's row-projected core, bounded by the lexical scan cap of `Discover`; `hybrid` runs both, a missing embedding degrades `hybrid` to lexical, and `semantic` without an embedding is `INVALID_ARGUMENT`.
- `CONTEXT_ITEM_COST_INVALID` is refused when a query-embedding component or an arm score is non-finite: the item's inclusion value would otherwise reach the solver as an invalid cost.
- `SCOPE_AGENT_UNKNOWN` is refused when `agent_ref` names no node in the caller's tenant graph; the projected core holds no other tenant's rows, so a foreign agent is indistinguishable from an absent one and both refuse.
- `as_of` is accepted only at the served revision; the engine keeps no older read view, so any other value is `INVALID_ARGUMENT` rather than a silent read of the current state.
- A hit whose node declares `access_mode = checked_at_read` goes through `filter_hits` before any fusion. With no registered port the check is unavailable and the hit is dropped, listed in `evidence.unchecked_dropped` and excluded as `denied`. A bundle that needed any such check is never cached.
- The served answer is cached under the caller-scoped hash of the `BundleKey`, invalidated by graph version; the policy digest in the key is the caller-scoped hash, so two callers with different visibility never share a bundle.

## Served retrieval round decisions (R081.11, R081.3, R082.1, R082.2)

- The round's request and result records live in `medulla-result-types`, not `medulla-types`: the parts embed `CalibrationTable`, `SufficiencyVerdict` and the other decision contracts, which sit above `medulla-types`. One definition, no mirror.
- A part joins `RoundRequest` with the row that serves it. The sufficiency part ships with R081.3; the other parts join with their wiring rows. No part exists in the request before something runs it, so no part can be accepted and ignored.
- `run_round` takes the `PlanCtx` the handler binds, so the plan runs on the same row-level-security snapshot, tenant narrowing and legs as `UnifiedQuery`. The method writes and caches nothing.
- A caller's round limit may lower the knob value and never raise it, for sufficiency as for stop.
- `decide_stop` stays pure: the two progress checks arrive as a measured `RoundProgress` built by `round_progress`, and apply only when the context says the round supplied measured evidence. A confidence below the calibrated baseline reports margin 0 so the verdict stays in [0, 1].

## Corpus retrieval decisions (R653.2, R653.3, R653.8 to R653.10)

- The wire types sit in `medulla-types` (the protocol crate carries the request) and `medulla-plan` re-exports them, as the bundle records did. `expand_hops` moves to `medulla-graph-core`: `medulla-h-graph` and `medulla-h-query` are siblings, so a shared walk has to sit below both; there is still exactly one.
- The mode functions read the core only through the `CorpusView` trait; the handler fills it from the row-projected core, so no mode can reach an unreadable row. The request has no `hops` field, so the entity mode walks 2 hops (the spec maximum) and reports that depth.
- Lineage edges run answer to source (`DERIVED_FROM`, `GENERATED_BY`, `CITES` leave the answer); each reached node yields one shortest path, breadth first, ordered by node id, bounded by `retrieval.lineage_depth`.
- A transcript turn is a graph node of type `TranscriptTurn` with `session_id`, `ordinal`, `role` and `content`.
- Grep scans the string properties of each node (optionally only one `type`), line by line; `start` and `end` are byte offsets within the line.
- R703.5 and R722.5 are not in this change: the denied and timeout reads of R703.5 need the registered access port of R703.3, and R722.5 needs the foreign provenance columns; both stay queued.

## Selection and hierarchy parts of the served round (R081.7.3, R081.7.5, R081.9.3, R081.9.5, R081.9.7.3 to R081.9.7.5)

- Decision: the reranker is a server-bound port named by config key `retrieval.reranker_model`, read from the environment like the text embedder. `builtin:lexical-overlap` is the only built-in binding. Any other value names a model artifact and binds nothing until the cross-encoder provider of `MEDULLA-FEDERATED-QUERY-R652.7` registers it; a selection request then refuses `RETRIEVAL_SCORE_PAIR_REQUIRED` instead of scoring with a stand-in.
- Decision: the embedding score of a chunk is the score of its executed row, so selection needs a ranked plan. A row with no score or no `text` property refuses `RETRIEVAL_SCORE_PAIR_REQUIRED`. Only the first `retrieval.rerank_pool` rows are scored; the receipt premise lists the rest as `unscored`.
- Decision: activation evidence is a measured pair of outcomes, not a bare digest. The gate passes the benchmark digest to `check_activation` only when nDCG at 10 lost at most `retrieval.selection_quality_floor` and the mean selected count is at most `retrieval.selection_cost_ratio_max` of the baseline's. `check_activation` stays the only digest comparison; it runs before any reranker call, so a refused activation spends no inference.
- Decision: the hierarchy sources live in `medulla-plan` beside `run_round`, not in `medulla-h-query`, because `medulla-h-query` depends on `medulla-plan` and `run_round` must call them.
- Decision: the snapshot is narrowed to the caller's tenant before the round runs, so every visible community, entity and section belongs to the caller. A node outside the caller's scope is absent, so naming it refuses `RETRIEVAL_HIERARCHY_INVALID` as a dangling reference.
- Decision: a community descent scores a summary or entity by the cosine of the query vector and its stored embedding. A node with no stored embedding scores 0. Each score charges the node's word count as tokens and 1 micro-unit of cost, so the policy's token and cost limits are measured.
- Decision: the flat baseline of a descent premise counts every distinct entity the stored communities name, each visited once. `flat_visits` and `flat_candidates` are therefore equal; they differ only when a later baseline prunes.
- Decision: a section limit refusal returns no receipt. `retrieve_vector_free` stops before it reads past a limit and returns no partial path, so the refusal detail carries `incomplete: true`.
- The section tree is read from stored `SectionNode` graph nodes. The round never takes inline nodes: a request with non-empty `section_nodes` refuses `RETRIEVAL_CONTRACT_INVALID`.

## Viewport queries (R081.103, R725)

- One method pair serves both rows: `ViewportQuery` and `ResolveViewportSelection`. R725 named a second pair (`ViewportBins`, `GraphSelectionResolve`) over the same kernels and handler; two pairs would be two doors for one capability, so R725 now names the one pair and adds its independent-reference test.
- Sources are scoped time series. A `tsdb_series` answers line queries; a `point_table` is a series with two named numeric fields that answers scatter queries. The graph has no maintained x/y index for a scatter source, and the maintained spatial index holds geometry boxes, not table points, so a series with a bounded range read is the simplest source that is already tenant scoped, versioned and durable.
- The source revision is the series store scope version of the caller's tenant and graph. It moves on any append in that scope, so a pin can only be too strict, never too loose. A request that pins nothing reads the current revision and the result pins it.
- Bins are sparse: only non-empty cells and columns return. The scatter cap bounds the non-empty cell count, so an overflowing grid refuses `VIEWPORT_CAP_EXCEEDED` instead of truncating. The byte ceiling is checked on the encoded result; bins serialize as arrays so one stays under the 96-byte allowance.
- Cell and column formulas multiply before they divide (`(v - lo) * n / (hi - lo)`), which keeps integer-valued sources exact; line columns use integer arithmetic on nanosecond timestamps.
- `filter_digest` is part of the viewport identity and is not applied by the engine: a caller filters by choosing the source it reads.
- Block aggregates for the 1,000,000,000-point nightly are a separate row (R081.103.5): the range scan serves the 1,000,000-point proof, and the nightly needs a store change.
- Decision (R081.103.5): the aggregates live in the chunk blob as a trailer, not in a new table. A second table would need its own owner-layout declaration and a second write to keep in step; the trailer is written by the one `Chunk::encode`, so the aggregate and its points cannot disagree and commit together. A chunk stored without the trailer stays readable: the header fixes the length of both forms, so one reader tells them apart without a version field, and acknowledged samples are never lost by an upgrade.
- Decision (R081.103.5): a chunk folds only when it lies wholly inside one pixel column, because folding a chunk that spans columns would move samples between them and break equality with the point scan. Non-finite samples are excluded from every aggregate, as `bin_line` skips them. Scatter is not folded: a cell needs both coordinates per point, so the nightly at 1,000,000,000 points is a line series, and scatter sources stay within the range-scan limit.

## Model scorer of the rerank stage (R652.7)

- Decision: rerank runs in one place, the `ContextCompile` pipeline, in the order fuse, `rerank_top`, calibrate, boost. `Discover` is a cheap navigation read and never reranks.
- Decision: `ModelScorer` adapts the `Reranker` the server already binds by `retrieval.reranker_model`. There is one binding and one provider seam; a second model loader would be a second path. Its scorer id version is the bound artifact revision, so a score from another artifact is never mistaken for it.
- Decision: a model that is configured but absent, or that returns no usable score for every candidate, falls back to the lexical scorer with `fallback = scorer_unavailable`. A server with the key unset runs the lexical scorer as its scorer and reports no fallback, because nothing was lost.
- Decision: a calibration curve pinned for another scorer is not applied; the scores scale min-max and the receipt carries `no_calibration`. Scores from different scorers are never mixed on one curve.
- Decision: the receipt is carried in the bundle evidence as `RerankEvidence` beside the other inline evidence; nothing is stored. Candidates past `retrieval.rerank_k` are not scored and leave the bundle as `below_gap`.
- The champion-pointer read of the calibration curve (`MEDULLA-FEDERATED-QUERY-R652.3`) waits on the pointer read of `MEDULLA-DECISION-ENGINE-R805.13`; until then the stage runs with no pinned curve.


## Stop part wiring and corpus refusals (R082.3, R082.4, R653.4, R653.5)

- Decision: the stop block is the last step of `run_round`. The completed round is the last answer in the history, else the sufficiency part's round, else 1; progress counts as measured only when the request carries prior row ids or a prior quality, so a first round never stops for "no new evidence" by vacuity.
- Decision: a terminal verdict sets the sufficiency repair step to `Stop`. That is the whole of "no continuation": the harness has no next-round description left to apply.
- Decision: an exhausted limit answers with `RETRIEVAL_BUDGET_EXCEEDED` and the serialized terminal verdict as its detail, so the dimension and the calibration marker travel with the refusal. The other terminal reasons are normal results with `stop: true`.
- Decision: an entity or session the projected core does not hold answers `CORPUS_SCOPE_DENIED`. The projected core cannot tell a row the caller may not read from a row that does not exist, and the refusal must not either.
- Decision: a lineage walk with an unseen source past `knob retrieval.lineage_depth` refuses `CORPUS_LINEAGE_TOO_DEEP` instead of returning a silently shortened set.
- Decision: corpus evidence is built in `dispatch` from the mode's own counts; the handler only names the row-level projection (`caller-row-projection`), because the handler owns the projected core.
## Chunk-encoding steps are pure functions with registry knobs (R039.2.2 to R039.2.4)
Decision: window splitting, per-window encoder calls and `mean_chunks` aggregation are pure functions in
`crates/medulla-core-lifecycle/src/compute/chunk_windows.rs`. Window size and overlap are registry knobs
(`retrieval.encode_window_tokens`, `retrieval.encode_window_overlap`), never environment variables or
scheduler fields; the semantic index worker reads them and passes them in. Chunk refusal codes are
`ServerErrorCode` variants so they join the one published refusal registry, routed to `SemanticIndex`.
Dimension mismatch and non-finite components are refused with `ENCODE_DIM_MISMATCH` and `ENCODE_NON_FINITE`
inside the aggregation, so a malformed chunk can never silently reach a document vector.


## R081.100 joint sparse selection

The kernel is plain cyclic coordinate descent on the nonnegative lasso, validated against an exhaustive-support KKT oracle. A caller-supplied query vector is allowed because `Op::Rank` already accepts one; the knobs bound the solver, so no new score authority is added. The mode lives on `SelectionPart` because the dual-score policy fields do not apply to it.
Chunk-encoding wiring decision (R039.2.5 to R039.2.7). The recipe has one executor: `encode` in the query crate, behind the served `EncodeDocument` method. A document vector and its receipt are graph nodes written through the staged graph of the query gateway, the same way a stored query version is, so the document, its generation head and the receipt commit together or not at all and every refusal returns before any write, which keeps the prior generation. The head is keyed by tenant and policy digest, so vectors encoded under two policies never share a ranking, and a search names its policy digest: a digest with no generation under it is refused `ENCODE_POLICY_STALE` before ranking. The generation budget is the registry knob `retrieval.encode_budget_chunks`, not a scheduler field with an environment key. The bound CI encoder is a tiny deterministic hashed bag of token ids with two poison token ids so a served test can fail one chunk.

## Low-storage ANN artifact layering (R040.5.1, R040.5.2, R040.5.5)

Decision: the compact artifact is one container in `medulla-ann` (version byte 2) wrapping the existing vectorless compact HNSW image, per-row SQ8 codes (the IVF-PQ SQ8 encoder, reused) and tombstoned stable ids, with the manifest persisted beside it. Hub pruning reuses the existing bounded `PrunePolicy` transform; the manifest records the policy. The byte ceiling and the pruning switch are `SchedulerConfig` keys (`ann_storage_ceiling_bytes`, `ann_hub_pruning`). No second store, no vector copy of source text.

- R040.5.4 decision: the embedding-provider budgets are `embed.*` registry knobs, not `SchedulerConfig` fields, so one registry owns every tunable; the provider takes an `EmbedLimits` value built from them. A run is one provider wrapper and its call counter; a refused wave has no provider effect.

## R722.5 answer provenance surface (decision)

The pack-source read already builds `connector`, `contract_iri`, `mapping_iri`, `fetch_time_ms` and `provenance` cells per row in `PageBackedSource::fetch_columns`, but the served `UqlResult::Rows` row (`UqlRow`) carries only id and score channels, so no answer row can show them. Decision: surface a source row's text channels (the `texts` of `RowSet`) as a named `provenance` map on `UqlRow`, defaulted empty so existing answers are unchanged; the web and search sources already fill the same channel. The usage counter is the existing `asset_usage` series (R764.3.1) with `ForeignScan` source names added to `query_assets`; freshness age is read at query time from the source watermark (R106.5), never copied onto the node.

## R040.5.1 proof boundary (ROOT-SLICE)

- R040.5.1 is proven by its own L1 test `crates/medulla-ann/src/low_storage.rs::tests::manifest_round_trip_and_sum`. The served `test_selectivity_bound_and_readback` is the proof of the rollup R040.5 and of R040.5.6; the traceability table no longer binds it to R040.5.1.
## R081.101 compressed document state

Decisions. The state key is one length-prefixed string, so the owner table keeps the single `&str` key shape every other owner table uses and no tuple-key support is added. The encoder is a port with no decode or generate method, so "no decoder call" holds by construction and the result reports `decoder_calls: 0`. The engine ships one deterministic encoder (signed hashed bag of tokens, 32 wide, key and value vectors); it is bound by a bool registry knob because knobs are never strings, and a model-backed encoder is a later implementation of the same port. The build job runs at the document commit that already reads the source text (`complete_sql_source_stage`), once per content digest. Query time reads only: a missing state refuses `RETRIEVAL_STATE_STALE` instead of building. The state part rides on the existing `RetrievalRound` method as an optional part, so no new public operation is added.

## R703.3 access check path (decision)
The engine never calls a connector itself, so the read-time access check rides the one
connector port operation-bound sources already use: `ConnectorRowSource` gains `access_check`
(default: cannot answer, which fails closed), and the gateway carries it as op `access_check`.
The connector server comes from the caller's registered `Mcp` source named by the hit's
`source`, resolved through the owner-scoped registry. No second driver path and no new cache.

## R700.5 digest helper (decision)
`medulla-kernel` has no SHA-256 helper; `ArgumentMap::digest` in `medulla-result-types`
hashes the canonical interchange JSON with `sha2`, the crate that already owns the map type.
## Expansion port: kinds and the single HTTP path (R651.3, R651.7)
Decision: the expansion port reuses the one chat-completion path of the NL planner client
(`UreqNlPlanner::complete`), so endpoint, credentials, headers, TLS, timeouts and the
response cap are configured once in the `nl_query` section. `expansion_model` and
`expansion_read_timeout_secs` override only the model and the read timeout. The model
answers a JSON list of strings, so the kind is assigned by the request: a request with term
feedback yields `perspective` items; a plain request yields one `hypothetical` passage first
and `sub_query` items after it. Why: one list shape, no per-item kind field to trust.
## R081.8.1 feedback part decision

`RoundFeedback` lives beside `RoundRequest` in `medulla-result-types`, because it embeds `RetrievalFeedback` (which `medulla-types` cannot see). The two limits with no earlier knob get registry knobs `retrieval.feedback_queries` (default 8) and `retrieval.feedback_terms` (default 32). A limit above its knob is refused `RETRIEVAL_BUDGET_EXCEEDED`, never silently lowered; the part is validated before any row is read.

## R651.4 refusal semantics: required versus best-effort expansions

`Discover` gains `perspectives`, the count of expansions a caller requires. Absent, the plan is best effort: `knob discover.expansions`, a failing provider degrades the plan (R090.4) and a missing provider is `DISCOVER_PLANNER_UNCONFIGURED`. Present, the caller depends on the expansions, so a missing provider is `EXPANSION_PROVIDER_UNCONFIGURED`, a failing provider is `EXPANSION_PROVIDER_FAILED` with its error text, and a count above 8 is `EXPANSION_FANOUT_EXCEEDED`, all before any retrieval. Why: the knob is bounded to 1 to 8, so without a request field the fan-out bound and the port-level codes could never be reached from a served call, and a silent degrade is wrong for a caller that asked for a number. `NlQuery` keeps `NL_PLANNER_UNCONFIGURED` (R058), because that code already names the missing endpoint; it gains the shared 2,048-byte text bound.


## R702.2 threshold comparison per detector

The exposed-constant and prior-knowledge detectors say "at least" in their row text, so a value equal to the threshold breaches. `RiskThresholds::breached` is the one comparison, shared by the refinement loop (`over`) and `RiskReport::check`; single-clue and co-coverage stay "beyond the threshold". The boundary tests sit at exactly the threshold for both detectors.
## R722.8 key pushdown of a bound pack source

Decision: a bound callback's key lookup is offered only when its registration declares `key_filter_pushdown`; the lookup rides a new `ForeignSource::fetch_keys` whose default is the full read, and the optimizer's join always intersects the answer with the local selection (the exact residual). Why: one capability source (the registration), a source that over-claims or ignores keys returns a superset and is still correct. The key batch size is the federation budget's `max_bind_keys`, not a second limit.
## R709.6 the GeoSPARQL hot-path bench is served

The bench lives in `crates/medulla-server/benches/geosparql.rs`, not in `medulla-rdf`, because the row names `Method::Sparql` and only `medulla-server` can stand up the signed request chain (FQ-R707.6). It uses its own p99 harness rather than criterion, so it needs no new dependency: it loads a 1,000 by 1,000 grid of `geo:wktLiteral` points through served SPARQL updates of 10,000 triples, asserts the polygon returns exactly its 100 by 100 cells, and compares the p99 with `latency_p99_ns_max.geosparql_within` (40 ms) and with the stored `latency_p99_ns_baseline.geosparql_within` plus 10 percent when one is recorded.
## R730 falsification gate: measurement, judgement and the freeze decision

The gate has three parts. The bench `benches/unified_vs_contracts.rs` is the measurement: it stands up the single engine of arm A and the two engines of arm B through the served dispatch (the same kit as `benches/decide_budgets.rs`), runs `planner.gate.writers` concurrent writers during the measured queries, and writes a report. Recall is measured against an exact brute-force top-k of the neighbourhood, so equal recall is checked against the same truth for both arms. A write counts as lost when its response was an error or when it is not readable through a served read afterwards.

`scripts/unified_planner_gate.py` is the judgement. Every number it compares comes from the report, and the report carries the `Fixed` knob values the bench read (`planner.gate.*`), so the script holds no threshold of its own.

The freeze decision is a `PlannerGateRun` node written through the served engine, one node per run, the latest one holding the state. The scope of the planner is the explicit state machine `PlannerScopeMachine` (`clear`, `frozen`; events `gate_failed`, `gate_passed`), described in `state-machines-v1.ttl`. `landing_refusal` is the check a landing gate calls to refuse a new R720 or R721 operator while the state is `frozen`. Why a graph node and not a file: the decision is a fact of the program that other gates read, and a committed generated artifact is not allowed. The R732 gate rerun against a new champion calls the same `record`.
## R738.16 and R738.17: state machine design calls

TraceOutcomeMachine: a `TraceOutcome` is written once, at the end of a trace, so the four
persisted statuses are all terminal. The machine needs an initial state to be a machine, so
`Pending` is the draft state: it has no wire text (`#[serde(skip)]`), a stored or decoded
record is never `Pending`, and the protocol schema is unchanged. `TraceOutcome::conclude` is
the one writer after construction.

UqlMachine: the census flagged `UqlStageReport.stage` by its name, but the field held the
rendered UQL clause, which is text and not a lifecycle. The text moves to `clause`. The real
lifecycle of a stage report is Planned (EXPLAIN estimate) to Measured (PROFILE attaches rows
and time), so `stage` becomes `UqlStage` and `rows` and `micros` are written only by
`UqlStageReport::measured`. This changes the wire shape of `UqlStageReport` (field `clause`,
enum `stage`); `medulla/generated/models.py` is edited in the same commit and the wire vector
needs a refresh (WIRE-REGEN).
## R721.2 modality fold, registration and store authority

`fold_modality` lives in `medulla-exec` and takes the modality's storage kind, because `medulla-plan` depends on `medulla-exec` and `medulla-exec` cannot name `PlanModality`; the one production caller is the SPARQL source (`sparql_source`), which folds its node bindings. It refuses a value whose storage kind is not the modality's, so one modality contributes only its own rows. Registration into `ModalityRegistry` happens once from `compose_server_state` (feature `plan-modalities`, part of `full`), with each of the seven value types `ConformanceTestable`. The store map is `modality_authority`, checked at boot by `verify_modality_authority` (an inconsistent map refuses to boot): graph, RDF and vector are authoritative in the graph shards (RDF statements are graph facts; the vector modality is the embedding projection the committed stream feeds); SQL, time series, key-value and blob each own one registered, non-retired store, and no two modalities share one.

## R739 census closure (w1-federated-query-4-9ff2f5)

- R739.1: the shard monitor machine moved to `medulla-decision-types` (`statistical::shard_monitor::SHARD_MONITOR_MACHINE`, edges S01-S03) so the ontology test reads the same table; `ShardMonitor::transition` is the only writer of `state` and refuses with the shared `TransitionRefused`. Vector refusals (width, non-finite) stay a separate typed variant (`ShardMonitorFailure::Vector`) because they are input rejections, not edges.
- R739.2: `SourceQueryStage` renamed `SourceQueryStep`, field `failed_step`.
- R739.3: decision: the `UqlProofStep` field is named `clause`, not `kind`, because the value is the canonical UQL clause text the step proves, not a variant tag. The Python mirror in `medulla/generated/models.py` was edited by hand (WIRE-REGEN).
- Rebatched to continue: R721.3 (no UQL syntax names a modality yet; the parser cannot see the encoder registry), R721.4, R736.2, R737.
## R039.1.1, R040.1.1, R040.1.2, R040.2.1: model rows built first

- `EmbeddingSpaceRef` carries `modalities` (empty for a single-modality space, serialized only when present). `with_modalities` binds all four modalities once each to a named encoder and folds the bindings into the digest; a space with no bindings keeps its existing digest and wire shape. A malformed multimodal space reports `EMBEDDING_SPACE_INVALID` in its message; the registered wire code belongs to the R039.1.4 refusal row.
- `RetrievalConstraints` lists are `BoundedVec` with named bounds (`MAX_RETRIEVAL_PREDICATES`, `MAX_PREDICATE_VALUES`); an unknown operator or quantifier fails at decode, so no later stage can weaken it.
- `compile_constraints` evaluates entity predicates with the engine's row-predicate logic (`pred_eval`), so a missing or differently typed property never satisfies a predicate, and follows edges with the traversal edge filter, so a constraint sees the same edges `Expand` does. The set is bound to the declared graph revision; refusing a stale revision belongs to R040.1.4.
- Topic backends share one weighing function (clipped cosine, normalized, cut by `TopicRankingPolicy`), so the fixture and the stored-centroid backend cannot disagree. The policy has no built-in default; the caller supplies both bounds from its resolved settings.


## R078.4 and R078.5: refusal point and trace shape

An unverified scope is refused where the scope is injected: `inject_scope` returns the typed `Unverified` error and the served `Uql` handler maps it to `PLAN_SCOPE_UNVERIFIED` before any leg binds or read runs. Any other scope that cannot bind is `PLAN_SCOPE_INVALID`. Both codes are registered server codes and routed to `Uql`. The scope evidence rides on the existing `Explain` and `Profile` results as `plan_scope_tenant` and `plan_scope_predicates` (one text per predicate of the closed set), so there is one trace shape and no second report type. A DAG program carries one linear scope and reports none per node.

## R078.6: the scope is the vector leaf's allow set
Decision: the executor's allow set is the scoped view itself. The read chokepoint (MEDULLA-IDENTITY-R610.3) already narrows the snapshot to the verified tenant's accessible graphs, so graph and edge leaves, which read only that view, are scoped by construction; re-deriving tenant placement in the executor would be a second access-check path. The vector leaf is different: the semantic store spans the whole graph, every tenant's embeddings included, and a ranking input can arrive from a maintained index outside the view. `run_unified_with` binds `Plan::scope` onto `PlanCtx::plan_scope`, and `vector_rank::constrained` (the one ranking filter, R040.1.3) drops every candidate the scope does not admit before `ranked` scores, so a denied row never competes on score. An unverified scope reaching the executor is refused `PLAN_SCOPE_UNVERIFIED`. The served adapter rewrite (`adapt_plan`) keeps the plan's scope and constraints instead of rebuilding a bare plan.

## Constraints reach every ranking leg through one filter (R040.1.3)
The request's `Plan` carries `constraints` (default none). `run_unified_with` compiles them over the caller's authorized snapshot once and binds the eligible set on `PlanCtx`; `vector_rank::constrained` is the one filter, called by the vector rank (fused rank-then-limit and whole-order alike), the server-side-embedded rank and the text rank leg, so no ranking path has its own. Because the filter sits in the ranking leaves, the optimizer cannot move a constraint after a rank. A plan with no ranking step reads no constraint (they bound what ranking may rank).

## Column advice receipt (R077.6.5)
Decision: the receipt is the field `ColumnVectorAdvice.receipt: AdviceReceipt` on each advice row, not a second relation and not a second return value of `rank_columns`. Why: the row already holds the per-column count, the window and the schema revision, so the receipt adds only the share denominator, the policy revision and the three score terms, and the score is computed as the sum of those terms; row and receipt cannot disagree. The policy revision is `sql_advice/v1` followed by every weight and floor, so a changed knob is a changed revision without a stored counter.

## Column NEAREST binding resolution and order (R077.5)
Decision: a SQL column has one binding, whose id is `binding:{table}.{column}`, enforced at `AdmitBinding`. Why: a semantic owner is opened per `(tenant, binding)` and no index maps a column to its bindings; a canonical id resolves the binding with one open and no scan of owners. A second binding of the same column would be a second embedding space for one column; a model change is `RefreshBinding`.

Decision: the probe narrows the projection to the hit rows, and a per-statement scalar UDF `nearest(col, text)` returns each row's hit distance, keyed by the row's current column text. Why: the SQL executor then runs the unchanged statement, so `ORDER BY NEAREST(...)` sorts nearest first and `WHERE`, `OFFSET` and `LIMIT` keep their meaning, with no rewrite of the select list. Equal texts embed to equal vectors, so a text key is exact; the smaller distance wins only if stale vectors differ.

## Column advice settings and counters (R077.6.2 to R077.6.4)

Decision: every tunable of the advice is a registry knob in `knob_config.rs` (`sql_advice.window_hours`, `.min_samples`, `.w_demand`, `.w_length`, `.w_distinct`, `.length_norm`, `.max_columns`, `.max_rows`, `.stats_sample_rows`), never a `SchedulerConfig` field. Why: one tunable mechanism. The table-store crate cannot see the registry, so the caller passes resolved values (`AdvicePolicy`, `UsageBounds`).

Decision: the text-search counters are process-local statistics on the tenant's cached `TableStore` handle (`Arc<ColumnUsageCounters>`, shared by every clone), bounded by `sql_advice.max_columns`. Why: the advice is a ranking over recent traffic, not a fact a reader must find after a restart; a restart opens a new window and advice reports `insufficient_observations` until it fills. Each tenant has its own handle, so counters are keyed by tenant and never shared.

Decision: refusals scope to the question. A read that pins one column on `information_schema.vector_advice` is admitted for that column (type, schema revision); a listing never refuses on account of another column. Advice checks no embedding model, because no engine fact names an approved encoder before a binding exists; binding admission (R077.2) owns model checks. The retired `recommend_vectorization` (R077.4) is deleted; `is_embeddable` is the one type test.

LAYOUT-REGEN: not needed (no stored layout changed). WIRE-REGEN: not needed (no wire type changed).

## Shortfall answer and constraint refusals (R039, R040.1.4)
Decision: a rank-then-limit step records its `Shortfall` on the `RowSet` (`limit` keeps it, a step that rebuilds rows starts without one), and a `UnifiedQuery` whose plan sets `report_shortfall` is answered as `UnifiedQueryShortfall` (`RankedRows`), the same way `code_map` selects its own answer. Why: the row list answer of `UnifiedQuery` stays one shape for every existing caller, and no second method or untyped JSON is added. The flag is read only by the served handler; its answer is not cached.

Decision: `k` above the plan's result-row budget is capped and reported as `budget_exhausted`; the walk's widening rounds do not produce a shortfall because the exact top-up (EH-564) always follows them. `missing_embedding` is reported when any eligible candidate holds no embedding, else `eligible_exhausted`. The replenish loop is a bounded pure computation with a closed outcome, not a persisted lifecycle, so it carries no state machine. The rounds and first oversample are the registry knobs `retrieval.replenish_max_rounds` and `retrieval.oversample_factor`; the executor receives them as `ReplenishPolicy` on `PlanCtx` because the executor crate cannot read the registry.

Decision: the revision a constraint is checked against is the graph's version when the served indexes are opened (`ServedIndexes.graph_revision`). Revision `0` is no pin, because a client has no read of the current revision to pin to. Any other pin must match exactly: an older pin is stale, and a pin with no revision bound (a plan run outside a served read) is `CONSTRAINT_UNEVALUABLE`.

WIRE-REGEN needed: `Plan.report_shortfall`, the `UnifiedQueryShortfall` result and `RankedRows`/`Shortfall` (models.py edited by hand). LAYOUT-REGEN: not needed.

## Decision: the query encoder registry lives beside the encoder trait (R039.1.3)

`ModalityEncoderRegistry` is in `medulla-exec` (`exec/embed_registry.rs`), next to
`TextEmbedder`, not in `medulla-plan`: the served query handler reaches the planner
crate only under optional features, and the encoder binding must exist on every
served query path. Entries are encoder ids pinned to one space identity tuple; a
multimodal space names its encoders by id, so the lookup is by id and the tuple
must match. The engine registers the built-in deterministic `builtin:hash` encoder;
no entry calls an external service. The registry only binds query text today;
the other modality bindings are recorded on the space and compared by R039.1.2.
`EMBEDDING_SPACE_INCOMPATIBLE` (R039.1.2) is checked at rank time against the
store's declared space, so even an encoder bound some other way cannot rank
vectors of another space. No served method declares a space yet; the served test
declares it as a fixture step on the resident store.
## Constraint evidence (R040.1.5)
Decision: the constraint trace is computed by `compile_constraints` together with the eligible set and stored in the `ConstraintSet`, because that set is the one binding every ranking step (vector, text, fused branches, replenishment rounds) filters by; reporting it from the set makes "identical across replenishment and fusion" true by construction rather than by comparison. No `RetrievalReceipt` existed, so it is new, with the constraint trace as its first field, and it rides on the existing ranked answer (`RankedRows.receipt`, a plan with `report_shortfall`) instead of a second answer type. `predicate_id` is the predicate's list and position (`entity:<i>`, `relationship:<i>`); `outcome` counts the caller's authorized nodes the predicate held for and excluded, each predicate evaluated on its own so the counts do not depend on order. The digest is SHA-256 over the JSON encoding of the declared constraints. WIRE-REGEN needed: `RankedRows.receipt`, `RetrievalReceipt`, `TraceConstraint`, `PredicateTrace`, `PredicateOutcome` (models.py edited by hand).
- Topic fusion wiring (R040.2.2, R040.2.3): the request carries `Plan.topic` (backend kind plus topic query vector), beside `Plan.scope`, so no `Method::UnifiedQuery` literal changes. `execute` strips the plan's final `Limit`, fuses the whole ranking, then truncates, so the topic score can change which rows survive the limit. The dense score of a row is the score its ranking carried; a row with no stored embedding is refused `TOPIC_SPACE_MISMATCH` instead of being ranked without its topic contribution. A store with a declared embedding space answers in it; a legacy raw store declares none, so its topics live in the space its vector width defines. The topic weight and the policy bounds are registry knobs the served planner resolves; `medulla-exec` takes them as values (the registry stays in `medulla-server-api`). `TOPIC_SPACE_MISMATCH` and `TOPIC_WEIGHT_INVALID` are registered with the function that raises them; the other two R040.2.4 codes and the corpus-staleness and space-tuple checks belong to that row.

## R040.2.5: the topic receipt and where its numbers come from

`fuse_topic_dense_scored` (`crates/medulla-exec-incremental/src/exec/topic.rs`) is the one scorer; `fuse_topic_dense` is its projection to `(id, score)`. It keeps each row's min-max normalized dense part and its weighted centroid similarity, so the receipt reports exactly the numbers the score was computed from and a caller recomputes `score = (1 - weight) * dense + weight * topic` from the receipt alone. The plan-level fusion step in `execute` attaches the `TopicReceipt` to the final `RowSet` after the limit cut, so `component_scores` lists exactly the returned rows in result order; `execute_ranked` carries it into `RetrievalReceipt.topic` beside the constraint trace. `backend_revision` is the revision of the stored-centroid scoring contract (`STORED_CENTROID_BACKEND_REVISION`), raised when the weighing rule changes; `centroid_generation` is the corpus revision the centroids describe; `source_vector_generation` is the store's embedded-through version the candidate vectors were read at. `RetrievalReceipt` loses `Eq` because the receipt carries scores. WIRE-REGEN needed (`RetrievalReceipt.topic` and the `Topic*` receipt types; models.py edited by hand). LAYOUT-REGEN: not needed.

Topic backend interchange (R040.2.6): the second backend is the fixture promoted to a production backend, `in_memory`: the request declares its centroids in `TopicFusion.centroids` (bounded by the registry knob `retrieval.topic_max_declared`, refused `TOPIC_BACKEND_UNAVAILABLE` when absent, duplicated, non-finite or over the bound; a `stored_centroid` plan that declares centroids is refused the same way). The backend is selected by the plan field that already selects the stored backend, never by a test-only hook. Both backends share `weigh`, so the served journey selects each backend through `UnifiedQuery` over one corpus with identical centroids and compares every row and receipt component score; the L1 `two_backends_one_result_contract` runs the same comparison without the wire. Cross-tenant: a second tenant fusing topics on the same graph name sees none of the first tenant's stored centroids.
## R053.701 job-form submission: where the served path lives

A `Trino` or `Spark` job-form submission is served on the existing host-driven foreign-read lifecycle, not a new method: `ForeignReadOpen` gains an optional `submission`, and the open result returns the fence fields. The approved registration has no preset or snapshot catalog, so the server derives both from what the admission already pins: the one offered preset is the registration's approved operation, and the one known snapshot is the admitted pack digest (the host can choose neither). The submission id is `SubmissionId::derive` only. An identical resubmission by the same owner and effective actor resumes the live execution (one run); the lookup is keyed by owner scope, so another owner or tenant never resumes it. The shared snapshot check moved from `federation_trino.rs` to `federation_spark.rs`, because the trino module sits behind the `federation-sql` feature and the served handler needs it with plain `federation`. WIRE-REGEN needed (open request and result gain `submission`); `medulla/generated/models.py` is edited by hand in the same commit.
## R081.8.4 to R081.8.100: refusal order, feedback premise and strategy binding

The stop rule's limits hook (round, then budget) reads only the round, the usage and the limits, so `run_round` evaluates it before the plan runs; a spent continuation returns its terminal verdict and reads no row. Document and evidence ids are validated against the rows the round returned, which cannot be known earlier; the feedback shape, revisions, limits and the critique's model revision are refused before any row is read, and the expansion provider is reached only after every check passes. A critique made against another model revision is `RETRIEVAL_FEEDBACK_INVALID`. The feedback premise is built where the outcome is built and rides beside the stop premise; its `cost` is the usage the stop part reported, since medulla runs no model. A reused strategy rides in `RoundFeedback.strategy`; the target's corpus and model revisions are the round's own, so a request cannot name a looser binding. The retrieval-strategy refusal is `RETRIEVAL_STRATEGY_UNVERIFIED`, registered in `RetrievalErrorCode` and the `RetrievalRound` error routing, and `RETRIEVAL_FEEDBACK_INVALID` is registered there too. The receipt threshold floor is the registry knob `retrieval.transfer_min_threshold`. Wire models are not mirrored in `medulla/generated/models.py` for the retrieval round, so no hand edit applies; WIRE-REGEN: wire vectors refresh at the gate.

**R089.3 policy node.** `quality_policy_ref` names a `RetrievalQualityPolicy` node read from the caller's row-projected core. Its `min_composite_quality` and `min_population_ratio` (each in [0, 1]) replace the registry knobs for that call and its `revision` is the verdict's `policy_revision`; with no reference the revision is `default`. A reference to no visible node of that type, or a policy with a missing or out-of-range property, refuses `INVALID_ARGUMENT`. There is no policy cache.

**R091.1 plan-evolution store.** `ObservationStore` sits in the leaf crate `medulla-federation`, keyed by (tenant, shape digest). The crate cannot see the knob registry, so the composition root passes `federation.observations_per_shape` and `federation.shapes_per_tenant` in as `StoreLimits`. Eviction uses a per-tenant logical clock, so it is deterministic.
## R608.3 where CausalVerify is served

`Method::CausalVerify` is served by the query family beside `CausalEstimate` and `CausalCounterfactual`, not by the RDF handlers. It is a pure read of a request-carried structural model, the same shape those two already build into a `CausalGraph`, and the causal kernel is already a feature of `medulla-h-query` (`epistemic-causal`). Serving it from `medulla-h-sparql` would add a second path to the same kernel plus a new crate dependency and feature chain. The scope is `reasoning:run`, as the row names, and the read class is the epistemic-causal pure-compute reason. The fit limit is read from `reasoning_knobs().causal_nrmse_max` at request time. `CAUSAL_OBSERVATIONS_INSUFFICIENT` and `CAUSAL_MODEL_INVALID` are registered with the method (the first row that needs a refusal registers it) and routed by the `CausalVerify` method prefix. The Python `RuleReasonResponse` model gains the R608.1 fields (`complete`, `steps`, `rules_fired`, `bound_code`), which the served RunRules reply already carried. WIRE-REGEN needed: the query wire vectors gain `CausalVerify`.
## R083.2 and R085.4: arbitration support rule and the certified SQL audit

Arbitration classifies support first. A candidate with no claims has nothing backing it and is `unsupported`; any missing or invalid citation makes it `unsupported` even when another citation is outside the snapshot; otherwise a citation outside the snapshot makes it `unknown`; only an all-valid, non-empty claim set is `supported`. The span verifier is a trait so the served wiring (R083.3) implements it over `VerifySpan` of R144.1 on the request snapshot. A gap exactly equal to the margin abstains. `retrieval.arbitration_margin` is registered with R083.2.

The read-only SQL audit is one function. Both the federated SQL source and the approved source query call `audit_read_only_sql`; only approved queries use the closed function allowlist and refuse table-valued functions. Only Postgres and MySQL are certified dialects, because those are the two the visitor and the database read-only transaction are proven for; the other declared dialects refuse `unsupported_dialect` until a visitor is proven for them. The descriptor's `read_only_transaction` flag is not a Medulla record field: Medulla binds `ReadSql` as the only allowed operation and cannot enforce the driver transaction. LAYOUT-REGEN and WIRE-REGEN are not needed.

## R083.3: the arbitration part verifies citations on the round's snapshot

The arbitration part is the last block of `run_round`. The span verifier reads the cited document's `text` property through the round's bound view, so a document the caller cannot read is outside the snapshot and its citation classifies `unknown`, the same way a missing document does; it never confirms that another tenant's document exists. A span checks with the shared `verify_span` of the indexless-retrieval family (character boundaries plus SHA-256 of the slice), so there is one span check in the engine. The prior must be grounded `parametric` and the retrieved candidate `retrieved`; a part that swaps them refuses `RETRIEVAL_CONTRACT_INVALID`. The verdict's `graph_snapshot_revision` is the round's `corpus_revision`. The margin is the registry knob `retrieval.arbitration_margin`, read in the handler.

## R083.4: an abstaining verdict is a refusal that carries both candidates

`handle_retrieval_round` answers an abstaining verdict with the registered code `ARBITRATION_ABSTAIN` and no result (decision FQ-R083.4-ABSTAIN-IS-A-REFUSAL). The refusal detail is the JSON of `ArbitrationAbstention` (`medulla-result-types`): the verdict with both candidates and their computed support, and the round's premises, so the `retrieval.arbitration` premise of R083.5 rides in the refusal body. The detail follows the same precedent as the `RETRIEVAL_BUDGET_EXCEEDED` terminal verdict in the same handler, because `Response` has one string detail and no typed error body. Both codes are registered for `RetrievalRound` in `error_routing.rs`; there is no per-family `REFUSALS` table for the retrieval family, the routing table is the registry. A candidate with no `grounding` fails the request decode: `ArbitrationPart` decodes both candidates through `candidate_from_wire`, which runs `Candidate::from_value`, so the message leads with `CANDIDATE_GROUNDING_REQUIRED`. The decode step runs before a typed request exists, so the served test for it is the L1 decode test and the served L3 test covers the abstain refusal. The R083.3 tests that drove the abstain case now expect this refusal. LAYOUT-REGEN and WIRE-REGEN are not needed: the abstention body is a refusal detail, not a new method field.

## R081.8 and R083.3: foreign-graph proofs use the door shape

A deployment admits one tenant, so a served call for another graph is refused at the door. The retrieval-round served tests assert that refusal (no write lands, no verdict returns) instead of seeding a second tenant's graph through the one-tenant harness. The two-tenants-in-one-store isolation case lives in `crates/medulla-server-served-handler-tests/src/split_tests/medulla_h_query_retrieval_round_two_tenant_tests.rs` (decision TENANT-SCOPE-TEST-SHAPE). It stands up one store holding both tenants' documents (each placed in its tenant's graph by `_tenant`), dispatches each tenant's verified context through `dispatch_verified_request`, and asserts that each tenant's feedback and arbitration read only its own documents, that a citation of the other tenant's document is `unknown` and abstains, and that a round leaves the store version unchanged. The door case (a foreign-tenant carrier refused `AUTH_TENANT_MISMATCH`, owner answer unchanged) sits in the same tests.
## R722.10: the foreign-read lifecycle machine (decision)

- One explicit machine, `ForeignReadMachine`, replaces the session's `state` enum plus `consumed` flag. Phases: `open`, `complete`, `consumed`, `aborted`, `expired`; the three last are terminal, so a read has exactly one terminal outcome. Consumption is a transition (`Complete` to `Consumed`), so a second bind is refused `FOREIGN_READ_REPLAY` by the machine rather than by a flag.
- Expiry is a transition too (`DeadlineElapsed` from `open` or `complete`), applied the first time a lifecycle call or a bound read sees the deadline passed; it refuses with `FOREIGN_READ_EXPIRED` (previously the generic engine deadline code). The reaper still frees expired handles at the next open.
- `FOREIGN_READ_SOURCE_IDENTITY_STALE` means the durable approval the read pinned has moved: a later page or completion first re-reads the durable approval, and a head conflict, changed contract body or withdrawn registration is reported as a stale identity. Comparing the identity derived from the session's own receipt (the earlier check) could never differ, so it was removed.
- The rollup R722 root test reuses the contract-kind journey with a native fact seeded and the text `MATCH (:Label) FOREIGN SCAN 'items' JOIN`; the journey's before/after store audit is the zero-copy proof.

## R722.2 proof host and the R722.3/R722.9 split
The R722.2 proof is served: it imports a pack, approves the source, and reads it through `ForeignReadOpen` and `UnifiedQuery`. `medulla-plan` cannot reach the served import, so the test lives in `crates/medulla-h-admin-tests/src/connector_pack_served/pack_source.rs` (rule FQ-R707.6: move the test up to a crate that can host it, never down a level). R722.3 needs only the registry precedence of a verified bound driver, while R722.9 (payload-authority refusal at the bind) depends on R722.3. That precedence is its own row, R722.9.1, so R722.3 depends on R722.2 and R722.9.1 and the dependency cycle is gone.
## R072.2 source plan: where the planner is reached

`UnifiedQuery` has no other place that knows the classes of a question, so the request gains one optional field, `source_plan` (`SourcePlanRequest`), the way `code_map` selects a different answer encoding (`UnifiedQueryCodeMap`). The answer is a typed `SourcePlan` (`UnifiedQuerySourcePlan`): `scans` (one `PlannedScan` per covered class, with the winner, mapping, mode and premises), `skipped` (the resolver's own `CoverageVerdict` values for every class that plans no scan) and the resolver's `audit`. Reusing the verdict type keeps one reason vocabulary and no second selection rule. `SourceCoverage` and the planner call one function, `source_coverage::resolve`, so the refusals (`SOURCE_COVERAGE_*`) and the owner-scoped connection check are shared. A request carrying `source_plan` has an empty plan and no foreign executions; it is refused otherwise. The planner is a pure function in `medulla-federation` (`federation_opt/source_plan.rs`), which now depends on `medulla-identity-types` for the verdict types.
## NL schema linking and dialect choice (MEDULLA-FEDERATED-QUERY-R058.4.2)
- Linking lives on `SchemaContext::link_schema`, scored by the one request tokenizer (`question_tokens`); `choose_dialect` takes the dialects that have a planner as an argument. `PLANNER_DIALECTS` lists UQL, `sql` and `sparql`; the handler offers the subset whose planner is configured, so `auto` chooses among those and an explicit dialect with no configured planner, and `cypher`, refuses `NL_PLANNER_UNCONFIGURED`. One selection rule, no second scorer.
- Inline foreign adapters (R058.4.9): natural-language grounding always refuses them; only registered named sources ground.

## Certified definitions in the NL loop (MEDULLA-FEDERATED-QUERY-R058.6)
- A certified term is a `:GlossaryTerm` node with `status` `certified`, a `version` and a `lineage` list of stored names; it is read off the caller's own row-level-filtered snapshot, so a caller never sees or is bound by a term it cannot read. No second definitions store.
- The check is one more step kind of `plan_grounded_certified`: same budget, same typed feedback, same `NlPlanStep` trail. A used term is one the question names; the candidate honours it when it references the whole lineage. When the budget ends on a mismatch the request refuses `NL_DEFINITION_CONFLICT`, never `NL_QUERY_STEPS_EXHAUSTED`.
- The terms used are disclosed on `NlQueryExplainResult.certified_terms`; plain `NlQuery` answers bare rows. WIRE-REGEN: wire vector refresh needed at the gate (models.py edited by hand).

## Certified correction (MEDULLA-FEDERATED-QUERY-R058.7)
- `NlQueryCorrect` is a gateway-routed write (`Route::NlCorrection`), like the other record doors: the router refuses a caller without `query:nl:certify` with `NL_CORRECTION_UNAUTHORIZED` before the graph door, and the door commits one `NlCorrection` node as an `AddNode` upsert, so the record is durable and replicated (DE-R174.9.8). The certifier is the verified caller; the time is the engine's authoritative clock.
- The record validator lives with the door in `medulla-h-graph` because the engine core cannot depend on the planner crate; the planner crate holds only the read side (`nl_corrections`, `matching_corrections`, `corrections_hint`) over the caller's own row-level-filtered snapshot. The one UQL length bound is `NL_UQL_MAX_CHARS`, shared with `NlQueryBudget`.
- A question matches a recorded correction when both have the same set of words (the one request tokenizer, `question_terms`); no similarity threshold, so no tunable. A correction is its own node type and never rewrites a `:GlossaryTerm`.
- WIRE-REGEN: wire vector refresh needed at the gate (`NlQueryCorrect` added; models.py edited by hand).

## Evidence of an NL plan (MEDULLA-FEDERATED-QUERY-R058.4.5)
- The disclosure rides the disclosed answer `NlQueryExplainResult` (steps, schema-context digest, planner id, planner revision); plain `NlQuery` keeps answering bare rows, as for the certified terms (R058.6). The digest is `SchemaContext::compute_digest` of the context the planner was given, recomputed at the response so it covers the source catalogs and foreign sources declared after construction.
- Planner identity is part of the `NlPlanner` port (`id`, `revision`), required of every planner; the HTTP planner's id is `openai-compatible:<model>` and its revision a framed digest of its system prompt and extra body, so it changes exactly when what it asks the model changes.
- WIRE-REGEN: wire vector refresh needed at the gate (`NlQueryExplainResult` gained four fields; models.py edited by hand).

## NL schema read, once per request (MEDULLA-FEDERATED-QUERY-R058.4.3)
- `SchemaContext::from_graph_schema` is the one constructor of the planning context: the view's labels and keys, the composed ontology properties and the caller's SQL catalog tables. `run_nl_query` reads the catalog once (`visible_catalog_columns`, the same `selectable_tables` authority as `Method::Sql`) and every correction step reads the resulting context; a graph change during a request is therefore not seen until the next request.
- A deployment with no persistence directory has no SQL catalog and a request with no verified carrier sees no tables; neither is an error. A failing catalog read refuses with the SQL-surface classification, never an empty list.

## NL to SQL and SPARQL planners (MEDULLA-FEDERATED-QUERY-R058.4.10, R058.4.11)

- The SQL text is parsed once by `select_names` in the SQL front-end crate, on the parser `classify` uses. It accepts exactly one read statement; DDL, DML, `COPY`, multi-statement text, `SELECT INTO` and data-modifying CTEs are `NL_MUTATION_REFUSED`. A syntax error is typed feedback inside the loop. Tables and columns are checked against the caller's catalog as the `SchemaContext` holds it. Output aliases and CTE or derived-table aliases are not catalog names. A CTE or derived table with a column-alias list renames columns, so the column check is skipped for that statement and the table check stays.
- The SPARQL text is parsed once by `query_shape` in the RDF crate, on the parser the served SPARQL path uses. Only the four read forms are accepted; a text that parses as an update is `NL_MUTATION_REFUSED`. Predicates are matched to the composed ontology properties by local name, the form `SchemaContext.properties` holds. `rdf:type` is always allowed because it expresses a class and belongs to no ontology. A graph pattern whose predicates cannot be listed returns to the planner as feedback.
- One loop (`run_text_loop`) serves both dialects, with the same budget check, mutation rule, typed feedback and `NL_QUERY_STEPS_EXHAUSTED` as the UQL loop. Step records carry the dialect `sql` or `sparql`.
- A SQL or SPARQL answer has the row shape of its own method, so `NlQuery` answers with the `Method::Sql` or `Method::Sparql` response, produced by the same handler under the caller's authority. `NlQueryExplain` discloses UQL and its `[id, score]` rows, so it plans in UQL only; the steps and planner identity of a text dialect are not disclosed through it.
- Planners are resolved like the UQL planner: injected (`set_sql_nl_planner`, `set_sparql_nl_planner`) or the configured chat-completions client of the hosted model, which implements all three ports with its own system prompt. `auto` chooses among the dialects whose planner is configured. The UQL planner stays required, because it also rewrites follow-up questions.
- The cross-tenant proof is a served test with both tenants holding rows in one store (`crates/medulla-server-served-tests`, `nl_sparql_returns_only_the_callers_tenant_rows`): each tenant imports a connector pack, the projection writes its surface nodes into the tenant's pack graph, and each tenant's `NlQuery` of dialect `sparql` returns only its own nodes and the same rows a direct `Method::Sparql` of that tenant returns. A request signed for another tenant being refused at admission is a separate, weaker case and is not the proof. Catalog and ontology visibility of the caller is the authority the SQL and SPARQL handlers apply.
A deployment admits exactly one tenant: `validate_deployment_binding` (`crates/medulla-server-auth/src/auth/claims.rs`) refuses a request context whose tenant is not `MEDULLA_TENANT` with `AUTH_TENANT_MISMATCH` before any handler runs. Two tenants therefore never hold data in one served store, and the cross-tenant negative these hot-path rows name is the refusal of a request signed for another tenant, followed by the owning tenant's unchanged answer. The tests assert both.

## Decision: A multimodal space is declared through a served graph write

**Decision.** `MEDULLA-FEDERATED-QUERY-R039.1.7` adds the served `DeclareEmbeddingSpace` write. R039.1.4 and R039.1.5 are proved by served Python tests, and before this row the only way to give a graph a multimodal space was an in-process fixture call on the semantic store. The declaration rides the same graph mutation commit as `AddEmbedding` and rewrites the graph's semantic store row in that transaction, so it is durable and replayable; it reuses `SemanticStore::declare_space` and its width rule rather than a second validator.

**Rationale.** A space that only a fixture can set is not a served capability; a graph write on the existing commit path is the simplest durable form and needs no new store.

## Decision: multimodal refusal, budget and receipt (R039.1.4, R039.1.5, R039.1.7)

- **Incompatible versus unavailable.** A space whose text binding names no registered encoder refuses `QUERY_ENCODER_UNAVAILABLE`. A binding that names a registered encoder pinned to another identity would embed the query in another space; that pair is refused `EMBEDDING_SPACE_INCOMPATIBLE` by the one comparison rule `pair_allowed`, before anything is ranked. Before this, both cases read as unavailable and the incompatible refusal had no served trigger.
- **Text-embedded top-k.** `RankEmbed` followed by `Limit k` runs as the same top-`k` step as a literal-vector `Rank`, so a text query reports the same typed shortfall.
- **Authorized missing count.** `Shortfall.missing_embeddings` is counted over the candidates the step may rank (after the hard constraints), so hidden rows never change it. It serializes only when non-zero, so existing shortfall answers are unchanged.
- **Row budget.** The result-row budget behind `budget_exhausted` is the registry knob `retrieval.max_result_rows`; served plans had used a compiled-in default.
- **Receipt.** `RetrievalReceipt.modality` nests the multimodal evidence. A `RecordingEncoder` wraps the registry encoder for one request and records each successful call once; `execute_ranked` reads it. `Modality` moved to `medulla-types` (the receipt's crate), since `medulla-index-types` depends on `medulla-types`.
- **Declaration.** `DeclareEmbeddingSpace` refuses on the live store first (`SemanticStore::check_space_declaration`, the same rule `declare_space` applies), so a refusal never reaches the durable commit; the row writer applies the rule again in the commit's transaction.
- WIRE-REGEN needed: the new `DeclareEmbeddingSpace` method, `Shortfall.missing_embeddings` and `RetrievalReceipt.modality` change the wire contract (`models.py` edited by hand; wire vectors to refresh).

## Decision: query encoders come from the model-binding configuration; pinned files load from a configured directory (R039.1.3, R039.1.6)

**Decision.** The engine's query encoders are registered at startup from one source, the model-binding configuration that already names the text embedder: the unprefixed `MEDULLA_EMBEDDING_*` variables bind text, `MEDULLA_EMBEDDING_<IMAGE|AUDIO|VIDEO>_*` bind the other modalities (same four keys, no hash fallback), and `MEDULLA_EMBEDDING_ENCODER_DIR`, when set, names a directory of pinned encoder files read once by `ModalityEncoderRegistry::load_dir` before any request is served. The file shape (`format`, `id`, `modality`, `space`, `tokens`) and every refusal are stated in R039.1.6. The checked-in test encoders and an operator's production entries use the same shape and loader. An unbound modality is not registered, and a query whose space binds it refuses `QUERY_ENCODER_UNAVAILABLE`.

**Why.** One configuration source for every encoder keeps a deployment's model choice in one place, and a bad value fails the boot instead of a later query. A query reaches an encoder as text (the text, or the reference an image, audio or video query carries), so every encoder, remote or pinned, is a `TextEmbedder`; no per-modality operator or wire field is added. The earlier idea of a data-directory location and an `Op::RankEmbed.modality` field is withdrawn: the modality of a query is the `ModalityPair` the request already carries.
## Decision: where pack glossary terms and their conflicts are recorded (R058.9)

Certified planning reads `:GlossaryTerm` nodes from the graph a question runs
against. Each pack projects into its own pack graph, so two sources never meet
there. The cross-source home is the shared `__commons__` graph: projection
writes each source's definition there as a `GlossaryTerm` node keyed by tenant,
connector and normalized name, and reconciles it against the same tenant's
other sources. The write is one `BatchUpdate` through the served dispatch under
the importer's verified claims, so it is durable, owner-stamped and
tenant-scoped like any other write. Definitions are reported, never merged; a
conflict already recorded keeps its state so a certifier's resolution is not
reopened by a later projection. A failed write fails the projection rather
than leaving terms silently unreconciled.
## R702.3: where the served synthesis reads its evidence

- **One read chokepoint, then a bounded walk.** `handle_synthesize` reads the row-level-security snapshot the other served reads use and narrows it with `ReadScope::narrow` before it looks at any node. The evidence is the neighbourhood of the answer node within `search_task.evidence_hops`, capped by `search_task.max_evidence_nodes`, so the cost of one call is bounded by the knobs and not by the size of the graph. A hidden answer node refuses like an absent one (NO-EXISTENCE-LEAK).
- **Thresholds are registry knobs.** The detectors of R702.2 take their limits as arguments. The handler resolves them from `search_task.single_clue_max`, `search_task.co_coverage_max`, `search_task.expose_overlap` and `search_task.prior_degree`; the request carries no threshold, so a caller cannot widen what counts as a shortcut. The result echoes the thresholds it judged against so a reader can compare each report value.
- **Labels and text come from stored properties.** An evidence node's label is its `name`, `label` or `type` property, else its id; its text is `text`, else `name`. An edge's relation is its stored `relationship`, else `related`.
- **The consumer stays outside the engine.** An accepted task carries no stored state. The caller derives a query id from the task, labels it with the answer node and sends the pinned sets to `DecisionEval` (R100.100.2); the L4 test does exactly that.
- **A rejected task still shows its report (R702.5).** The served answer is the closed `SynthesizeSearchTaskAnswer`: `Accepted` or `Rejected`. `Rejected` is a typed `SearchTaskRejection` with the stable code `SEARCH_TASK_SHORTCUT`, the tripped detector and the same `RiskReport` and thresholds an accepted result carries, so every detector value and node id is a value of the answer, never text in an error message (FQ-R702.5-TYPED-REJECTION). Malformed reports and unreadable answer nodes stay refusals. The Python client returns the typed `SearchTaskRejection` model. Nothing is stored for either outcome.
- **Wire.** The method is a new read variant with a hand-written Python client method; the hand-maintained `models.py` carries no entry for it. WIRE-REGEN: wire vectors need the refresh at the gate.


## R607.3: how the served topology method reads and shapes its graph

- **One method, five analytics.** `MineTopology` carries the analytic as a closed enum and dispatches to the kernels that already exist in `medulla-graph-algos` (`spectral_partition`, `checked_mincut`, `analogy_matches`, `synergy_bridges`, `hyperedge_scores`); the handler only projects the snapshot onto them and shapes their output into `TopologyResult`.
- **Graph projection.** The handler reads `analysis_snapshot` of the core the dispatcher already projected through the caller's read authority, so a node the caller cannot read is absent before any kernel runs. A node's label is its stored `type`, `node_type` or `label`; an edge's relationship is its stored `relationship`, `type` or `label`, else `related`. The request's `label` and `relationship` narrow the graph; every kept edge has weight 1. Edges are sorted before the graph is built, so one graph always yields one kernel input.
- **Refusals.** Kernel errors map to registered codes: `TOPOLOGY_TRIVIAL_GRAPH` (fewer than 3 nodes), `TOPOLOGY_PARAM_INVALID` (a `k` outside [2, 256], a bad weight, an unknown or over-numerous candidate set) and `TOPOLOGY_GRAPH_TOO_LARGE` (over `topology.max_nodes` or `topology.max_edges`, both registry knobs). The codes, routing and knobs are the shared groundwork of R607.4, which keeps its own proof.
- **Wire.** A new read variant with a hand-written Python client method; WIRE-REGEN: wire vectors and the generated models need the refresh at the gate.
- **Analogy colours ignore edge direction.** The R607.7 signature runs over relationship types without direction. Two domains are joined by edges that point one way, so a directed colour separates mirrored nodes on either side of the join and no cross-domain pair of a mirrored graph could ever match. Undirected colours keep every R607.7 case (the extra child still lowers the score below 1, a leaf never matches a parent).
- **Registered codes.** The topology and search-task refusal codes are declared in `medulla-query-types::topology::REFUSALS` and `medulla-work-types::search_task::REFUSALS` and joined to the decision plane's module tables, so the wire keeps each code instead of reporting an unclassified `INTERNAL`. Routing them in `error_routing.rs` alone does not declare them.

## R702.4 and R702.6: refusal and the hot-path proof
- **The refusal is the typed rejection.** A detector over its threshold answers `SearchTaskRejection` (code, detector, complete report, thresholds), decided by `RiskReport::check` in the handler, as set by the R702.5 call. The served refusal test reads the detector from that value, and node and edge counts before and after prove the read writes nothing.
- **The bench measures `synthesize`, the function the handler runs off-lock.** The four detectors run over a 10,000-node graph (a chain with a skip edge from every node) under lenient thresholds and zero refinement rounds, so refinement cost is not folded into the detector budget. Gate keys: `shortcut_detectors` in `latency_p50_ns_max` (6 ms) and `latency_p99_ns_max` (40 ms).
## R738.10-R738.15 census findings fixed by naming (decision)

`DescentStage`, `SolverStatus`, `SourceQueryPhase` and `PromotionStage` are classifications set once when their record is built (the level a hierarchy visit was scored at, the single value a converged solve carries, the boundary a check verifies at, the point a probe measurement was taken), and no writer moves them afterwards. They have no lifecycle, so per SM-CENSUS-WRITERS and CONTRACT-R062.5 each is renamed for what it is (`DescentLevel`, `SolverOutcome`, `SourceQueryBoundary`, `PromotionProbePoint`, with fields `level`, `outcome`, `boundary`, `probe_point`) and no machine is added. Each field keeps its stored and served text key through a serde rename, so no layout, wire vector or generated model changes. The six `SplitMix64` copies name their field `word`, and the GPX tag's two booleans become one `TagKind` enum derived at the one scan site.

## R039.1.1, R040.1.1, R040.1.2, R040.2.1: model rows built first

- `EmbeddingSpaceRef` carries `modalities` (empty for a single-modality space, serialized only when present). `with_modalities` binds all four modalities once each to a named encoder and folds the bindings into the digest; a space with no bindings keeps its existing digest and wire shape. A malformed multimodal space reports `EMBEDDING_SPACE_INVALID` in its message.
- `RetrievalConstraints` lists are `BoundedVec` with named bounds (`MAX_RETRIEVAL_PREDICATES`, `MAX_PREDICATE_VALUES`); an unknown operator or quantifier fails at decode, so no later stage can weaken it.
- `compile_constraints` evaluates entity predicates with the engine's row-predicate logic (`pred_eval`), so a missing or differently typed property never satisfies a predicate, and follows edges with the traversal edge filter, so a constraint sees the same edges `Expand` does. The set is bound to the declared graph revision; refusing a stale revision belongs to R040.1.4.
- Topic backends share one weighing function (clipped cosine, normalized, cut by `TopicRankingPolicy`), so the fixture and the stored-centroid backend cannot disagree. The policy has no built-in default; the caller supplies both bounds from its resolved settings.

## Comparison with two public projects (rows R740, R741, R706.8 to R706.12, R742)

This section compares the platform with two public projects: TrustGraph (a graph and agent platform) and Web-Algebra (an algebra of Linked Data operations exposed as tools). Spec rows name neither project. The table maps their query and retrieval capabilities to spec rows. The ingest, bundle and decision rows have their own research sections.

| Capability of the project | Spec row | State |
|---|---|---|
| GraphRAG: entity-centric neighbourhood retrieval | `MEDULLA-FEDERATED-QUERY-R090`, `R653`, `R651` | Covered |
| GraphRAG: sufficiency check and repair round | `MEDULLA-FEDERATED-QUERY-R081`, `R082` | Covered |
| Context sized to a token budget | `MEDULLA-FEDERATED-QUERY-R650` | Covered |
| DocumentRAG: lexical plus vector retrieval | `MEDULLA-FEDERATED-QUERY-R008`, `R040`, `MEDULLA-DECISION-ENGINE-R134.110.2` | Covered |
| Reranking and calibrated scores | `MEDULLA-FEDERATED-QUERY-R652`, `MEDULLA-DECISION-ENGINE-R822` | Covered |
| Guided traversal: grounding seeds, per-hop restrictions by type, relationship, graph and language | `MEDULLA-FEDERATED-QUERY-R741` | New |
| Policy filtering with Allowed, Filtered and Violation outcomes and an audit event | `MEDULLA-FEDERATED-QUERY-R706` (masks and row filters), `R706.8` to `R706.12` (shape policies) | Extended |
| Row visibility, tenant predicates, per-agent scope | `MEDULLA-FEDERATED-QUERY-R078`, `R703`, `R704` | Covered |
| Query-time explanation and proof | `MEDULLA-FEDERATED-QUERY-R006`, `R044`, `R068`, `R653` | Covered |
| SPARQL 1.1 query, update and Graph Store | `MEDULLA-FEDERATED-QUERY-R707`, `R709`, `ARBORA-OPS-R857` | Covered |
| Turtle, TriG, N-Quads, JSON-LD and RDF/XML import and export | `MEDULLA-FEDERATED-QUERY-R740` | New |
| SPARQL builtin functions (the project lists 30 or more) | `MEDULLA-FEDERATED-QUERY-R742` | New |
| SPARQL federation to a remote endpoint | `MEDULLA-FEDERATED-QUERY-R050`, `R054` | Covered |
| Natural-language to structured query | `MEDULLA-FEDERATED-QUERY-R058` | Covered |
| GraphQL over structured data | `MEDULLA-FEDERATED-QUERY-R073`, `R720` (one UQL plan across modalities) | Covered by design: UQL is the one query language |
| Named stored queries | `MEDULLA-FEDERATED-QUERY-R708` | Covered |
| Web-Algebra: `SELECT`, `CONSTRUCT`, `DESCRIBE` | `MEDULLA-FEDERATED-QUERY-R707`, `R055` | Covered |
| Web-Algebra: `Substitute` and `Values` (bind a term or rows into a query) | `MEDULLA-FEDERATED-QUERY-R025` (typed parameter binding) | Covered |
| Web-Algebra: `SPARQLString` (a model writes the query) | `MEDULLA-FEDERATED-QUERY-R058` | Covered, and stricter: the query is disclosed and read-only |
| Web-Algebra: `Str`, `Concat`, `Replace`, `EncodeForURI`, `StrUUID`, `Now`, `URI`, `ResolveURI` | `MEDULLA-FEDERATED-QUERY-R742` | New |
| Web-Algebra: `Merge` (graph union) | `MEDULLA-FEDERATED-QUERY-R707.2` (merge write of one graph) | Covered |

Decisions and rejected options.

- The write path parses by exact media type. The old write path parsed every type except N-Triples as Turtle, so a wrong type gave a parse error or loaded wrong triples. The engine now refuses an unknown type (`RDF_MEDIA_TYPE_UNSUPPORTED`).
- Shape policies run after the plan, on result nodes. Evaluating them inside every pushdown would need a shape engine in each foreign source. The tag-based rewrite of R706 already covers pushdown.
- Rejected: a fourth outcome for partial results. A request either returns the allowed rows or refuses; a partial answer hides the policy from the caller.

## Decision: entity retrieval returns passages (R653.11, R653.12)

- Decision: the entity mode of `CorpusRetrieve` adds the passages that state each returned fact, found through the fact's `FactProvenance` node (MEDULLA-INGEST-WORKER-R921.4) and `atom_of`. A text-only question seeds the walk from `Discover` hybrid ranking. The walk follows `owl:sameAs` at no hop cost.
- Alternative: a separate hybrid retrieval method. Rejected: entity mode and `Discover` already exist; a second retriever would duplicate both.
## UQL path stage: where a shortest path between two nodes lives (MEDULLA-FEDERATED-QUERY-R754)

- Question: where does a shortest path between two nodes live?
- Decision: a `PATH` stage in UQL beside `TRAVERSE`. It serves every relation, so a code path, a lineage path and a dependency path use one walker.
- Alternative refused: a code-only path read beside the code context read. It adds a per-question read and a second walker.

## Grounding

- Entry point (UQL): `crates/medulla-h-query/src/query/uql_statement.rs:28` (`handle_uql`).
- Query family dispatch: `crates/medulla-h-query/src/query/dispatch.rs:83` (`dispatch_query_family`).
- Statement runner: `crates/medulla-plan-uql/src/uql/serve.rs` (`run_statement`).
- Executor: `crates/medulla-exec/src/exec.rs:941` (`execute`).
- Grammar: `crates/medulla-uql/src/grammar.rs:212` (`traverse` production).
- Existing walker: `crates/medulla-uql/src/parser/traverse.rs:235` and row `MEDULLA-FEDERATED-QUERY-R032.100`.
- Unified read: `crates/medulla-h-query-read-explain-handlers/src/query/sql_read.rs:483` (`handle_unified_query`).
- SPARQL: `crates/medulla-h-sparql/src/rdf/sparql.rs:195` (`handle_sparql`) and `crates/medulla-server-graph-served-methods/src/dispatch/sparql_update.rs` (`coordinated_sparql_http_update`).
- Retrieval round: `crates/medulla-h-query/src/query/retrieval_round.rs:117` (`handle_retrieval_round`) and `crates/medulla-plan/src/retrieval_round.rs:746` (`run_round`).
- Context compile: `crates/medulla-h-query/src/query/context_compile.rs:653`; corpus retrieval: `crates/medulla-h-query-read-explain-handlers/src/query/corpus_retrieve.rs`.
- Discover: `crates/medulla-h-graph-ops/src/graph_ops/semantic.rs` (`discover`) and `:751` (`try_handle_semantic_compute`).
- NL planning: `crates/medulla-h-query/src/query/nl.rs:122` (`handle_nl_query_plan`).
- Stored queries: `crates/medulla-h-query/src/query/stored_query.rs:69` (`dispatch_stored_query`).
- Reasoning budget: `crates/medulla-reasoner/src/owl/budget.rs:17` (`DerivationBudget`) and `:106` (`classify_within`); tableau: `crates/medulla-reasoner/src/tableau/engine.rs:358`.
- Topology and causal methods: `crates/medulla-h-graph/src/graph_ops/algorithms.rs:664` and `crates/medulla-h-query-read-explain-handlers/src/query/explain_handlers.rs`.
- Outbound guard: `crates/medulla-federation-engine/src/federation_ssrf.rs` and `:405`.
- Policy masks: `crates/medulla-exec-incremental/src/policy_mask.rs` (`apply_policies`).
- Source coverage: `crates/medulla-h-query-read-explain-handlers/src/query/source_coverage.rs`.
- Refusal routing: `crates/medulla-capabilities/src/error_routing.rs:2999` (`add_typed_handler_errors`).
- Consumer rows: `MEDULLA-REPO-INGEST-R806.4`, `MEDULLA-SRC-AUTH-R004.6.1`, `MEDULLA-DECISION-ENGINE-R010.100.3`.
- Cross-repo rows: `ARBORA-FLEET-R015.4` (MCP source fleet call), `ARBORA-OPS-R006`, `SCION-SOURCE-INGEST-R004.12`, `MERISTEM-HARNESS-CYCLE-R079`.
- Competitive-gap entry points: `crates/medulla-cypher/src/cypher/gds.rs` (`gds_procedures`), `crates/medulla-graph-algos/src/graph_algos/graph/storage.rs` (`GraphStorage`), `crates/medulla-h-graph/src/graph_ops/algorithms.rs` (the native algorithm handler), `crates/medulla-semantic-index/src/semantic_hnsw_query.rs` (the search entry points), `crates/medulla-raft-xshard/src/pregel.rs` (`gather_shards`) and `crates/medulla-server-ops/src/api/ingest/embedder.rs` (`EmbedderConfig`) for R946 to R953.

## Assumptions

- A-1: The adjacency view of `Traverse` serves a breadth-first walk without a copy. Status: decided D-1. Decision: `path_op` reuses it and the row bounds the visited count.
- A-2: The cited `file:line` anchors were stale across the spec. Status: resolved-by-fact `crates/medulla-h-query/src/query/dispatch.rs:83`. Decision: every row now cites the lines read on 2026-12-10.
- A-3: The retrieval round reaches `dispatch_sql_query`. Status: resolved-by-fact `crates/medulla-h-query/src/query/dispatch.rs:187`. Decision: the caller chains name `dispatch_query_family` calling `handle_retrieval_round` directly.
- A-4: A row may name a refusal code the code does not emit yet. Status: decided D-2. Decision: the `Refuses:` clause names only codes the code returns or the row already names.
- A-5: Rows whose code is unbuilt keep their text. Status: decided D-3. Decision: the clauses state the specified behaviour and status stays computed.
- A-6: The four unreachable procedures work once their features are on. Status: decided D-7. Decision: the served test of R946 calls each of the 31 names and the row stays open until all answer.
- A-7: The six algorithms of R950 match the reference outputs with the existing kernels. Status: decided D-8. Decision: the label-propagation and clustering-coefficient kernels gain the options the standard fixes, and the row stays open until all six validate.
- A-8: The delta rows of MEDULLA-DURABLE-KERNEL-R891 are readable through one trait. Status: decided D-9. Decision: R951 declares `DeltaSource` and R891 implements it.

## Gap sweep

- crud: MEDULLA-FEDERATED-QUERY-R708.12
- consumers: MEDULLA-FEDERATED-QUERY-R081.11
- config: MEDULLA-FEDERATED-QUERY-R708.11
- docs: n/a: the grammar table in `grammar.rs` and the served method catalog document every surface
- observability: MEDULLA-FEDERATED-QUERY-R044
- security-privacy: MEDULLA-FEDERATED-QUERY-R043
- performance: MEDULLA-FEDERATED-QUERY-R001
- deploy: n/a: every row runs in the one engine binary and adds no service
- non-goals: n/a: spec.md "Outcome and scope" lists the non-goals, such as prompts, orchestration and UI
- performance: MEDULLA-FEDERATED-QUERY-R949 and MEDULLA-FEDERATED-QUERY-R950
- observability: MEDULLA-FEDERATED-QUERY-R953
- config: MEDULLA-FEDERATED-QUERY-R948

## Contradictions

- same-repo: the findings C-1 to C-9 and C-11 below, from a row-by-row read of the cited code on 2026-12-10
- cross-repo-index: none found; every cross-repo ID the rows cite exists in the spec-id index
- constitution: C-10 below (article R-II, every wait has a deadline)
- ecosystem-boundaries: none found; medulla owns query and reasoning, and R073.3 leaves the MCP call to arbora
- C-1: R013 and R014 named each other in `Depends:`, a cycle. Resolution: resolved MEDULLA-FEDERATED-QUERY-R013 (R014 checks shares inside the R013 catalog, so R013 depends on none).
- C-2: The R072.2 line held a stale second copy of R073.3, and sixteen rows held bare pipes that split their cells. Resolution: resolved MEDULLA-FEDERATED-QUERY-R073.3 (the copy is removed and the pipes are escaped).
- C-3: Rows name typed refusals the code returns as untyped text or never routes: R007, R013, R043, R054, R073.1, R707.4, R722.9.1, R721.2, R740.6, R653.4, R703.4, R028.1, R079.4, R700.2, R019, R058.4.7.2.1, R058.4.7.2.3. Resolution: decided D-2.
- C-4: Rows name a different code than the code returns: R058.4.4 (`ENGINE_UNAVAILABLE`), R722.4 (`SOURCE_APPROVAL_NOT_ADMITTED`), R706.3 and R746.3 (`POLICY_SPARQL_MASK_UNSUPPORTED`). Resolution: decided D-2.
- C-5: Rows describe behaviour with no production caller: R038.1, R048.1, R053.100, R063, R079.1, R079.3, R079.6, R081.102, R085.6, R091.7, R091.8, R709.5, R709.6, R709.7. Resolution: decided D-3.
- C-6: Rows describe behaviour not built: R036, R040.5.3, R058.9, R068, R081.9.4, R081.10, R091.3, R091.4, R701.3, R737.1, R740.5. Resolution: decided D-3.
- C-7: Bound tests the rows name are missing: R011, R087.6, R607.2, R700.2, R722.3, R722.4. Resolution: decided D-3.
- C-8: The code differs from a stated detail: R016, R023, R024, R033, R045, R083.2, R077.6.2, R089.2, R090.2, R703.3, R708.9, R724, R731, R732.5, R755.1, R040.5.2, R705.5, R039.1.7, R708.7, R040.5.6. Resolution: decided D-4.
- C-9: The code breaks a row rule in four rows. R003 keeps a second tableau counter. R751.1 keeps its own RDF key constants. R743.4 snapshots before the length check. R077.1 decodes a zero dimension. Resolution: decided D-5.
- C-10: R703.2 checks the 2 s access-check timeout after the call returns, and R039.2.5 and R705.4 leave races unguarded. Resolution: decided D-5.
- C-11: Three served writes are not atomic. R708.3 writes the version node, then the head node. R708.4 checks the published version without a guard against a concurrent put. R701.5 stores the artifact, then the refresh record, then the edge. Resolution: decided D-6.
- C-12: The gap report counts 31 declared procedures and 27 reachable. The code agrees: `gds_procedures` registers 23 always-on and four catalog procedures, and four are feature-gated. Resolution: resolved MEDULLA-FEDERATED-QUERY-R946.
- C-13: The assignment lists the 1e-4 epsilon for label propagation, but the benchmark standard validates label propagation exactly and uses the epsilon for PageRank, clustering coefficient and shortest paths. Resolution: decided D-8 and the row follows the standard.
- C-14: The assignment asks for a generated registry file, but the repository keeps no committed generated artifacts. Resolution: decided D-10; the file is a declaration that a gate compares with the code.
- C-15: The assignment names the writeback pattern of `writeback.rs` for the write mode, but that code writes node by node and only classifies requests for replay. Resolution: decided D-11; the write mode builds one `MutationBatch`.
- C-16: The assignment says the result path streams through the existing wire streaming, but the pgwire front end receives a fully materialised outcome today. Resolution: decided D-12 in the engine-parity spec.
- C-17: The assignment says a production profile refuses; the engine has the profiles `embedded` and `served` and no profile called production. Resolution: decided D-13; the served profile refuses.

## Decisions

- D-1: `path_op` reuses the `Traverse` adjacency view and bounds the visited count (R754).
- D-2: The row's typed refusal stays the requirement. The `Refuses:` clause names only codes the code returns or the row names. Registering the missing code is open work under that row.
- D-3: The row text stays the requirement. Its status stays open until the code and its bound test land, because status is computed.
- D-4: The readiness clauses follow the code, and the row sentence stays until its owner amends it. An amendment must not widen access or weaken a refusal.
- D-5: The row rule stands and the code is a defect. The fix is open work under that row and keeps the row open.
- D-6: A served write that spans more than one graph write must commit them together. R708.3 and R708.4 must commit the version and head nodes in one guarded batch. R701.5 must commit the artifact, record and edge together. The fix is open work under those rows.
- D-7: The row text stays the requirement and its status stays open until all 31 procedures answer in a served test.
- D-8: The label-propagation kernel gains a synchronous option and the clustering kernel a directedness option, and R950 follows the standard's rules.
- D-9: The reader trait lives in `semantic_delta.rs` and the writer row implements it.
- D-10: The registry file `algorithms.json` is hand-declared and gated in both directions.
- D-11: `write` mode goes through `MutationBatch`, and the read-only `CALL` path refuses it.
- D-12: A new `RowStream` outcome carries streamed rows to pgwire; the served `Sql` method keeps its buffered path with a refusal in place of truncation.
- D-13: The served deployment profile is the production profile for R953.

## Alternatives

- A code-only path method. Rejected: it is a per-question read and a second walker.
- A depth-first walk. Rejected: it does not give the shortest path.
- Reword every row to match the code. Rejected: it changes requirement meaning without the row owner.
- Invent refusal codes for untyped errors in the clauses. Rejected: a clause must name only codes the code or the row already holds.
- A second algorithm catalog per mode. Rejected: one `mode` argument keeps one code path per kernel.
- A graph index over the vector delta. Rejected: the exact scan under a cap needs no update path.
- A separate gather node for distributed jobs. Rejected: it keeps the whole graph in one process, which is the defect R952 removes.
- A warning log for the hash embedder in the served profile. Rejected: a log line does not stop wrong vectors from being stored.

## Review

- Author: the authoring agent of the medulla spec lane
- Reviewer: an independent read-only review agent; crate-split pass by independent-review-split-B
- R-1: the executor line citation was stale. Closed by: MEDULLA-FEDERATED-QUERY-R754
- R-2: the new codes and knobs were unmarked. Closed by: MEDULLA-FEDERATED-QUERY-R754
- R-3: R077.2 line cites in `binding.rs`, `sql_catalog_acl.rs` and `embedding_binding.rs` were stale. Closed by: MEDULLA-FEDERATED-QUERY-R077.2
- R-4: R085.3 read `now` from `txn::now_ms()`; the handler reads the injected `target.clock`. Closed by: MEDULLA-FEDERATED-QUERY-R085.3
- R-5: R085.3 line cites for `route_process_global_domains`, `try_handle` and `read_control_lease` were stale. Closed by: MEDULLA-FEDERATED-QUERY-R085.3
- R-6: R707.3 line cites in `router.rs` and `sparql_update.rs` were stale. Closed by: MEDULLA-FEDERATED-QUERY-R707.3
- R-7: R722.11 said `handle_uql` takes a slice; it takes a `BoundedVec` of 16. Closed by: MEDULLA-FEDERATED-QUERY-R722.11
- Author: spec-readiness author agent F
- Reviewer: spec-readiness reviewer agent FQR-R
- R-1: the executor line citation was stale. Closed by: MEDULLA-FEDERATED-QUERY-R754
- R-2: the new codes and knobs were unmarked. Closed by: MEDULLA-FEDERATED-QUERY-R754
- R-3: Seven rows held a doubled backtick that opened a stray code span: R651, R652, R653, R654, R703, R704 and R705. In R652 to R654 the span swallowed the `Depends:` clause. Closed by: MEDULLA-FEDERATED-QUERY-R652
- R-4: C-2 counted nine rows with bare pipes, but sixteen rows held them. Closed by: MEDULLA-FEDERATED-QUERY-R072.2
- R-5: The R708.3 partial-failure cell said n/a, but the put writes the version and head nodes in two writes. Closed by: decided D-6
- R-6: The R708.4 concurrency cell said n/a while it admitted an unguarded race on a published version. Closed by: decided D-6
- R-7: The R701.5 cell said the record and artifact commit together, but `record_refresh` makes three separate writes. Closed by: decided D-6
- R-8: The R705.4 and R039.2.5 concurrency cells said n/a for the races that C-10 records. Closed by: decided D-5
- R-9: R650.3 omitted the four `CONTEXT_PACKAGE_` codes that `handle_context_compile` passes through. Closed by: MEDULLA-FEDERATED-QUERY-R650.3
- R-10: R650.4 omitted `RESOURCE_ACCESS_DENIED` and `INVALID_ARGUMENT`, which the same handler returns. Closed by: MEDULLA-FEDERATED-QUERY-R650.4
- R-11: The R706.7 trigger named `execute`, but `handle_uql` loads the policy set, and it also refuses `POLICY_SHAPE_INVALID`. Closed by: MEDULLA-FEDERATED-QUERY-R706.7
- R-12: R090.3 said `Refuses: none.`, but deep `plan_discover` refuses six typed codes. Closed by: MEDULLA-FEDERATED-QUERY-R090.3
- R-13: R720.9 said `Refuses: none.`, but a bad window refuses `UQL_UNEXPECTED_TOKEN`. Closed by: MEDULLA-FEDERATED-QUERY-R720.9
- R-14: The R082.4 outcome said an uncalibrated round answers `RETRIEVAL_BUDGET_EXCEEDED`, but only an exhausted limit does. Closed by: MEDULLA-FEDERATED-QUERY-R082.4
- R-15: R708.10 named one code of four, and its partial-failure cell called a writing path read only. Closed by: MEDULLA-FEDERATED-QUERY-R708.10
- R-16: R708.7 named `ACCESS_DENIED` for a caller outside the share scope, but the code answers `STORED_QUERY_NOT_FOUND`. Closed by: MEDULLA-FEDERATED-QUERY-R708.7
- R-17: R708.4 left out the `ACCESS_DENIED` put on a name another principal authored. Closed by: MEDULLA-FEDERATED-QUERY-R708.4
- R-18: R058.2.2.1 omitted `NL_QUERY_STEPS_EXHAUSTED`, which `NlQueryExplain` returns. Closed by: MEDULLA-FEDERATED-QUERY-R058.2.2.1
- R-19: R058.2.2.2 omitted `INVALID_ARGUMENT`, which `nl_refusal` returns for a planner error. Closed by: MEDULLA-FEDERATED-QUERY-R058.2.2.2
- R-20: The R724 trigger covered only the list read, but `BOUNDARY_MAPPING_UNKNOWN` comes from the boundary write. Closed by: MEDULLA-FEDERATED-QUERY-R724
- R-21: R039.2.5 omitted `ENCODE_BUDGET_EXHAUSTED` and `ENCODE_OVERLAP_INVALID`, which `encode` returns. Closed by: MEDULLA-FEDERATED-QUERY-R039.2.5
- R-22: R721.2 said `Refuses: none.`, but the row and the code name four `MODALITY_` codes. Closed by: MEDULLA-FEDERATED-QUERY-R721.2
- R-23: R653.11 omitted `CORPUS_DOCUMENT_UNREADABLE`, which its own text and the handler name. Closed by: MEDULLA-FEDERATED-QUERY-R653.11
- R-24: R722.3 omitted `SOURCE_BINDING_NOT_REGISTERED`, which the bind path returns first. Closed by: MEDULLA-FEDERATED-QUERY-R722.3
- R-25: R084.5 and R084.7 said `Refuses: none.`, but ShexValidate returns `INVALID_ARGUMENT` on this path. Closed by: MEDULLA-FEDERATED-QUERY-R084.7
- R-26: The R064 trigger covered the whole parse, but the row refuses only the lexer and nesting codes. Closed by: MEDULLA-FEDERATED-QUERY-R064
- R-27: The R090.7 outcome said every vector is adapted, but a vector of another width stays as planned. Closed by: MEDULLA-FEDERATED-QUERY-R090.7
- R-28: R058.4.7.2.1 and R058.4.7.2.3 named only `NL_IDENTIFIER_UNKNOWN`, but the served code is `NL_QUERY_STEPS_EXHAUSTED`. Closed by: MEDULLA-FEDERATED-QUERY-R058.4.7.2.1
- R-29: R058.3.2 named `INVALID_ARGUMENT`, but unparsable text returns to the planner as feedback. Closed by: MEDULLA-FEDERATED-QUERY-R058.3.2
- R-30: R082.2 named `ROUND_NOT_CALIBRATED`, but `decide_stop` always returns a verdict and never fails. Closed by: MEDULLA-FEDERATED-QUERY-R082.2
- R-31: R040.5.6 named `ANN_MANIFEST_INVALID`, but the served rank never reaches it and compaction skips an index with no identity. Closed by: MEDULLA-FEDERATED-QUERY-R040.5.6
- R-32: R087.2 omitted `ACCESS_DENIED`, which `scoped_dataset_ref` returns for an empty reference. Closed by: MEDULLA-FEDERATED-QUERY-R087.2
- R-33: The R090.1 outcome left out the refusal of a negative `as_of`. Closed by: MEDULLA-FEDERATED-QUERY-R090.1
- R-34: R019 named market domain codes, but the served answer is `INVALID_ARGUMENT`, and its authz cell ignored the `compute:finance` scope. Closed by: MEDULLA-FEDERATED-QUERY-R019
- R-35: The R058.6 upgrade cell cited a certification rule as a migration cover. Closed by: MEDULLA-FEDERATED-QUERY-R058.6
- R-36: The R083.5 limit cell gave a reason about content, not about time or bounds. Closed by: MEDULLA-FEDERATED-QUERY-R083.5
- R-37: The R081.10 authz cell said n/a, but its siblings cite the tenant narrowing of R081.11. Closed by: MEDULLA-FEDERATED-QUERY-R081.10
- R-38: The R709.7 migration cell said the index lives in memory, but the row writes index rows in the graph commit. Closed by: MEDULLA-FEDERATED-QUERY-R709.7
- R-39: The R754 matrix cells held one-word reasons, and the matrix intro named only the document intelligence rows. Closed by: MEDULLA-FEDERATED-QUERY-R754
- R-40: Sixteen clauses and six matrix sentences ran past 20 words, and three term pairs mixed. Closed by: MEDULLA-FEDERATED-QUERY-R729
- R-41: The sixteen rebuilt rows have three cells and no clause in a code span. Their prose differs from main beyond the escapes, and each change matches the code. Closed by: MEDULLA-FEDERATED-QUERY-R040.2.5
- R-42: Each removed `(planned)` marker names code or a test that exists, and each added marker names a missing file. Closed by: MEDULLA-FEDERATED-QUERY-R091.2
- R-43: The R083.1 dependency is real, because `MEDULLA-DECISION-ENGINE-R010.100.3` renames the enum to `AnswerGrounding`. Closed by: MEDULLA-FEDERATED-QUERY-R083.1
- R-44: A sample of C-4, C-8, C-9 and C-10 matches the code, for example R058.4.4, R743.4, R077.1 and R703.2. Closed by: MEDULLA-FEDERATED-QUERY-R743.4
- R-45: R081.8 named a test file that main moved to the served handler-test crate. Closed by: MEDULLA-FEDERATED-QUERY-R081.8
- R-46: The new rows R946 to R953 carry the sections of the implementation-ready bar and a failure-mode row each. Closed by: MEDULLA-FEDERATED-QUERY-R946
- R-47: R947 and R948 depend on each other's order, not on each other: R948 builds the mode runner and R947 uses it. Closed by: MEDULLA-FEDERATED-QUERY-R948
- R-48: R951 names the writer row of the durable kernel by id in its text and not in `Depends:`, because the writer row depends on R951 and a cycle would form. Closed by: MEDULLA-FEDERATED-QUERY-R951

## Decision: the engine runs semantic index stages S1 to S5 (MEDULLA-FEDERATED-QUERY-R756, R039.2)

- Question: who runs stages S1 to S5 of a graph-sourced semantic index?
- Finding: only S6 ran in the engine (`run_s6_stage`). S1 to S5 ran only when an external worker called the wire ops. Nothing in production called them, so a deployed engine never advanced a bookmark, code explanation or design index past its wakeup. R039.2 named the server handlers as the worker, but they only answer calls.
- Decision: the engine owns ingest and retrieval natively, so the engine runs S1 to S5 for every binding kind. One task started by the server composition subscribes as its own stage consumer, as the S6 worker does. It wakes on outbox wakeups. It claims in outbox order and completes in claim order. It hands off to S6 as today.
- Decision: the wake is one coalescing permit, not a poll interval. A burst of commits is one wake, so the wake queue is bounded by construction. Caps on concurrency, batch size, lease time and stage time are declared settings with defaults.
- Decision: the wire ops stay for external workers. Both kinds of worker use one lease and epoch fence, so a stage is never completed twice. A SQL-sourced binding is served too: its source is read through the SQL source read port under the service actor, so no binding kind is left waiting for an external worker.
- Decision: the stage builders are production code in the store crate. The test harness calls them and keeps no copy, so there is one implementation.
- Alternative refused: run S1 to S5 inside the request that completes the previous stage. A request would then wait on embedding, which breaks the rule that every wait has a deadline.
- Alternative refused: a fixed-interval poll of the outbox. It adds latency, wastes work when idle and has no bound on a burst.
- Finding: of the three features named, only the bookmark reads the semantic index. Code explanation and design reads are stored lookups, so the engine declares no built-in binding for them (R756.10).
- Alternative refused: leave S1 to S5 to external workers. No deployment runs them, so the arbora bookmark, code explanation and design operations would never find indexed content.

## Decision: a generation is pinned to the revision observed at S1 admission (MEDULLA-FEDERATED-QUERY-R756.2)

- Question: a stage manifest must carry one `source_revision` that equals the stage intent's and the index identity's, which is the binding head's. The bookmark binding was authored at a fixed epoch 1 while S1 reads pages at the live graph version, so no manifest could satisfy both.
- Finding: `RefreshBinding` moves a head to a newer revision, but it needs a `Live` current binding and the old generation's completed receipt for the same entity (`refresh_proof`, `refresh_predecessor`). A first generation has neither.
- Decision: the generation is pinned to the revision observed at S1 admission. A `Pending` head older than the observed revision is replaced by the next generation at that revision, by the same head move a refresh makes, without a predecessor to supersede. The built-in binding is authored at the graph's current version.
- Alternative refused: relabel the S1 page with the binding's older epoch. It would state a revision the source never had.
- Alternative refused: loosen the identity check to accept any epoch of the authority. The identity names the revision the index was built from; accepting any epoch would let a stale index pass as current.
- Decision: a `Live` graph-sourced head that an admission finds behind the source is advanced to the next generation at the observed revision (`rebase_binding_operation`), and the page is admitted into it. One head move serves entities with and without a predecessor because the new generation admits every entity of the source.
- Alternative refused: `RefreshBinding` per entity. It needs an exact retained receipt in the old generation, which a new entity lacks, and it would leave the unchanged entities out of the new generation.
- Decision: a wakeup that arrives while the head is `Building` and names a newer revision than the pin supersedes that generation by the same head move: the next generation at the observed revision becomes the head and the page is admitted into it. A building generation whose entity text changed cannot finish as pinned (its S4 would refuse `source_changed`), so waiting for it to go live would wedge it. The worker records the move as the phase edges `Claiming + Superseded` and `Superseded + Advanced`.
- Decision: the leases that remain for a superseded generation are fenced by generation where intents are claimed (`SemanticCodeStore::claim_stage_class_fenced`) and again at validation, with the typed code `SEMANTIC_WORKER_GENERATION_SUPERSEDED`; they are acknowledged, not released, so no retry and no ordered-queue gap follows.
- Alternative refused: leave a changed wakeup pending until the building generation is live. The generation could not go live.

## Decision: the wake is signalled at the persistence commit (MEDULLA-FEDERATED-QUERY-R756.4)

- Finding: the first design signalled from two functions of the mutation layer. The served source ingest commits through another path, so a bookmark written through it never woke the worker; the proof test saw one boot pass and nothing after.
- Decision: signal after the durable commit in the redb backend's four batch-commit methods, the one place every write reaches. The signal is one coalescing permit, so signalling from the chokepoint costs nothing on a batch with no source-dirty intent.
- Alternative refused: signal from each write path. A new path would silently not wake the index.

## Decision: the engine stage worker owns the graph-sourced stages; SQL-sourced stays with the external worker (MEDULLA-FEDERATED-QUERY-R756, amendment)

- Question: the rollup named every binding kind the served features use, graph-sourced and SQL-sourced, as a target of the engine worker. Can the engine also claim a SQL-sourced binding?
- Finding: no. A SQL-sourced binding's source-dirty wakeups live in the SQL catalog kernel ledger, which has no consumer claim (`TableStore::mutation_outbox` is a read), and SQL commits through `TableStore` never signal the worker's wake: the signals exist only at the graph persistence commit chokepoint. A SQL-sourced binding is enumerable only by owner id, so the engine's target read would need a persist-dir scan to find one.
- Decision: the engine stage worker owns the graph-sourced stages: every binding with a row in the owner table `graph_source_bindings` is woken by the graph's source-dirty outbox, admitted through the graph source read port, completed S1 to S5 under the one lease fence and handed to S6. SQL-sourced bindings are indexed by an external worker through the wire ops R756.7 preserves, and `sql_nearest` is served from the generation that worker completed. The engine's SQL-sourced stage path — a consumer claim over the SQL catalog outbox, admission through the SQL source read port and binding enumeration — is deferred to a future child of the rollup. This supersedes the rollup decision's sentence that a SQL-sourced binding is served by the engine worker too.
- Alternative refused: build the SQL catalog claim, admission and enumeration inside this lane. It is a new subsystem, not a contained change to the worker, and the served SQL proof (R077.5) already drives the external worker path end to end.

## R756 stage worker: findings while binding the proofs

- The S6 worker acknowledges and skips a lease whose stage another consumer owns, rather than
  refusing the whole claim: with one outbox per binding the S6 consumer sees leases of S2 to S5
  too, and a refusal there stalled the queue at `OUTBOX_ORDER_GAP`.
- A pending binding whose source is still empty stays pending: the worker retries at most five
  times a second, a bounded one-shot wake, until the first source exists, then pins the
  generation to the revision it observes (R756.2).
- A served SQL-sourced binding is pinned to the observed revision by the same production helper
  (`pin_pending_binding`) the worker calls, so the handler proof for R077.5 follows the worker's
  revision rule instead of a copy.
- The S6 worker walks past the copies of earlier stages on its own consumer. The outbox gives one
  claim at most a quarter of its budget (never below one lease), so one claim of 16 returned the
  four S4 and S5 copies of two bookmarks and no S6 lease: the S6 stage ran once per generation after
  S5 and found nothing, and a generation of two or more bookmarks never went live. The external
  path hid it because each completion ran the S6 worker, which acknowledged the copies one stage at
  a time. The worker now claims again until the S6 lease or an empty queue (bounded rounds).
- A commit is durable before its rows are published to the live graph, and the wake is signalled at
  the durable commit. A pass that read the live graph in between admitted the wakeup against the old
  rows, acknowledged it, and the edit was never indexed. The worker compares the snapshot's version
  with the durable version of the graph and leaves the wakeup unclaimed, with a bounded retry, while
  the projection is behind.
- A task spawned inside the worker (the per-target fan-out) does not see the engine clock a test
  injects for its parent, so a restart on an advanced clock found every lease unexpired. The
  fan-out carries the engine clock into each task (`carry_engine_clock_future`), and the in-flight
  gauge is held by a guard so a cancelled worker never leaves a lease counted as worked.
- Two bookmark relations proofs (`ingest_search_and_relations_share_one_snapshot`,
  `relations_hide_denied_edges_and_counts`) still fail after the semantic index is live. Both fail
  in the relations read, which does not use the semantic index: a re-ingest repeats the edge rows
  past the read window, and a registered reader with a graph read grant sees no node row.
## R078.3: one tenant identity

The plan scope tenant was the served graph name while ingest stamped documents with the carrier's tenant scope and the read projection compared a third key, so three tenant identities coexisted and filters disagreed (a media-evidence traverse lost its documents). The carrier's verified tenant scope is the only authorization identity; a graph name is a storage address. One property, `tenant`, places a node in a tenant, defined once in `medulla-types` where both the writers (ingest) and the readers (exec scope predicate, read projection, record projection) depend on it, and both sides normalize through `tenant_scope_of`. `_tenant` is deleted. An unstamped node stays fail-closed to the row rules, and with no carrier the scope is the unverified one R078.4 refuses.

The plan-scope tests read the scope as the verified carrier tenant (`tenant_scope_of` of the signing tenant), never a graph name. The hot-path test (R078.6) therefore seeds two graphs under one tenant and proves the vector leaf and the graph scan answer only the queried graph's rows. Two denied-document fixtures stamp the one `tenant` property (the deleted `_tenant` key placed nodes in no tenant, so a foreign document was visible).

## R010.2 measured: the first write meets the bound, the cold cross-shard call does not (MEDULLA-FEDERATED-QUERY-R010.2)

- Measurement (release build, `benches/tableau_latency.rs`, build host, 2026-12-07):
  - First write — classification of the shipped core terminology: **572 ms** over 1584 classes. Within the 1 s bound.
  - Interactive cross-shard call — four input axioms and three asserted individuals merged with the shipped core: **3.997 s** (11952 subclass edges). Over the bound. The bound is unchanged and the row stays open: a missed bound is reported, never relaxed.
- Phase attribution of the cold call (a temporary release-instrumented run of the same call, removed before landing):
  - ~0.82 s `gather_distributed_tbox`: re-gathers and unions the whole core TBox (~32,200 triples) on every call.
  - ~0.50 s `tableau_input_with_property_closure`: property-closure expansion of the union (32,200 → 39,449 triples).
  - ~1.41 s cold ABox tableau piece search (`instances`, three targets). This is the one part the decision cache amortizes: a second call over the same core answers it from the cache in ~0.23 s.
  - ~0.27–0.30 s each for the two EL/RL classifications of the same unioned TBox — one in `classify_hybrid_with_instances`, one in `reason_hybrid_ontology`.
  - ~0.45 s parse and prepare: `parse_ontology` ~0.09 s, `parse_dl_ontology` ~0.17 s, `Prepared::build` ~0.09 s, `needs_tableau` ~0.08 s, `tbox_index` ~0.02 s.
- Why the bound is missed: the bench makes one cold call. The build-once cores and the instance-owned decision cache on this branch remove the repeated-call rebuilds — the engine tests prove a second call builds nothing again and a warm piece search answers in ~0.23 s — but the served cross-shard path (`reason_distributed_weighted` → `classify_hybrid_with_instances`) does not use the core/delta split: even a warm call re-gathers the whole core, re-expands the closure and re-classifies EL/RL twice, so it measures ~3.1–3.2 s against the 1 s bound.
- Remaining work to meet the bound: split the distributed-weighted path so the core portion of the union is the build-once core — its terminology classification, parsed DL ontology, partition and module index shared by `Arc`, keyed by the core content digest — and each call processes only the caller's delta. No bound change, no raised budget, no weakened test.

## Decision: graph analytics breadth, modes, layout and proof (MEDULLA-FEDERATED-QUERY-R946 to R950)

- Technique. A specialist graph-science engine ships a catalog of named algorithms in maturity tiers. Each algorithm runs in five modes: it streams rows, it reports summary statistics, it mutates an in-memory projection, it writes a property back, and it estimates memory from node and relationship counts before it builds anything. It stores a projection as compressed adjacency arrays of about eight bytes per relationship, and it validates six algorithms against reference outputs of a public benchmark.
- Our position. The engine serves 46 distinct kernels, 27 of 31 declared procedures answer, every procedure streams, and the projection is a vector of vectors. The gap is breadth by 24 kernels, three missing modes, a layout that costs allocations, and no published scaling number.
- Target derivation, R947. 46 served kernels plus the 24 named in the row make 70. The count is a registry gate, so a later kernel raises it and a removed kernel fails it.
- Target derivation, R948. The lower estimate is the byte count of the compressed arrays. The upper estimate adds the identifier map, the kernel working set and a 10 percent headroom. The acceptance band of 1.0 to 1.25 times the measured peak leaves 15 points between the upper estimate and the bound, so a measurement can move the headroom without a row change.
- Target derivation, R949. A 32-bit target and a 32-bit weight make 8 bytes per edge per direction, 16 for both, and the bound of 20 leaves room for the offsets of large degree skew. A node costs two 8-byte offsets, 16 bytes. The 3 times speed-up is the lower end of what removing one pointer dereference per node gives on a 10,000,000-edge graph that does not fit in cache; the bench replaces it with a measurement.
- Target derivation, R950. EVPS divides vertices plus edges by run seconds. A 25,000,000 EVPS target on a graph of about 40,000,000 elements allows 1.6 s for 20 PageRank iterations, which is 80 ms per iteration over 16 bytes of edge data per edge. The M-class bounds of 20 minutes and 32 GiB are the budget of one nightly host.
- Weight rule. Narrowing weights to 32 bits changes values, so the layout narrows only when the narrowing is exact and the outputs stay equal to 1e-9. A graph that cannot narrow pays 24 bytes per edge, and the row says so.

## Decision: vector delta reader (MEDULLA-FEDERATED-QUERY-R951)

- Technique. A specialist vector database keeps a small unindexed write buffer next to its index, scans the buffer exactly on every query and merges it with the index result, and a background task folds the buffer into the index. A write is searchable when it is acknowledged, and the buffer bounds the cost of the scan.
- Our position. A vector reaches the main index only after the folding worker runs. MEDULLA-DURABLE-KERNEL-R891 writes the delta rows in the graph commit, and this row reads them.
- Target derivation. 50,000 vectors of 384 dimensions are 19.2 million multiply-adds per query, about 2.4 ms on one core at the eight-lane rate of the existing distance function and about 0.6 ms on four chunks. The main query p95 at 1,000,000 vectors is a few milliseconds, so 1.3 times is reachable only with the parallel scan. The visibility bound of 50 ms at p95 is the commit latency plus one read, and the cap keeps the scan out of it.

## Decision: distributed supersteps (MEDULLA-FEDERATED-QUERY-R952)

- Technique. A vertex-centric engine keeps each partition's vertices and edges local, computes one step per partition, sends the messages for vertices that live elsewhere in batches, and waits at a barrier. The memory per node is its share of the graph plus its inbox.
- Our position. The current loop gathers every shard into one process and runs the supersteps there, so adding nodes adds no memory headroom.
- Target derivation. Three partitions each hold a third of the edges, or 33 percent, plus an inbox and a value array that together add about 12 points, which gives the bound of 45 percent. The time bound of 1.6 times single node allows for 20 barriers of loopback latency and for batch encoding on one host that also runs all three nodes.

## Decision: embedder pipeline and the served profile (MEDULLA-FEDERATED-QUERY-R953)

- Technique. An ingestion pipeline sends embedding requests concurrently with a bounded window, keeps results in order, and pauses intake when the endpoint stops answering. A production profile refuses to start without a configured model.
- Our position. One batch at a time, with a silent fallback. The rows describe the fallback honestly as a development convenience and move it behind an explicit setting.
- Target derivation. Throughput is in-flight chunks divided by latency: 512 chunks over 30 ms is 17,000 chunks per second, so the endpoint's 2,000 per second is the limit and 1,600 is 80 percent of it. The stall bound of 5 s is about 160 request latencies, long enough to ignore a slow batch and short enough to protect memory.
- Profile mapping. The deployment profiles of the engine are `embedded` and `served`. The served profile is the production profile of this row.
## Latent-memory program: many vectors, provenance and half precision (R758 to R764)

Context. Self-supervised joint-embedding predictive encoders emit a grid of patch embeddings per image or clip, and a predictor emits a time-ordered sequence of predicted embeddings. These outputs sit beside language-model text and sensor data. The engine had one vector per record, an opaque preprocessing hash on the embedding space, f32 as the only vector element type, and no record for a predicted sequence. The rows R758 to R764 here, ANN-INDEX-QUALITY R005 and R006, UNIFIED-DATA-PLANE R797, DATAPLAT-VOCAB R003.4, ROBOTICS-MODALITIES R011 to R016 and DECISION-ENGINE R905 close those gaps. The rows are model-agnostic by design.

Grounding.
- One vector per record today: `AddEmbedding { node_id, embedding }` at `crates/medulla-protocol-types/src/protocol/method/method_03.rs:372`; width checks in `check_embedding_dimension`, `crates/medulla-semantic-index/src/semantic.rs:387`.
- Space identity: `EmbeddingSpaceRef` at `crates/medulla-index-types/src/embedding.rs:155` holds `model_hash` and `preprocessing_hash` as opaque strings; rows MEDULLA-FEDERATED-QUERY-R039.1.1 and R039.1.7 declare and validate it.
- Max-over-segments scoring precedent: `rerank_with_state`, `crates/medulla-plan/src/doc_state.rs:184` (MEDULLA-FEDERATED-QUERY-R081.101.3). It scores a compressed document state, not stored patches, so R760 adds a separate stage and reuses nothing of the state format.
- Tensor element types: `DType` at `crates/medulla-tensor/src/tensor.rs:14` is F32, F64, I32, I64, U8; the blob tags 0 to 4 are stable (`crates/medulla-tensor/src/blob.rs`).
- ANN vectors are f32: `FlatIndex::add` at `crates/medulla-ann/src/flat.rs:147`.
- Re-embed route: `SemanticIndexOp::RefreshBinding` and `finalize_generation` (MEDULLA-UNIFIED-DATA-PLANE-R040.3; MEDULLA-FEDERATED-QUERY-R723 is retired in favour of them).
- Cold tier: `ColdTier` at `crates/medulla-graph-durable-tier/src/cold_tier.rs:38` offloads a whole graph.
- Decision provenance: `PremiseProvenance` at `crates/medulla-decision-statistical-types/src/decision/record/premise.rs:50` has `Publisher` and `GraphRow`, and no embedding variant.

Decisions.
- D-1. Patches ride `AddEmbedding` as an optional part. A new method would be a second write route (anti-sprawl).
- D-2. The pooled vector is derived by the engine, never supplied beside patches, so the two cannot disagree.
- D-3. Late interaction rescoring runs over a bounded pooled candidate set, never over the whole corpus.
- D-4. Search compares in f32 and widens exactly. A half to f32 cast is lossless, so a mixed-type search needs no lossy step and refuses only a non-float query.
- D-5. `preprocessing_hash` is removed, not kept beside the typed fields (hard cutover). A graph with an old space re-declares it and re-embeds.
- D-6. A probe prediction needs only a link row. The decision record already names the probe version through a publisher premise; it lacked the embedding and space link (R905).
- D-7. Half-precision conversions are hand-written in `medulla-tensor`, keeping the crate free of dependencies. No row adds a crate.
- D-8. The prediction-error query matches by the as-of join already in the time-series store, not by a new alignment routine.

## Large imports and the first question after them (R747.6, R747.10, R768.4 to R768.6)

Measured with 257 MiB of N-Triples (3.3 million triples) on a release build, one engine on a server of 2016 without AVX2.

- Where the memory of the first `COUNT` went: the copy of the graph for the reader about 2,970 MiB (24 s), the index of its statements about 660 MiB (3 s), the list of solutions about 4,750 MiB (18 s). The list is the largest part, and without the copy the bound is still missed, so both go.
- The commit alone grows the process by about 1,700 MiB, with the commons loading its rows by pages.
- Decision: solutions flow one by one, and a graph whose view does not fit the budget of the read is read from the store in parts of about 4 MiB. Each part is a small view made by the filter that makes the whole view, with the rows a rule may ask about beside it.
- What only the memory has: the set of schema nodes, and the policy of the server. The first is taken while the serving graph has the version of the read, compared before and after; the second is compared at the end of the read.
- Rejected: a second set of rules that judges stored rows, since two sets drift apart. Rejected: a hidden second version of the graph for the time of an import, since it needs a second read route.
- The estimate that decides, 1,200 bytes for a node and 800 for an edge, is the measured size of view and index over the number of nodes, rounded up. It is no bound of the memory a query uses; that is counted where it is held.

## One read path over segments (replaces the choice of R768.6; the stored form is built, reading from it is not)

**Today.** The serving graph keeps every row in memory, each reader gets a copy of its topology, SPARQL builds an index of that copy, and about 300 places take a whole copy (`analysis_snapshot`). The store holds rows under long text keys and no order but that of the ids. So the time and the memory of a question follow the graph.

### Stored form (changes once)

One sorted map per graph, in blocks. The first byte of a key names its family.

| Family | Key | Value |
| --- | --- | --- |
| NEXT | none | the next free numbers |
| SYMBOL, SYMBOL_TEXT | digest of the text; number | number; text of a relation, key or type |
| NAME | id | number of the node, given in order, never used again |
| ROW | number | id, version that wrote it, label, properties |
| VALUE | key, order prefix and digest of the value, number | none; the row confirms the value. A node is found by a key or a type here too |
| OUT, IN | subject or object, relation, other end, ordinal | version; properties of the edge (OUT) |
| RELATION | relation, subject, object, ordinal | none |
| LABEL, LABEL_KEYS | digest; number | the rights keys of a row, once for each different set |
| CONTENTS | relation, key or type, label | entries |

Three tables hold it: sealed blocks of about 4 KiB (rows 16 KiB), a directory for each part, and the pieces. A write appends one piece to the part it touches. A read merges the block with its pieces. A part has at most 32 pieces or 32 KiB of them, and the write that reaches the bound folds the part it touched and no other. No worker in the background is needed for this.

- **Removal.** A write that means removal folds its part at once: a removed node or edge, a property taken away, a changed label, and every command of the list `REMOVALS` (erasure, retention, eviction, withdrawal). An ordinary replaced value goes with the next fold, at the latest with the scrub of the graph or the backup.
- **History** keeps what a declared history policy keeps, in its own table. Nothing else outlives the fold.
- **Free pages.** The store file may hold the sealed bytes of a dropped block until the page is used again. They are sealed when the store has a key. A restored backup is a new file without them; nothing else clears them early.
- **Counts** are entries. Different subjects and objects are not counted; the explanation calls such a number estimated.
- **Other copies.** Backup: takes blocks and directories after a fold. Restore and moving to other shards: take the three tables as they are. Copy, branch and merge of a graph: write the rows again through the one writer, so numbers differ. Scrub: opens every block and folds. Repair of one graph: builds the map from its rows.

No graph is served without its tables. A store of an older form is refused by name. The tables are private to one module, so a write past it does not compile.

### Reading

- **One path.** A question takes blocks from the cache or, when absent, from the store. A small graph is wholly in memory after its first questions; a large one keeps what is asked for. One budget for the server, least used goes first. The time follows the entries found.
- **State.** A block in the cache is valid from the version that wrote it to the version that replaced it. A reader takes the blocks of its version; the writer hands the new blocks over before the version is shown. No answer mixes two versions, and no reader stops a writer.
- **Hierarchy.** tenant, graph, relation or key or type, block. The contents of all graphs stay in memory (about 20 bytes for each relation of a graph). A pattern asks them first: graphs and relations without a match are never opened, joins begin at the smallest, `COUNT` is answered from them when the reader sees every label.
- **Rights: per label, not per segment.** The direction was to keep filtered segments for each reader. That multiplies the memory by the readers and is thrown away by each write. Most rows of a graph share a few sets of rights keys. So the one filter judges each label once for a reader (shown, notice, hidden, until when), and a block is read through that verdict. The filter gets a row made of the label alone. A label takes every key that begins with `_` and the listed rights keys; the comparison over generated graphs proves that the filter says the same of the label as of the row. Rows judged by another row (text pieces, records, stewardship, tenant tree) are looked up by number. A withdrawn right changes the key of the verdict and counts at the next question. In the worst case each row has a label of its own; that is the work of today, on the same path.
- **Joins over graphs.** Numbers belong to one graph. A value that goes from one graph to another is looked up by its id once.

### What it gives

| | Now | Expected | Basis |
| --- | --- | --- | --- |
| Import of 257 MiB | 246 s, transaction 116 s, judging 29 s, shown 18 s | 80 to 110 s | sorted packed blocks instead of a tree insert per edge; one verdict per label; to be proven in step 0 |
| Memory of the import | 2,647 MiB | under 1 GiB beside the resident graph | sorting with spilling, no image |
| First count | 24.8 s | under 0.1 s | contents |
| By relation | 20 to 22 s | the entries found | blocks |
| Incident save | about 630 ms | not enough for 25 ms alone | removes the search for the time (69 ms) and the writes per reading; the lane, the checks and the sync to disk remain; step 0 measures what a bare transaction of 200 rows and 100 edges takes |

**R958** needs no other form: a row names the version and the change that wrote it from the start, and bodies, lines and receipts are tables of their own. So R958 can follow without a new load, and code of it is not needed now.

### The other languages

| Today | Then |
| --- | --- |
| `LabelIndex`, `PropertyEqIndex`, JSON path index, edge key index, node id index, visibility index (`medulla-graph-core/src/index.rs`, `graph/core.rs`), `TripleIndex` of a view, column index of SQL (`sql/providers/pushdown_registry.rs`) | go; blocks |
| Kept filtered views, `StoredSource`, right rows, the choice by size | go |
| Views for Cypher, GraphQL, UQL and SQL `nodes`/`edges` | read blocks; GraphView stays for graph algorithms that need the whole graph, built from blocks under the budget |
| Text, vectors, time series, spatial, transitive relations | stay: other kinds of search. They must be complete before a graph is served |
| Index of work items (`open_items.rs`) | same crate. New entries: type and end of the lease; conversation and end time, newest first |
| Rows and topology in `GraphCore` | go last |

### Steps

| Step | Content | Hours | Stands alone |
| --- | --- | --- | --- |
| 0 | Prototype of tables and builder on the 257 MiB file and the incident shape: time, bytes, memory, sync | 3 | decides block size, or stops the plan |
| 1 | Tables, labels, contents, one writer, repair of one graph, private to one crate; every write compared with a build from the rows | 13 | yes, nobody reads them yet |
| 2 | Cache, verdicts, SPARQL on blocks; choice, views and right rows of SPARQL go | 8 | yes |
| 3 | Import by the builder; bound of R747.6 with the default and with 1 GiB | 5 | yes |
| 4 | UQL on blocks; the other languages become doors to it, see the next section | see there | yes |
| 5 | Rows and topology leave `GraphCore`; copies go | 12 | yes |
| | Work items: `states` and end of lease 2, conversation 2; who holds a right or role 3 | 7 | each |

Basis: the flowing evaluator took about 3 hours for 900 lines, the store source about 6 for 1,900 lines, with rounds of 30 minutes. Review and the whole gate add about 4 hours.

**Thrown away:** `StoredSource`, `Choice`, `right_rows`, `stored_rows.rs`, about 1,300 lines. **Kept:** the flowing evaluator and its budget, the end of a request, the places, the generated graphs and questions and both comparisons, `row_beside`, the lane of the import.

**Largest risk:** a row changed and its blocks not. It is not a slow answer but a wrong one. Private tables, one writer, the comparison after every write in tests and a check of one graph at a time in the scrub answer it. Second: small writes rewrite up to six blocks for each edge; step 0 measures it on the save of an incident and on a claim.

### Other places that take a slower or poorer way without saying so

1. Vectors: a cold or small index is answered by comparing every vector (`medulla-semantic-index/src/semantic_ann_query.rs:12`, `semantic_store_ann.rs:50`).
2. SQL nearest neighbours without a matching index compare every row (`medulla-sql/src/sql/mod.rs:49`, `ann_pushdown.rs:41`).
3. SQL filter on a column above the number of indexed columns reads the table (`medulla-sql/src/sql/providers/pushdown_registry.rs:119`), a point read that misses reads it as well (`provider.rs:733`).
4. Properties and JSON paths above a fixed number get no index (`medulla-graph-core/src/graph/core_property_queries.rs:113`, `core_path_queries.rs:73`).
5. A text or time-series leg without its index gives **no rows and no error** (`medulla-exec-incremental/src/exec.rs:82` and `:119`). This is the worst one: a wrong answer.
6. A spatial search builds its index for each question while the kept one is absent or incomplete (`exec.rs:205`, `medulla-h-retrieve/src/secondary_indexes.rs:27`).
7. A write whose changed fields are not known drops all indexes of the graph; the next question builds them (`core_index_changes.rs:95`), and a removal without its old row searches all entries (`index/change_set.rs:140`).
8. A continuous view that can not be kept up to date is computed anew at each read (`medulla-exec-incremental/src/lib.rs:41`, `medulla-h-txn/src/dist_compute.rs:516`, which logs it).
9. A graph algorithm without a kept projection projects the graph anew (`graph/view.rs:133`).
10. The planner uses fixed guesses where it has no counts (`medulla-exec/src/cost.rs:835`); the contents replace them.
11. A list of work items by `metadata_match` reads every row of its kind (KERNEL-R028.10).
12. A stopped run whose connection stays open is worked on until the limit of the request (`medulla/client.py:20227`).
13. After a commit whose change is not listed, the index of justifications is built from a copy of the whole graph (`medulla-epistemic/src/incremental/wakeup.rs:274`); measured 15 s of work after the import.
14. The plan of downtime work reads every row of a graph to find its job types while the label index is cold (`medulla-server/src/downtime.rs`, `plan_from_graph`); measured 10 s after the import.

This list comes from a search for the words of such places and from reading each hit; it may be incomplete.

## One engine behind every query language (design; not built)

**Rule.** UQL is the language of the engine. SPARQL, openCypher, SQL and GraphQL are doors: each has a parser and a lowering to the one plan, and nothing that reads. One plan, one judge of rights, one budget, one cancel, one explanation. Writes stay typed commands (`MEDULLA-DURABLE-KERNEL-R023`).

### What runs today

| Door | Executor | Lines without tests |
| --- | --- | --- |
| UQL | the plan (`medulla-exec`, `medulla-exec-incremental`) over a view | 25,222 |
| SPARQL | its own flowing evaluator over a view or the store | 6,832 and 13,526 in the handler |
| openCypher | its own walk over a view (`cypher/exec.rs`, 7,734 lines) | 14,227 |
| GraphQL | its own resolver over a view | 6,492 |
| SQL | the relational library (DataFusion 54). Our 11,191 lines are its sources, vector and index operators, and caches; 14,813 classify statements | 26,004 |

So SQL has no relational engine of ours. The library parses, plans, joins, sorts and spills. Its sources hand it whole tables in memory.

### Shape

1. **Row.** `RowSet` has named, typed columns already (`MEDULLA-FEDERATED-QUERY-R737`). A variable of a pattern becomes a column with the number of the node. Ids, names and properties are read when a later step or the answer needs them. A SPARQL term is a value with its datatype and language.
2. **Relational part.** The library becomes the inside of the plan: its operators for join, group, window, sort, set and spill run as streams of batches. Its choice of a plan goes. We lower each `Op` to one operator and choose access and join order from the contents. The rules of the library that only give meaning stay: names, types and the turning of a nested query into a join.
3. **Sources.** One leaf reads blocks through the verdict of the reader. One leaf reads user tables and stored logs in pages (`MEDULLA-ENGINE-PARITY-R024`); the relations of the decision log are three of them. One leaf reads foreign sources: each source states what it can take over (filter, projection, limit, sum, join inside the source), the plan hands it over, and the rights of the reader go with it or the work stays here (`MEDULLA-UNIFIED-DATA-PLANE-R006.1`). No leaf collects its rows first, so the limit of 100,000 rows or 64 MiB on a scan goes.
4. **Graph part.** Expand, path, shortest path, reasoning, ranking, belief and the rest stay our operators, over batches.
5. **Once for all doors.** Depth and size are judged on the plan; memory comes from the one pool; a cancel ends the stream. Masks and row filters are a rewrite of the plan. The answer cache is keyed by the plan and the verdict, and errors have one table for each wire.
6. **UQL text.** Every plan can be printed as UQL and parsed back to an equal plan. The explanation of each door shows it.

### Operators: what the plan has and what is missing

| Door | Has | Missing |
| --- | --- | --- |
| all | scan, filter, expand, group, order, skip, limit, union, joins by id, shortest path | several variables in one pattern; a scalar expression with functions; join by columns; distinct |
| openCypher | expand with one relation and a direction | several relations and an open upper bound in a path; `OPTIONAL MATCH` (left join); `WITH` (project and filter); `UNWIND`; `collect`; path values; quantified groups; `CALL` of a procedure as a source |
| SQL | group, order, window over time | window by partition, `HAVING`, `INTERSECT`, `EXCEPT`, nested and recursive queries, `VALUES`, user tables, system relations |
| GraphQL | order and limit | limit for each parent, nesting of rows as a list, cursor as the last key |
| SPARQL | `Op::SparqlBgp`, which runs its own evaluator | left join where an unbound value agrees with any; `MINUS`; path closures; aggregates of typed numbers; `GRAPH` as a column; `CONSTRUCT` as a projection |

The new spellings of UQL, their functions and what differs between the languages stand in [contracts/uql-spellings.md](contracts/uql-spellings.md). Each has one production in the grammar table, one printer arm and one refusal when it is misused.

### Writes

A write statement of openCypher, SQL or GraphQL has two halves. The reading half is a plan. The writing half lowers its rows to typed commands of one `MutationBatch`, with the judgement and the receipt of any other batch. The direct writes into the serving graph (`exec_cypher_write`, `mutation::execute`) go.

### Proof

The executors of today are the comparison: the same generated graphs and questions run through both, and each difference is explained in the row of its door. The generated graphs and questions of the SPARQL comparison are the base, with one generator for each door. Then the old executor is deleted in the same release; there is no switch. After that the plan is compared with a second, slow evaluation in the tests, which knows only nested loops. Bolt drivers, SQL tools and dashboards run as clients in the served tests.

### Order and hours

Basis: 1,900 lines of store source took 6 hours and 900 lines of evaluator 3, rounds included, so about 300 lines an hour. An hour is an hour of one builder.

| Step | Content | Lines | Hours | Needs |
| --- | --- | --- | --- | --- |
| E0 | Trial, which may end the plan: count, relation, join of three and a point question through streams over blocks. Marks: a point question 1 ms or less, a relation of a million 130 ms or less, no copy above the budget | 600 | 3 | step 1 |
| E1 | Row with variables, scalar expression, lowering of each `Op`, leaf over blocks | 3,000 | 10 | E0 |
| E2 | The missing operators and spellings, printer, check of depth on the plan | 2,400 | 8 | E1 |
| E3 | SPARQL as a door | 1,800 | 6 | E2 |
| E4 | openCypher as a door, procedures as sources | 1,800 | 6 | E2 |
| E5 | GraphQL as a door | 900 | 3 | E2 |
| E6 | SQL: leaf over pages, lowering of the analysed statement, system relations | 2,400 | 8 | E1 |
| E6b | Foreign sources as providers: description, renderer with the rights, explanation for each source | 1,200 | 5 | E1 |
| E7 | Writes of three doors as typed commands | 1,200 | 4 | E3 to E6 |
| E8 | Comparisons for each door, clients, deletion of the old executors | 1,800 | 8 | each door |
| | Together | 17,100 | 61 | |

With one builder the order is E1, E2, E3, E4. The grammar table comes before the code of E2, because arbora writes against it.

**A second builder** takes E6 after E1 (`medulla-sql`, `medulla-sql-lang`), then E5 (`medulla-graphql`), and the writes. The first keeps the plan, SPARQL and openCypher. The common files are the plan type and the grammar table, which only the first changes. Two builders need about 37 hours of the clock instead of 61.

**Deleted:** the walk of openCypher (about 7,700), the resolver of GraphQL (about 2,400), the evaluator of SPARQL with its views and choice (about 5,500), the sources and caches of SQL that hold whole tables (about 4,000), together about 19,600 lines.

**Largest risk:** meaning, not speed. An unbound value, a null, a duplicate row and the order of mixed types differ between the four languages. So these four are a property of the operator, set by the door and shown in the text, and each has a comparison of its own. Second: the start of a stream may cost more than a point question may take; E0 decides that before anything is built on it.
### Conditions

Each has a test of its own, before the door that needs it is served.

1. **Rights before expressions.** The leaf gives out only rows that the verdict lets through. The library may hand a filter down only to choose blocks; a filter, function, cast or join key of the question runs on rows after the verdict. Test: a predicate that fails on a hidden row (division by zero, wrong cast, slow function) changes neither answer, error nor count.
2. **One state.** All pages, tables and joins of a statement are read at one version of the store, beside writers and during a fold. How long a read may hold old pages is a named setting. Test: a statement of many pages beside writers that move an amount between two rows.
3. **Reading before writing.** A statement that reads and writes reads the state before its own writes, except where its language says otherwise (`MERGE` sees what it has made). The transactions of SQL over several statements keep what they have today; E6 begins with the list of it.
4. **Spilled files** are sealed, lie in the protected folder of the server, and are gone with the statement and at the next start after a kill.
5. **The library has one version,** pinned with the others. The rules that stay are listed by name. A test compares the list with the rules that run, so a new version that adds one turns it red.
6. **The library is always in.** There is no build in which a door is missing or a second evaluator stays. The size of the wheel and the time of the build are measured before and after.
7. **The explanation and the UQL text** show no value and no name that the reader may not see.
8. **The four differences** (unbound, null, duplicates, order of mixed types) are declared once for each language in the grammar table, and the lowering reads them there.
9. **Two places stay open for the next release.** The choice of a copy by its age enters where the plan chooses a leaf, and the class of the load enters where a statement takes its memory. Their unused files go now.
