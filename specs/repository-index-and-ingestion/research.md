# Research: repository index and ingestion

## R002.651.2 supersession: how it is composed and verified

- Question: how is a supersession composed from existing methods and verified by the engine?
- Decision: no new operation. The producer composes a supersession with `supersession_methods` as an `AddEdge` from new to old fact (`relationship: "supersedes"`, `envelope_id`) paired with a `CompareAndSetNodeFields` on the old fact (`superseded`, `superseded_by`, `superseded_in`) inside one `ApplyChangeEnvelope` batch, so the edge and the mark commit in one transaction.
- Verification: `check_supersessions` runs in `apply_one_change_envelope_inner` under the write lock, refuses a missing old fact as `SUPERSESSION_UNKNOWN_FACT` and an edge or mark without its pair as `SUPERSESSION_UNPAIRED`. A read at an earlier time still returns the old fact through the bitemporal stamps of `MEDULLA-DURABLE-KERNEL-R078`.
- Alternative refused: a second writer for supersession. One writer commits every observation through the mutation gateway.

## R002.651.3 dead letter: where a redrive requeues its items

- Question: given which queue methods are built, where does a dead-letter redrive requeue its items?
- Decision: dead letters are rows of the jobs-store table `TASK_DEAD_LETTERS`, written by the ingest ack path of `MEDULLA-INGEST-WORKER-R001.9` in the same commit as the failed transition. `DeadLetterRedrive{item_ids}` resets each named job to `Submitted` and deletes its row in one jobs.redb transaction; a named item that is not parked refuses the whole call as `DEAD_LETTER_UNKNOWN_ITEM`.
- Alternative refused: a separate dead-letter store. The parked item is graph state and needs no second store.

## Code graph: capability comparison and decisions (R803 to R811, R006.7, R602.7)

Source: a capability survey of an open-source code-graph indexer (MIT licence, property-graph store, tool server for coding agents), read as untrusted data on 2026-12-04. The survey names no product here by design; the dated source notes live outside the repository.

- Surveyed capabilities, part 1: the tool parses 16 languages with syntax trees. A semantic second pass covers two of them. It embeds symbols with a code-trained model. Search fuses lexical and vector ranks.
- Surveyed capabilities, part 2: it traverses callers and impact. It answers agents in a compact form. It reads the shortest path between two symbols. It reports the impact of a diff.
- Surveyed capabilities, part 3: it re-resolves from a git diff plus a reverse-dependency closure. A test compares the result with a full index. Placeholder nodes for other repositories heal later.
- Surveyed capabilities, part 4: it joins an HTTP call to its route. It writes data-access edges for ORM and SQL. It keeps an image-keyed deployment tier. It records commit and pull-request provenance on opt-in. An agent benchmark grades key facts.
- Already matched or exceeded here (no row needed): about 35 grammars (`MEDULLA-REPO-INGEST-R010`). Rung-ranked edges with overwrite protection (`R600.2`). Test, pattern and feature entities (`R600`). A commit and change-coupling graph (`R601`).
- Also matched or exceeded: structure fingerprints (`R603`) and a branch-aware index (`R006.5`). Revision-bound code maps (`R006.3`) exist. Caller, callee and hub reads exist (`MEDULLA-FEDERATED-QUERY-R654`). Tenant scoping and the link from code to specification rows (`R009`) also exist.
- Gaps filed as rows: symbol embeddings and fused search (`R803`). Change impact (`R804`). Healing across repositories (`R805`). HTTP and table seams (`R806`). Compiler-grade edges (`R807`). Symbol-level history (`R808`).
- More gap rows: a maintained index (`R809`). Compact answers (`R810`). Delta equals full (`R006.7`). An image hub (`R602.7`). Graded questions (`R811`). A path stage in UQL (`MEDULLA-FEDERATED-QUERY-R754`).
- How this engine goes further: each node is the same typed node that other sources write. A table comes from the SQL connector. A service comes from the inventory. A pull request comes from the repository host. So one query joins code, specification rows, runs and tickets.
- Further advantages: reads run under tenant scope. Ingest is durable and replay-safe. A symbol reaches its governing row, its test and its commits.

### Decision: search is a `Uql` query, not a new method

- Question: does fused code search need a served method?
- Decision: no. `Op::FuseRrf` and `TRAVERSE` already exist. The missing piece is the producer of symbol embeddings, so `R803.1` adds only that.
- Alternative refused: a `CodeSearch` method. It adds a per-question read operation and a second ranker.

### Decision: path is a UQL stage, not a code method

- Question: where does a shortest path between two symbols live?
- Decision: a `PATH` stage in UQL (`MEDULLA-FEDERATED-QUERY-R754`). It serves every relation, so a code path, a lineage path and a dependency path use one walker.
- Alternative refused: a code-only path read beside `CodeContext`.

### Decision: the engine reads a symbol index, it does not run indexers

- Question: how do compiler-grade edges arrive?
- Decision: a producer sends the open symbol-index bytes with `IndexRepository`; the engine reads definitions, ranges and implementation relations (`R807`). Indexers run in the producer, never in the engine.
- Alternative refused: an engine-side language-server client. It adds a second process model and no engine-owned fact.

### Findings that bear on the rows

- The served reads rebuild the symbol view by enumerating every node of the caller's core (`code_sites`, `crates/medulla-handler-query-read/src/query/code_context.rs:145`). The existing bench measures only the walk after that view exists. `R809` closes the difference with an end-to-end budget.
- Waiting references already exist as `unresolved:<repo>:<name>` buckets (`crates/medulla-compute/src/parser/resolve.rs:271`), used by the changeset path. No row heals them across repositories at index time. `R805` does.
- Symbols already carry MinHash signatures (`similarity_bands`, `resolve.rs:178`). No spec row serves near-duplicate code. Left as a follow-up row once `R803` lands.
- The delta path reuses parse artifacts (`R006.4`) but no row states that unchanged callers re-resolve. `R006.7` states it and binds an equivalence test.
- Live-database schema ingestion is a connector concern (`CONN-` rows); `R806.2` only fixes the join key so code and schema meet in one table node.
- Viewer, graph explorer and city views belong to the UI repositories and read through arbora. No medulla row.

## Verification-run artifacts: open questions

A verification run emits structured outputs: an obligation list, audit-log entries and
request bindings. No row specifies their ingest, because each candidate row left its caller
chain, its refusal codes and its first output format unnamed. These questions must have a
named decision before any row is filed.

- Q-1: Which served method carries an artifact batch? Candidates are `Method::SourceIngest`
  and `Method::IndexRepository` (`MEDULLA-REPO-INGEST-R002`). A second ingest route is
  refused.
- Q-2: Which output format is the first declared integration surface? One declared
  structural extractor serves each format, on the SQL extractor precedent
  (`crates/medulla-compute/src/parser/tree_sitter_sql.rs`). A silent plain-text fallback is
  refused.
- Q-3: Which refusal codes of the one taxonomy cover a malformed artifact, an unsupported
  format and a partly ingested batch?
- Q-4: Which ontology module holds the obligation, audit-entry and binding classes, and
  which run digests key them?
- Q-5: Which row owns the mapping from a source symbol to a formal declaration? Two homes
  exist: the `:formalizes` edge of `MEDULLA-DECISION-ENGINE-R652.12` and the corpus mapping
  of `MEDULLA-REPO-INGEST-R012.3`. A third home is refused.
- Q-6: Does an artifact batch fit the ingest commit budget of `MEDULLA-REPO-INGEST-R008`,
  or does it need its own measured budget?

Fixed constraints for any future row: the engine never runs a verification toolchain; a
failing or `sorry`-bearing audit entry never grants proven standing, which stays with
`MEDULLA-LEAN-JUSTIFICATION-R007` and `MEDULLA-DECISION-ENGINE-R652.11`; a binding whose
target is absent records the unresolved-binding marker. The gate discipline for such tests
(known-bad halves, an empty universe refuses) is a gate rule, so pipelines owns it.

## Grounding

- Callers: `crates/medulla-handler-query-read/src/query/code_context.rs:361` (`handle_code_context`), `:257` (`handle_code_navigation`), `:145` (`code_sites`); `crates/medulla-handler-query/src/query/dispatch.rs:66`; `crates/medulla-handler-ingest-repository/src/repository_index/enrich.rs:579` (`run_after_commit`).
- Parsers: `crates/medulla-compute/src/parser/resolve.rs:327` (`resolve`), `:271` (`unresolved_buckets`); `crates/medulla-compute/src/parser/tree_sitter.rs`.
- Enrichment: `crates/medulla-enrich/src/code.rs:226` (`EdgeSet::apply`), `crates/medulla-enrich/src/history.rs:224`, `crates/medulla-enrich/src/links.rs:188`.
- Existing rows: `MEDULLA-REPO-INGEST-R006.3`, `R006.4`, `R009`, `R600.2`, `R601.2`, `R602.2`, `R603.2`; `MEDULLA-FEDERATED-QUERY-R654.2`, `R654.4`, `R654.8`, `R650.1`; `MEDULLA-SCM-R005.2`, `MEDULLA-SCM-R006`.
- Cross-repository rows: `ARBORA-OPS-R987` and `ARBORA-HARNESS-PLUGINS-R019`, bound by `contracts/arbora-code-intelligence.md`.
- Skill binding read: `crates/medulla-handler-decide-learning/src/decide/stat_task_plan_hi.rs:38` calls `check_skill_binding` at `crates/medulla-handler-decide-policy/src/decide/stat_task_plan.rs` (`MEDULLA-REPO-INGEST-R002.1.3`).
- Staleness function: `crates/medulla-ingestion-types/src/skill_plan.rs:59` (`skill_binding_stale`).
- Hydration binding: `crates/medulla-handler-ingest-changeset/src/ingest_readback.rs` (`bind_hydration_run`, `MEDULLA-REPO-INGEST-R002.101`).
- Supersession check: `crates/medulla-handler-graph/src/supersession_admission.rs:33` (`MEDULLA-REPO-INGEST-R002.651.2`).
- Dead-letter store: `crates/medulla-jobs/src/store/task_queue.rs:335` and `:374` (`MEDULLA-REPO-INGEST-R002.651.3`).
- Conformance: `crates/medulla-mining/src/mining/process_mining.rs:157` and `crates/medulla-handler-mining/src/mining/process.rs:230` (`MEDULLA-REPO-INGEST-R002.651.4`).
- Code health read: `crates/medulla-handler-query-read/src/query/code_context.rs:394` (`MEDULLA-REPO-INGEST-R700.3`).
- Document sections: `crates/medulla-handler-ingest-changeset/src/web_ingest.rs` and `crates/medulla-document/src/processing.rs:538` (`MEDULLA-REPO-INGEST-R652.3`).
- File fingerprints: `crates/medulla-handler-ingest-repository/src/repository_index/enrich/fingerprint.rs:32` (`MEDULLA-REPO-INGEST-R603.3`).
- Throughput method: declared at `crates/medulla-protocol-types/src/protocol/method/method_10.rs:328`, not yet served (`crates/medulla-server-auth/src/access/read_classification.rs:946`).
- Parse verdicts: `crates/medulla-compute/src/parser/tree_sitter.rs:223` (`parse_failed`, `MEDULLA-REPO-INGEST-R012.1`).
- Declared relationship endpoints: `crates/medulla-handler-ingest/src/source_ingestion.rs:2929` refuses an absent endpoint (`MEDULLA-REPO-INGEST-R012.3`).

## Assumptions

- A-1: `end_line` is present on every indexed symbol. Status: resolved-by-fact `crates/medulla-compute/src/parser/tree_sitter.rs:954`. Decision: diff-to-symbol mapping reads `line` and `end_line`.
- A-2: Symbol ids stay stable when only a line moves. Status: decided D-2. Decision: `MEDULLA-REPO-INGEST-R006.7` states the requirement and binds the test. A failing test sends the implementer to the id derivation in `tree_sitter.rs`.
- A-3: The semantic index accepts a new label without a schema change. Status: decided D-1. Decision: `R803.1` registers `code_symbol` through the existing label table.

## Alternatives

- Embed whole files. Rejected: low signal, and over the model window.
- Heal references on read. Rejected: every read repeats the join, and tenants cannot prove the join.
- Run language indexers inside the engine. Rejected: see the decision above.

## Gap sweep

- crud: MEDULLA-REPO-INGEST-R803.1
- consumers: MEDULLA-REPO-INGEST-R804.2
- config: MEDULLA-REPO-INGEST-R803.1
- docs: n/a: the rows, the plan and this file document the change, and the quickstart is unchanged
- observability: MEDULLA-REPO-INGEST-R810
- security-privacy: MEDULLA-REPO-INGEST-R804.2
- performance: MEDULLA-REPO-INGEST-R809
- deploy: n/a: the rows add no service, no image and no deployment setting
- non-goals: n/a: viewers, graph explorers and live-database schema ingestion belong to other repositories

## Contradictions

- same-repo: none found against the rows of this repository after `MEDULLA-REPO-INGEST-R601.2` and `MEDULLA-REPO-INGEST-R603.2`
- cross-repo-index: none found with `pipelines-hook spec-id-index`; `ARBORA-OPS-R987` and `ARBORA-HARNESS-PLUGINS-R019` consume these rows
- constitution: C-2 below, against article R-III
- ecosystem-boundaries: none found; medulla owns ingest, storage and query, and arbora owns the served tools
- C-2: Article R-III asks every row for a latency budget, a memory budget and a benchmark. Model, refusal and evidence rows state none. Resolution: decided D-5.
- C-3: `MEDULLA-REPO-INGEST-R002.1.3` named `stat_task_plan.rs::plan_of_request` as the reader. The code reads in `check_skill_binding`. Resolution: resolved `crates/medulla-handler-decide-policy/src/decide/stat_task_plan.rs`.
- C-4: `MEDULLA-REPO-INGEST-R012.3` named no refusal code for a binding to an absent declaration. Resolution: decided D-6.
- C-5: `MEDULLA-REPO-INGEST-R004` names `SeriesDefine` with many sources. The code serves `TsDefineSeries` with one source and keeps lineage in the receipt. Resolution: decided D-7.
- C-6: `MEDULLA-REPO-INGEST-R005` asks for group-committed nonces. The ledger keeps a memory window and checks only non-mutating requests. Resolution: decided D-7.
- C-7: `MEDULLA-REPO-INGEST-R007` puts `REPOSITORY_BATCH_TOO_LARGE` on `SourceIngest`. Only the `IndexRepository` write-set runs `check_commit_budget`. Resolution: decided D-7.
- C-8: `MEDULLA-REPO-INGEST-R008` says the detail names bytes and items. The code names the operation count only. Resolution: decided D-7.
- C-9: `MEDULLA-REPO-INGEST-R009.1` promises a collision receipt. The code overwrites one blob per triple and emits no receipt. Resolution: decided D-7.
- C-10: `MEDULLA-REPO-INGEST-R009.2` names an edge id holding `relation_type`. The code dedupes by triple and stores a `relationship` property. Resolution: decided D-7.
- C-11: `MEDULLA-REPO-INGEST-R010` names a custom DreamMaker extractor. The code uses a grammar in `tree_sitter_grammars_extended.rs`. Resolution: decided D-7.
- C-12: `MEDULLA-REPO-INGEST-R602.4` returns ties for review. The hook counts ties and discards them. Resolution: decided D-7.
- C-13: `MEDULLA-REPO-INGEST-R700.2` names a time budget, and `R700.5` names a stored record. The code counts steps and returns findings unstored. Resolution: decided D-7.
- C-14: `MEDULLA-REPO-INGEST-R801` refuses one edge set on a layer cycle. The code refuses the whole batch with `LAYER_CYCLE`. Resolution: decided D-7.
- C-15: `MEDULLA-REPO-INGEST-R006.6` names queue `ingest-general` and the engine principal. The code uses queue `ingest` and a captured service principal. Resolution: decided D-7.
- C-16: `MEDULLA-REPO-INGEST-R006.2`, `R006.4` and `R602.3` name functions that exist without a served caller. Resolution: decided D-8.
- C-17: the benches of `MEDULLA-REPO-INGEST-R600.6`, `R601.6`, `R602.6` and `R700.6` call worker functions directly. They do not enforce every stated budget. Resolution: decided D-7.
- C-18: `MEDULLA-REPO-INGEST-R002.651.3` store functions take a tenant argument the row omits. Resolution: decided D-7.
- C-1: `MEDULLA-REPO-INGEST-R804.1` first said the closure walks `uses` and `implements`, but the code context read walks `calls` only. Resolution: decided D-3. The closure walks `calls`.

## Decisions

- D-1: `MEDULLA-REPO-INGEST-R803.1` registers the `code_symbol` label through the existing label table.
- D-2: `MEDULLA-REPO-INGEST-R006.7` states stable symbol ids and binds the test. A failing test points to the id derivation.
- D-3: the change-impact closure walks `calls` only, as the code context read does.
- D-4: test-spec levels follow each row's first test. A rollup closes through its children.
- D-5: each family's hot-path row carries the budgets and the benchmark for its siblings. Those rows are `MEDULLA-REPO-INGEST-R600.6`, `R601.6`, `R602.6`, `R603.6`, `R652.6`, `R002.655` and `R700.6`.
- D-6: a Lean binding rides the declared relationships of `SourceIngest`. An absent endpoint refuses `SOURCE_RELATIONSHIP_ENDPOINT_UNKNOWN`, as the code does today.
- D-7: the readiness clauses state what the code does today. The row text keeps the specified target. The delivering change builds the target or amends the row.
- D-9: the Lean fixture submits each bound declaration as a source record, because the endpoint check reads only `SourceIngest` nodes. An index-only symbol node would refuse as unknown.
- D-8: the unwired functions stay open build work. Their rows keep the served caller chain as the target.

## Review

- Author: the authoring agent of the medulla spec lane
- Reviewer: an independent read-only review agent; crate-split pass by independent-review-split-B
- Author: spec-readiness author agent RII
- Reviewer: spec-readiness reviewer agent RIV
- R-1: line citations for `handle_uql`, `execute`, `dispatch_query_family` and `route_repository_index` were stale. Closed by: MEDULLA-REPO-INGEST-R805.1
- R-2: `Op::FuseRrf` and `SemanticStore` were cited in the wrong files. Closed by: MEDULLA-REPO-INGEST-R803.1
- R-3: new error codes and knobs were unmarked or said to exist. Closed by: MEDULLA-REPO-INGEST-R807
- R-4: healing named relations that carry no rung. Closed by: MEDULLA-REPO-INGEST-R805.1
- R-5: the image node had no named class or writer. Closed by: MEDULLA-REPO-INGEST-R602.7
- R-6: the closure edge set and the new wire fields were loose. Closed by: MEDULLA-REPO-INGEST-R804.1
- R-7: the index cache named a crate that cannot read the graph core. Closed by: MEDULLA-REPO-INGEST-R809
- R-8: test levels and rollup test names did not match the rows. Closed by: decided D-4. Test-spec levels follow each row's first test, and a rollup says it closes through its children.
- R-9: R006.2 described a worker that does not call `regularize` yet; the row now states what is built. Closed by: MEDULLA-REPO-INGEST-R006.2
- R-9: R012.3 refused only the unknown endpoint, but the code also refuses SOURCE_RELATIONSHIP_ENDPOINT_TYPE_MISMATCH and SOURCE_RELATIONSHIP_ENDPOINT_WITHDRAWN (source_ingestion.rs:2909-2970). Closed by: MEDULLA-REPO-INGEST-R012.3
- R-10: the unknown-endpoint check reads only SourceIngest nodes, so a declaration known only to IndexRepository would refuse. Closed by: decided D-9
- R-11: R006.1 said the method variant and descriptor were new, but both exist, and the method refuses METHOD_NOT_YET_SERVED. Closed by: MEDULLA-REPO-INGEST-R006.1
- R-12: R006.2 claimed REEMBED_SUPERSEDED as a refusal, but no code returns it, and the pure function never can. Closed by: MEDULLA-REPO-INGEST-R006.2
