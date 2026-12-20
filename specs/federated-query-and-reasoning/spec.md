# MEDULLA-FEDERATED-QUERY — Federated query, search, and reasoning

Part: eg.query — Query and Reasoning

| Field | Value |
|---|---|
| Stable ID | `federated-query-and-reasoning` |
| Owner | Medulla |
| Primary interfaces | UQL, SQL, SPARQL, OBDA, search, `REASON`, `EXPLAIN`, `PROFILE` |

## Outcome and scope

An authenticated caller can express graph, relational, RDF, time series, search, numerical and foreign-source reads through typed, bounded query surfaces. Execution preserves snapshot, authorization, proof and result semantics whether work runs in the local engine or at a permitted foreign source. The caller can inspect which fragments ran remotely, which residuals ran locally, and which budgets or freshness conditions constrained the result. Reasoning and search use Medulla-owned canonical schema and index generations, including after replay and restart. Semantic-index reconciliation may tombstone missing sources only after an authoritative complete-snapshot proof; an interrupted or partial scan retains previous live entries (MEDULLA-FEDERATED-QUERY-R007).

This contract covers query language and planner semantics, federation optimization, SPARQL/OBDA execution, semantic index/query behavior, reasoning correctness, and query-visible numerical operators. The [unified-data-plane](../unified-data-plane/spec.md) contract owns source registration, dialect adapters, change capture, live/accelerated routing, and virtual-graph mapping approval. This contract consumes its owner-scoped source identity, capability, watermark, and approved mapping; it must not create a second registry or bypass source policy.

Application prompts, agent orchestration, connector certification, UI presentation, and autonomous model training are outside this owner contract. Natural language may produce a *previewed* typed UQL candidate; no unreviewed natural-language text is executed as authority. A learned relevance score never grants access. Mutating foreign SQL through UQL or an implicit attached-source write path is forbidden.

## User Scenarios & Testing

### User Story 1 - Correct and safe federated read (Priority: P1)

A contributor runs one read-only query across local and foreign sources and gets the same rows whether work runs locally or at a permitted source. The reason is trust: an optimization must never change an answer or widen access.

**Independent test**: run the optimized and full-fetch oracle on the same fixture (`MEDULLA-FEDERATED-QUERY-R020` to `MEDULLA-FEDERATED-QUERY-R054`).

**Acceptance scenarios**:

1. **Given** equal native and optimized UQL, SPARQL and OBDA queries on one permitted fixture, **When** both run, **Then** the ordered results match, including duplicate RDF values, nulls, timestamps and typed numerics.
2. **Given** a malicious URL, DSN, redirect, private destination, credential-bearing inline spec or over-budget query, **When** a tenant submits it, **Then** a stable typed refusal returns with no partial rows and no secret in the trace.
3. **Given** a permitted query, **When** the caller runs `EXPLAIN` and `PROFILE`, **Then** the canonical and optimized plans show remote fragments, residual operators, route and freshness, and observed rows, time and budget use.

### User Story 2 - Bounded retrieval and context (Priority: P1)

An agent harness asks for evidence in bounded rounds and receives a verdict it can apply. The reason is that the engine, not the harness, owns the stop rule and the evidence count.

**Independent test**: send `Method::RetrievalRound` with each part (`MEDULLA-FEDERATED-QUERY-R081.11`).

**Acceptance scenarios**:

1. **Given** a plan that returns fewer rows than the rule needs, **When** the round runs with a round limit, **Then** the verdict is `insufficient` with the declared repair, and the last round returns `Stop`.
2. **Given** a `Strict` fallback and an insufficient verdict, **When** the answer mode is chosen, **Then** the engine abstains and returns no extractive answer.
3. **Given** a context request with a token budget, **When** a bundle compiles, **Then** the bundle fits the certified budget and lists its sources.

### User Story 3 - Durable semantic read and sound reasoning (Priority: P2)

An analyst reads search, ANN, proof and ontology results that only use generations the caller may see. The reason is correct answers after restart or while an index rebuilds.

**Independent test**: restart a server mid-backfill and replay (`MEDULLA-FEDERATED-QUERY-R001` to `MEDULLA-FEDERATED-QUERY-R009`, `MEDULLA-FEDERATED-QUERY-R607` to `MEDULLA-FEDERATED-QUERY-R608`).

**Acceptance scenarios**:

1. **Given** a crash during an index backfill, **When** the server restarts, **Then** the previous valid generation serves or a correct fallback runs, never a stale row.
2. **Given** a corpus with a disjointness violation, **When** the reasoner runs under its derivation budget, **Then** the result is a bounded consistency verdict with premises, with no stack overflow.
3. **Given** an argument map, **When** a caller evaluates it, **Then** grounded and preferred extensions return, with a certified gap when the node budget runs out.

### User Story 4 - Governed sources and masked reads (Priority: P2)

A governance owner approves source queries, masks and access checks once. The reason is that every caller reads under the same rules.

**Independent test**: run the served masking and approval journeys (`MEDULLA-FEDERATED-QUERY-R085`, `MEDULLA-FEDERATED-QUERY-R703`, `MEDULLA-FEDERATED-QUERY-R706`, `MEDULLA-FEDERATED-QUERY-R722`).

**Acceptance scenarios**:

1. **Given** a column with a mask tag, **When** two callers read it over SQL and UQL, **Then** the masked caller sees the masked value and the explain output lists the policy.
2. **Given** an approved source query, **When** the binding, authority or revision changes, **Then** verification refuses.
3. **Given** a connector data resource, **When** a pack imports, **Then** it registers as a virtual-graph source with an approval gate.

### User Story 5 - SPARQL update, stored queries and live artifacts (Priority: P3)

A caller updates named graphs, keeps stored results and refreshes live artifacts. The reason is that a failed refresh must never lose the prior value.

**Independent test**: run the served update and refresh journeys (`MEDULLA-FEDERATED-QUERY-R701`, `MEDULLA-FEDERATED-QUERY-R707`, `MEDULLA-FEDERATED-QUERY-R708`).

**Acceptance scenarios**:

1. **Given** a SPARQL update sent as `Method::ApplyMutation` with event type `SPARQL_HTTP_UPDATE_EVENT`, **When** the third operation fails, **Then** the store is unchanged.
2. **Given** a live artifact whose source is unreachable, **When** a refresh runs, **Then** the prior data and version stay and an error record is written.

### User Story 6 - Free reasoning over stored, connector and virtual data (Priority: P1)

A person attaches an ontology to a graph and asks questions. Every answer already includes what the ontology entails, over connector records and over virtual graphs alike, and each answer row explains itself down to the rule and the source record. The reason is that reasoning must not need reasoning code.

**Independent test**: run the served entailment, provenance and explanation journeys (`MEDULLA-FEDERATED-QUERY-R941.7`, `MEDULLA-FEDERATED-QUERY-R943.5`, `MEDULLA-FEDERATED-QUERY-R944.5`).

**Acceptance scenarios**:

1. **Given** an attached ontology with a property chain and a key, a bound virtual graph and ingested connector records, **When** a query asks for the chained property, **Then** the answer holds the entailed row under the default regime and no row with `entailment: asserted`.
2. **Given** that answer, **When** the caller explains it by reference, **Then** the explanation names the OWL 2 RL rules used, the connector record and the virtual source row.
3. **Given** an overlay larger than its bound, **When** the query runs, **Then** it refuses `QUERY_BUDGET_EXCEEDED` and returns no partial rows.

### Edge Cases

- A source reports an `Inexact` filter, lacks top-N, or errors on a batch: an exact local residual runs and the fallback is bounded.
- A watermark is missing or stale: the foreign cache is bypassed.
- A selection has fewer chunks than requested: dual-low chunks are still rejected.
- An update needs a `LOAD` from a private address: the shared outbound guard refuses and the store is unchanged.
- A graph exceeds the validation node budget: the report states a gap, never a clean pass.

### Assumptions

- Foreign sources are read in place; the one engine store holds all facts.
- The harness and the SDK own model calls and connector transports; this engine runs no model.
- Arbora serves the methods of this spec as operations and adds no handler.
- Integrity shapes of `VALIDATE SHAPE` extend the one SHACL `Op::ValidateShape` stage; the retrieval-quality verdict consumer is `MERISTEM-HARNESS-CYCLE-R079`.

## Functional requirements and success criteria

- FR-001 One read-only UQL method with typed parameters and an exhaustive round trip (`MEDULLA-FEDERATED-QUERY-R020`).
- FR-002 Pushdown only when a source capability proves it sound, with an exact local residual (`MEDULLA-FEDERATED-QUERY-R045`).
- FR-003 Outbound access bound to a grant and the shared outbound guard (`MEDULLA-FEDERATED-QUERY-R052`).
- FR-004 Retrieval verdicts with a round limit, repair order and fallback policy (`MEDULLA-FEDERATED-QUERY-R081`).
- FR-005 Search and index reads that filter tenant and clearance before truncation (`MEDULLA-FEDERATED-QUERY-R078`).
- FR-006 Bounded, proof-carrying reasoning and argument analysis (`MEDULLA-FEDERATED-QUERY-R001`, `MEDULLA-FEDERATED-QUERY-R700`).
- FR-007 Approved immutable source queries for bounded connector execution (`MEDULLA-FEDERATED-QUERY-R085`).
- FR-008 SPARQL update through `Method::ApplyMutation` with one atomic batch (`MEDULLA-FEDERATED-QUERY-R707`).
- FR-009 Entity retrieval returns the source passages that state each returned fact (`MEDULLA-FEDERATED-QUERY-R653.11`, `MEDULLA-FEDERATED-QUERY-R653.12`).
- FR-010 Every declared graph-data-science procedure is reachable in the full build (`MEDULLA-FEDERATED-QUERY-R946`).
- FR-011 The served algorithm catalog holds at least seventy distinct kernels, each with a stream mode, an estimate mode and a golden digest (`MEDULLA-FEDERATED-QUERY-R947`).
- FR-012 Every graph procedure and six native algorithm methods run in one of five modes, and a write is one atomic batch (`MEDULLA-FEDERATED-QUERY-R948`).
- FR-013 Analytics projections are compressed sparse rows with a 20-bytes-per-edge bound (`MEDULLA-FEDERATED-QUERY-R949`).
- FR-014 Six standard graph algorithms validate against pinned reference outputs and publish throughput in a receipt (`MEDULLA-FEDERATED-QUERY-R950`).
- FR-015 A committed vector delta is searchable at once through a merge with the main index, bounded by a cap with backpressure (`MEDULLA-FEDERATED-QUERY-R951`).
- FR-016 Distributed algorithm jobs run on per-shard partitions that exchange boundary messages, for six algorithms (`MEDULLA-FEDERATED-QUERY-R952`).
- FR-017 Embedding runs pipelined with bounded in-flight work, refuses to fall back silently in the served profile, and reports throughput (`MEDULLA-FEDERATED-QUERY-R953`).
- FR-011 Every read answers under the request graph's attached schema over stored and virtual triples, with OWL 2 RL and SHACL triple rules and no request-side reasoning code (`MEDULLA-FEDERATED-QUERY-R941`, `MEDULLA-FEDERATED-QUERY-R942`).
- FR-010 Every entailed answer explains to its rules, premises and source records, and a natural-language answer explains by reference (`MEDULLA-FEDERATED-QUERY-R943`, `MEDULLA-FEDERATED-QUERY-R944`, `MEDULLA-FEDERATED-QUERY-R945`).
- SC-001 Optimized and full-fetch results are equal on every conformance fixture (`MEDULLA-FEDERATED-QUERY-R046`).
- SC-002 Every refusal path returns a stable typed code with unchanged durable state (`MEDULLA-FEDERATED-QUERY-R054`).
- SC-003 Every row meets the latency and memory budget named by its benchmark (`MEDULLA-FEDERATED-QUERY-R081.11`).
- SC-004 A failed live-artifact refresh keeps the prior value in every served test (`MEDULLA-FEDERATED-QUERY-R701`).
- SC-005 31 of 31 declared `gds.*` procedures answer in the full build, and the reachability gate fails when a declared one is unregistered (`MEDULLA-FEDERATED-QUERY-R946`).
- SC-006 The registry gate reports at least 70 served kernels, each with a served test and a reproducible digest for one seed (`MEDULLA-FEDERATED-QUERY-R947`).
- SC-007 Estimate bytes_max lies within 1.0 to 1.25 times measured peak resident bytes on five graph shapes at 1,000,000 edges, and no kill leaves a partial property column (`MEDULLA-FEDERATED-QUERY-R948`).
- SC-008 A 10,000,000-edge projection uses at most 20 bytes per edge, and PageRank for 20 iterations runs at least 3 times faster than the nested layout (`MEDULLA-FEDERATED-QUERY-R949`).
- SC-009 All six algorithms validate on the XS and S classes, PageRank reaches 25,000,000 EVPS on S, and one M-class dataset completes within 20 minutes and 32 GiB per algorithm (`MEDULLA-FEDERATED-QUERY-R950`).
- SC-010 Write-to-visible is at most 50 ms at p95 at 100 inserts per second, and a 50,000-vector delta keeps recall@10 within 0.01 of an exact merge (`MEDULLA-FEDERATED-QUERY-R951`).
- SC-011 Six algorithms on a 3-node cluster with 10,000,000 edges equal single-node results, use at most 45 percent of single-node peak memory per node, and run PageRank in at most 1.6 times single-node time (`MEDULLA-FEDERATED-QUERY-R952`).
- SC-012 Against a 2,000 chunks per second stub the worker sustains 1,600 chunks per second with at most 512 queued, and a stall trips backpressure within 5 s (`MEDULLA-FEDERATED-QUERY-R953`).
- SC-005 The fixture question returns its entailed row under the default regime, no row without the schema, and an explanation naming both source records (`MEDULLA-FEDERATED-QUERY-R944.5`).

## Normative requirements

| ID | Requirement | Stable obligations |
|---|---|---|
| FQR-01 | Retain one read-only UQL text method. Grammar, canonical printer, dispatch table and generated language reference derive from one grammar. Every supported operation round-trips. Unsupported feature/build yields a typed error. Typed `$param` values bind only in value positions. Unbound, unused and mismatched values fail. `DecideText` consumes this lexer under its own decision contract. | MEDULLA-FEDERATED-QUERY-R020–MEDULLA-FEDERATED-QUERY-R026, MEDULLA-FEDERATED-QUERY-R058 |
| FQR-02 | Support graph traversal direction, edge predicates, named `LET`/`FROM`/`JOIN` subplans, named score channels, proof requests, `VALIDATE SHAPE`, KnowledgeSet, per-stage `EXPLAIN`/`PROFILE`, and explicit result/traversal budgets. UQL is read-only on a shared snapshot; graph-free SQL and log-search SQL are independently read-only. | MEDULLA-FEDERATED-QUERY-R005, MEDULLA-FEDERATED-QUERY-R006, MEDULLA-FEDERATED-QUERY-R015, MEDULLA-FEDERATED-QUERY-R021, MEDULLA-FEDERATED-QUERY-R022, MEDULLA-FEDERATED-QUERY-R023, MEDULLA-FEDERATED-QUERY-R024, MEDULLA-FEDERATED-QUERY-R028 |
| FQR-03 | The optimizer may push projection, exact filters, top-N, aggregates, same-source joins and batched keys only when a source capability proves that operation sound. Keep an exact local residual for unsupported/inexact operations. Optimized execution must match the full-fetch oracle; there is no silent first-page, top-k or budget truncation. | MEDULLA-FEDERATED-QUERY-R038–MEDULLA-FEDERATED-QUERY-R042, MEDULLA-FEDERATED-QUERY-R044–MEDULLA-FEDERATED-QUERY-R048, MEDULLA-FEDERATED-QUERY-R050–MEDULLA-FEDERATED-QUERY-R053, MEDULLA-FEDERATED-QUERY-R055 |
| FQR-04 | Bind every remote fragment to an owner-scoped grant, pinned outbound target, read-only query validation and shared SSRF policy. Use per-query limits for requests, rows, bind keys and elapsed time. Refuse a `RequiresKeys` full scan; redact credentials and untrusted labels from trace, logs and errors. | MEDULLA-FEDERATED-QUERY-R013, MEDULLA-FEDERATED-QUERY-R014, MEDULLA-FEDERATED-QUERY-R043, MEDULLA-FEDERATED-QUERY-R047, MEDULLA-FEDERATED-QUERY-R054 |
| FQR-05 | Key foreign caches by source identity, owner salt, canonical request and fresh source watermark. Missing/stale watermark disables the hit. Learned cardinality estimates carry sample count and provenance; registration-time probes and rate limits cannot bypass budget or policy. | MEDULLA-FEDERATED-QUERY-R017, MEDULLA-FEDERATED-QUERY-R018, MEDULLA-FEDERATED-QUERY-R048, MEDULLA-FEDERATED-QUERY-R049 |
| FQR-06 | OBDA evaluates approved named virtual graphs with per-predicate scan groups, sound constant and semi-join reduction, typed SQL rendering and direct pushed solutions where sound. SPARQL `SERVICE` bind joins preserve multivalued RDF answers and use the same outbound guard. Iceberg pruning occurs after provider filters/projection/limit are known. | MEDULLA-FEDERATED-QUERY-R042, MEDULLA-FEDERATED-QUERY-R046, MEDULLA-FEDERATED-QUERY-R050, MEDULLA-FEDERATED-QUERY-R051, MEDULLA-FEDERATED-QUERY-R055; interface to MEDULLA-UNIFIED-DATA-PLANE-R005–MEDULLA-UNIFIED-DATA-PLANE-R007 |
| FQR-07 | Text/vector and edge-native search filter tenant, purpose and RLS *before* candidate truncation. Mixed traversal plus vector continues candidate generation until `k` permitted matches or returns a typed shortfall. Index create/backfill/activate/drop is fenced and durable; unavailable generations use a correct fallback. Graph reopen uses restored index state or a bounded rebuild, with a typed partial-materialization state until reads are safe. | MEDULLA-FEDERATED-QUERY-R059, MEDULLA-FEDERATED-QUERY-R008, MEDULLA-FEDERATED-QUERY-R009, MEDULLA-FEDERATED-QUERY-R035, MEDULLA-FEDERATED-QUERY-R036, MEDULLA-FEDERATED-QUERY-R039, MEDULLA-FEDERATED-QUERY-R040 |
| FQR-08 | Canonical Medulla GraphSchema and ontology generations drive proof and reasoning. EL/RL and tableau agree on consistency, disjointness and bounded derivation; a skipped projection event triggers rebuild before serving. Every proof binds premises and source/generation; no speculative inference grants permission. Outbox delivery is owned by `durable-graph-kernel`; schema source composition is owned by `typed-packs-and-catalog`. | MEDULLA-FEDERATED-QUERY-R001, MEDULLA-FEDERATED-QUERY-R004, MEDULLA-FEDERATED-QUERY-R006, MEDULLA-FEDERATED-QUERY-R010, MEDULLA-FEDERATED-QUERY-R011, MEDULLA-FEDERATED-QUERY-R012 |
| FQR-09 | Query-visible numeric kernels are deterministic, bounded and shared. Series row identity is `series@ts` with f64 channels. Rolling constant windows are exactly zero-variance. Attribution, propagation, barrier and motif algorithms have explicit seed/CI or exactness contracts. Tail probabilities reuse `medulla-numeric`, without a second local erf implementation. | MEDULLA-FEDERATED-QUERY-R030–MEDULLA-FEDERATED-QUERY-R031, MEDULLA-FEDERATED-QUERY-R032, MEDULLA-FEDERATED-QUERY-R033, MEDULLA-FEDERATED-QUERY-R034, MEDULLA-FEDERATED-QUERY-R037, MEDULLA-FEDERATED-QUERY-R056 |
| FQR-10 | Keep proof, trace, score and source metadata stable through Rust server and generated Python client contracts. Client-visible errors distinguish authorization, unsupported feature, budget, source-needs-keys and source failure. | MEDULLA-FEDERATED-QUERY-R006, MEDULLA-FEDERATED-QUERY-R025–MEDULLA-FEDERATED-QUERY-R027, MEDULLA-FEDERATED-QUERY-R044 |
| FQR-11 | Select the sources of a cross-source question from ontology facts and approved virtual mappings, with premises per selection. Federate API, MCP, A2A and GraphQL sources through operation-bound mappings under the FQR-04 guard. | MEDULLA-FEDERATED-QUERY-R072, MEDULLA-FEDERATED-QUERY-R073; interface to MEDULLA-UNIFIED-DATA-PLANE-R037, MEDULLA-UNIFIED-DATA-PLANE-R038 |

## Acceptance crosswalk

These workstreams group the required acceptance evidence. Preserve stable IDs in PRs and evidence. Code presence alone does not establish acceptance.

| Workstream | Required acceptance |
|---|---|
| UQL language and serving, MEDULLA-FEDERATED-QUERY-R020–MEDULLA-FEDERATED-QUERY-R028 | Final merged-head grammar, served client, snapshot, proof and exhaustive round-trip gates; `DecideText` MEDULLA-DECISION-ENGINE-R104 belongs to `decision-engine` |
| Federation phase 1, MEDULLA-FEDERATED-QUERY-R041–MEDULLA-FEDERATED-QUERY-R043 | Optimized/full-fetch differential, outbound security, hosted and merged-head proof |
| Federation phase 2/3, MEDULLA-FEDERATED-QUERY-R038, MEDULLA-FEDERATED-QUERY-R044–MEDULLA-FEDERATED-QUERY-R054 | Per-source capability and served oracle for each row. Do not infer acceptance from code presence |
| Semantic index and search, MEDULLA-FEDERATED-QUERY-R059, MEDULLA-FEDERATED-QUERY-R008 and related rows (see `requirements.md`) | Fixed authority, restart, RLS, recall, held-out routing, and measured performance |
| Reasoning and proof, MEDULLA-FEDERATED-QUERY-R001 and related rows (see `requirements.md`) | Exact current-head corpus compose, consistency, replay and proof verification. Outbox MEDULLA-DURABLE-KERNEL-R002 and GraphSchema MEDULLA-TYPED-PACKS-R071 are external owner interfaces |
| Query-visible numerics, MEDULLA-FEDERATED-QUERY-R030–MEDULLA-FEDERATED-QUERY-R031 and related rows (see `requirements.md`) | Exact/golden numerical oracles, streamed parity, and resource limits |

The following IDs are classified here for traceability but require no Medulla feature duplicate. MEDULLA-FEDERATED-QUERY-R002 fixes the format-neutral reasoning rejection decision. MEDULLA-FEDERATED-QUERY-R003 is folded into the shared derivation budget. MEDULLA-FEDERATED-QUERY-R016 and MEDULLA-FEDERATED-QUERY-R029 are downstream Tuig/client query-text fixes. MEDULLA-FEDERATED-QUERY-R019 is finance signal-state maintenance. MEDULLA-FEDERATED-QUERY-R057 is the SQL-provider file-size quality repair. Their behavior remains covered by the relevant client, finance, quality or reasoning acceptance, not by a second Medulla implementation.

## Success criteria

### Foreign columns and remote UQL pushdown (MEDULLA-FEDERATED-QUERY-R045, MEDULLA-FEDERATED-QUERY-R052)

**MEDULLA-FEDERATED-QUERY-R045.** A foreign source returns typed `ForeignRows` with stable column names/types, null semantics and row provenance so a planner can evaluate filters and projections on foreign columns. `apply_filter` and `apply_projection` report `Exact`, `Inexact` or `Unsupported` per operation. Only `Exact` may remove the local residual. `Inexact` may narrow transfer only when it returns a superset of matching authorized rows; the exact predicate still runs locally. `Unsupported` fetches the required columns and evaluates locally. Never discard a column needed by a residual, ORDER BY, authorization or proof channel. Schema/version mismatch and ambiguous column identity refuse instead of silently binding a different field.

**MEDULLA-FEDERATED-QUERY-R052.** For registered `RemoteEngine` sources, the planner may append authorized key filters and bounded LIMIT to a canonical read-only UQL request sent through `Method::Uql`. Pushed keys derive from caller-visible rows. Pushed LIMIT is sound only after preserving ORDER BY, residual filtering, pagination and outer-query limit semantics. The remote receives a signed owner/grant context and the same outbound URL, redirect, DNS and budget checks as other source kinds. A remote lacking the UQL feature or exact push capability falls back to the safe bounded route and retains local residuals. It cannot silently fetch an unbounded full graph. Explain/profile identify pushed and residual work with redacted source labels.

### Ontology source selection and operation-bound sources (MEDULLA-FEDERATED-QUERY-R072, MEDULLA-FEDERATED-QUERY-R073)

**MEDULLA-FEDERATED-QUERY-R072.** A question such as "How does the supply chain affect our services?" names classes, not sources. Medulla links the classes through object properties and entails subclass relations. Medulla then picks, per class, the approved virtual mapping that serves it. A class without an approved mapping is uncovered; the answer never substitutes another class. The selection is read-only and cites label, relation and mapping premises. The Meristem consumer (MERISTEM-CONTROL-R029) runs an interim local path search over Medulla relation facts. That consumer retires the local search once this method is served.

**MEDULLA-FEDERATED-QUERY-R073.** API, MCP, A2A and GraphQL sources expose entities through operations, not tables. Each kind registers as a typed `ForeignSourceSpec` with its own capability set, as MEDULLA-FEDERATED-QUERY-R053 does for Trino and Spark. A key filter is pushed only under a declared capability. The local residual filter always runs, so a widened source answer cannot change results.

All P0 scenarios pass for native and foreign query routes at the exact merged head. A recording mock verifies that every pushed request narrows data transfer without changing answers; unsupported/inexact pushdown retains the residual. Security negatives yield stable codes and zero leaked credentials. The search oracle returns all permitted matches up to `k`, or an explicit shortfall. Corpus compose and restart complete within declared budgets without stack overflow. Numerical fixtures meet the tolerances in [test-spec.md](test-spec.md). Every accepted row has a public commit, exact test command/result, and an evidence entry; source existence alone leaves acceptance open.

Requirement IDs are defined in [requirements.md](requirements.md); delivery state per ID is in `status.json`.

## Retrieval policy extension contract

The engine must support four-modality retrieval, hard graph constraints, document-section traversal and document-chunk encoding.
It must supply workload-based column advice and topic/dense fusion through the existing retrieval owners.
R039.1 through R039.4, R040.1 through R040.4, R077.6 and R081.9.7 define these additions.
These extensions define acceptance requirements, without claiming completed served tests.

The engine must retain community retrieval and R081/R082 termination precedence.
The Graft SDK must execute governed ingestion recipes; the harness must apply bounded decisions.
The host must compose authenticated access.
The definitions add no textual grammar, alternate identity authority or runtime implementation.

The spec-delivery page consumes generated `status.json`.
The served journeys in test-spec.md must pass before runtime acceptance is claimed.

## ShEx validation boundary

MEDULLA-FEDERATED-QUERY-R084 defines the existing served ShEx surface and its proof obligations.
It preserves the current architecture, capability classification and feature selection.
Existing OWL, SHACL, derivation-budget and query acceptance remain unchanged.
The crate compact-syntax parser does not establish compact-syntax support in the served method.
Declared limitations prevent unsupported full-language conformance claims.
The lifecycle generator owns status; this definition supplies no runtime receipt.

## Approved source queries (R085)

Medulla supplies immutable, read-only source-query approvals and verifies their authority throughout bounded connector execution. SCION-SOURCE-INGEST-R004 consumes that producer contract. Query semantics, authorization and provenance remain engine-owned; native driver execution remains Graft SDK-owned. Existing query, lease and checkpoint contracts remain intact. These definitions introduce no runtime delivery claim.

## Reviewed owner residuals
### `MEDULLA-FEDERATED-QUERY-R006.1` — EG:11

Original objective: The engine derives facts from extracted facts using temporal forward chaining. Each derived fact links to its originating sentence or axiom.

Medulla-owned residual: Define temporal extracted-fact forward chaining and durable per-fact sentence/axiom provenance.

Producer/consumer boundary: Medulla reasoners and proof queries return answer-level evidence. The temporal fact-production API and persistent origin chain are absent.

Preserve existing coverage: `MEDULLA-FEDERATED-QUERY-R001`, `MEDULLA-FEDERATED-QUERY-R011`, `MEDULLA-DECISION-ENGINE-R003`, `MEDULLA-FEDERATED-QUERY-R006`.

Owner source hash: `2c2ffcf18d947730bc60a935fed942e1f82e9e8547f4509fe2941a34672fb8f3`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R040.5` — EG:20

Original objective: The platform absorbs new knowledge into a retrievable memory module without changing model parameters or discarding earlier knowledge. Retrieval cost scales with query selectivity rather than corpus size, and cross-document relations are encoded.

Medulla-owned residual: Define continual parameter-free memory/retention, cross-document encoding and corpus-growth/selectivity scaling criteria.

Producer/consumer boundary: Medulla lifecycle and filtered query operators are adjacent infrastructure. No memory admission/encoding contract joins them with the requested guarantees.

Preserve existing coverage: `MEDULLA-FEDERATED-QUERY-R007`, `MEDULLA-FEDERATED-QUERY-R040`, `MEDULLA-FEDERATED-QUERY-R040.4`, `MEDULLA-FEDERATED-QUERY-R008`.

Owner source hash: `07df52b453f0f1b7be7aec7bf790f087c3fc5e13500915011382a9fcd8d9d41a`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R083.7` — EG:22

Original objective: Source arbitration compares parametric and evidence-conditioned answers. Its margin rewards evidence support and penalizes passage-prior-only answers. Unsupported answers lose arbitration.

Medulla-owned residual: Confidence difference alone does not define an evidence-support reward or passage-prior-only penalty. A highly confident unsupported candidate can win the specified R083.2 rule. No support-aware losing invariant is specified.

Producer/consumer boundary: Planned MERISTEM-RETRIEVAL-R006 prior probe -> served cross-modal query -> medulla_plan::execute -> arbitrate -> ArbitrationVerdict -> harness. R083.3/.6 identify the producer path. This audit does not claim it is implemented.

Preserve existing coverage: `MEDULLA-FEDERATED-QUERY-R083.1`, `MEDULLA-FEDERATED-QUERY-R083.2`, `MEDULLA-FEDERATED-QUERY-R083.3`, `MEDULLA-FEDERATED-QUERY-R083.4`, `MEDULLA-FEDERATED-QUERY-R083.6`.

Owner source hash: `544b7b0054e8c7cd9a76aedd0d665589d555a0bcf20d1f00679442574936af36`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R081.10` — EG:25

Original objective: Retrieval detects confusion among storage date, event date and narrative time using explicit rules. Insufficient first-pass context triggers a second pass with fallback queries.

Medulla-owned residual: No explicit retrieval rules distinguish and detect confusion among storage date, event date and narrative time. Ingest transcript fields distinguish event/storage time only. Existing follow-up expansion coverage should be credited. But it does not establish temporal fallback-query construction or its insufficient-first-pass trigger.

Producer/consumer boundary: Medulla served cross-modal query -> medulla_plan::execute sufficiency/feedback -> bounded Medulla continuation -> harness dispatch. Ingest R003.13/.14 supplies event/storage fields but no narrative-time retrieval rule.

Preserve existing coverage: `MEDULLA-FEDERATED-QUERY-R081.1`, `MEDULLA-FEDERATED-QUERY-R081.2`, `MEDULLA-FEDERATED-QUERY-R081.3`, `MEDULLA-FEDERATED-QUERY-R081.4`, `MEDULLA-FEDERATED-QUERY-R081.8.1`, `MEDULLA-FEDERATED-QUERY-R081.8.2`, `MEDULLA-FEDERATED-QUERY-R081.8.3`, `MEDULLA-FEDERATED-QUERY-R081.8.5`, `MEDULLA-FEDERATED-QUERY-R081.8.6`.

Owner source hash: `fb8d54d8554b8158da64f7c9e8bf02ea846e5b411768a0381c2682b2e6302dac`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R028.1` — EG:29

Original objective: Typed KnowledgeSet rows carry provenance and policy frame per row. The query surface returns them as a superset of plain row sets and refuses rows lacking either.

Medulla-owned residual: No requirement mandates provenance and policy frames on each KnowledgeSet row. Plain-row-set superset compatibility and refusal for missing frames are also unspecified. ForeignRows provenance and an authorized-superset pushdown rule address a different carrier.

Producer/consumer boundary: R028 names UQL and structured queries as KnowledgeSet consumers. It does not name a complete public row producer/type. R045 ForeignRows is not a substitute. The owner must resolve the shared typed result producer.

Preserve existing coverage: `MEDULLA-FEDERATED-QUERY-R028`, `MEDULLA-FEDERATED-QUERY-R045`.

Owner source hash: `2eb8aadb1b6ccc2d5de77a4d1964fc04a4e944bccf9bcc1793e262f146af7583`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R005.1` — EG:31

Original objective: The platform detects temporal, cardinality, self-loop, asymmetry and ontology defects through conflict rules. It reports each with a typed reason instead of silently choosing.

Medulla-owned residual: Generic shape/consistency acceptance does not specify typed diagnostics for temporal, cardinality, self-loop and asymmetry violations.

Producer/consumer boundary: Existing shape/EL-RL/tableau validation -> contradiction proposal. Exact public diagnostic carrier must bind every requested violation kind.

Asymmetry correction: report only an observed reverse pair for a relation declared asymmetric. Bind the property/axiom and both observed edge ids/evidence refs. A single forward edge or missing counterpart is not a violation.

Planned asymmetry acceptance: `(a,p,b)` alone is the clean control. Adding `(b,p,a)` yields one diagnostic citing both edges and the pinned axiom/revisions.

Preserve existing coverage: `MEDULLA-DECISION-ENGINE-R034`, `MEDULLA-FEDERATED-QUERY-R001`, `MEDULLA-FEDERATED-QUERY-R005`, `MEDULLA-FEDERATED-QUERY-R011`, `MEDULLA-FEDERATED-QUERY-R012`.

Owner source hash: `973de1c3b38646a438d057299d8070070f0ef7a2056bb30acff6d1a3814df513`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R078.7` — EG:59

Original objective: One graph holds company organizations, roles, data assets, permissions and time-series facts. Agents query it under caller tenant and clearance.

Medulla-owned residual: Composition and acceptance for the requested company-context categories remain unbound. Existing vocabulary must be located/reused, not presumed absent.

Producer/consumer boundary: Approved source mappings plus native graph/time-series -> scoped query plan -> agent consumer. One graph is a logical governed view.

Preserve existing coverage: `MEDULLA-DURABLE-KERNEL-R043`, `MEDULLA-FEDERATED-QUERY-R078`, `MEDULLA-UNIFIED-DATA-PLANE-R001`, `MEDULLA-UNIFIED-DATA-PLANE-R003`, `MEDULLA-FEDERATED-QUERY-R078.1`, `MEDULLA-FEDERATED-QUERY-R078.2`, `MEDULLA-FEDERATED-QUERY-R078.3`, `MEDULLA-FEDERATED-QUERY-R078.4`, `MEDULLA-FEDERATED-QUERY-R078.5`, `MEDULLA-FEDERATED-QUERY-R078.6`.

Owner source hash: `fd5990a7c9f30e1e1aa0eed9aa08efef4e2ebc8f5f34387598f1c9e577c458dc`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R081.9.7.7` — GRAPHOS:24

Original objective: Retrieval builds hierarchical document trees. Traversal answers at multiple granularities without external model calls.

Medulla-owned residual: The original no-external-model-calls constraint is not covered. R081.9.7 uses approved reasoning, inference-call budgets and model revision receipts. Its plan explicitly reuses bounded model execution. Vector-free does not prove external-model-free. The requirements also explicitly say no production caller supplies this path today.

Producer/consumer boundary: Governed section-record ingestion -> PlanCtx section traversal before fusion -> run_unified_with approved reasoning -> UnifiedQuery selected spans. The specified reasoning binding does not forbid external model dispatch.

Preserve existing coverage: `MEDULLA-FEDERATED-QUERY-R081.9.7.1`, `MEDULLA-FEDERATED-QUERY-R081.9.7.2`, `MEDULLA-FEDERATED-QUERY-R081.9.7.3`, `MEDULLA-FEDERATED-QUERY-R081.9.7.4`, `MEDULLA-FEDERATED-QUERY-R081.9.7.5`, `MEDULLA-FEDERATED-QUERY-R081.9.7.6`.

Owner source hash: `b2e5de8386b3ca72b59a81ca5fa3193eaf7736af86aca472a720b9e4511961c0`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R081.9.7.8` — GRAPHOS:25

Original objective: Documents in an indexed space are preprocessed offline into line-numbered tables of contents. Agents navigate spans without reading whole files.

Medulla-owned residual: No cited contract requires offline line-numbered TOCs or navigation by their line ranges without whole-file reads. Source spans and directories alone do not establish line numbering, offline construction, or bounded span-read behavior.

Producer/consumer boundary: Graft SDK source ingestion -> Medulla immutable document/section records -> Arbora retrieval.space directories -> Meristem exploration. The offline line-numbered TOC producer and bounded line-range read contract are unbound.

Preserve existing coverage: `ARBORA-OPS-R053.1`, `ARBORA-OPS-R053.2`, `ARBORA-OPS-R053.3`, `ARBORA-OPS-R053.6`, `MEDULLA-FEDERATED-QUERY-R081.9.7.1`, `MEDULLA-FEDERATED-QUERY-R081.9.7.5`.

Owner source hash: `6797cff839c16c3b9c3877d6bbf48bf8953eae8696087abc99f2b57147daed93`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

### `MEDULLA-FEDERATED-QUERY-R040.2.7` — GRAPHOS:28

Original objective: Retrieval uses document topic metadata as semantic guidance to improve ranking and relevance.

Medulla-owned residual: Per-document topic-responsibility binding remains unclear. The model specifies backend weights, centroids, corpus revision and embedding space. But does not explicitly associate those topic responsibilities with each source document/candidate. Do not infer that association merely from dense-score document operands or stable document-ID tie-breaking.

Producer/consumer boundary: TopicBackend returns responsibilities, centroids, backend revision and corpus generation. `run_unified_with` binds the selected backend and attaches topic scoring before final truncation. Each candidate must bind revision-matched topic responsibilities before scoring. Medulla owns retrieval scoring; Arbora projects reads. ARBORA-FLEET-R014 catalog ranking is unrelated.

Preserve existing coverage: `MEDULLA-FEDERATED-QUERY-R040.2.1`, `MEDULLA-FEDERATED-QUERY-R040.2.2`, `MEDULLA-FEDERATED-QUERY-R040.2.3`, `MEDULLA-FEDERATED-QUERY-R040.2.6`.

Owner source hash: `f7654cd07d4d95f32f09fec742c4172b35c689749b3228aef9424830b1f7cc1b`. This definition adds no Meristem/Arbora/Graft SDK implementation or acceptance claim.

## Reviewed mapped children
The children below extend existing rollups. Existing parent requirements, children, policy authority and refusal behavior remain in force. These are SPECIFIED definitions only. No code, producer receipt, consumer receipt or served result is claimed.

### Extension of R081.8

Preserve the existing `R081.8` obligation and all prior children. Add `MEDULLA-FEDERATED-QUERY-R081.8.100`. The child definitions below state only the mapped residual and its exact owner boundary.

#### `MEDULLA-FEDERATED-QUERY-R081.8.100` — AU:77

Extend existing retrieval feedback with retriever id/version, strategy id/digest, corpus/model revisions, evaluation-set digest and transfer-validation receipt. A strategy is reusable without new validation only for the same target retriever id/version. Corpus, model and policy revisions must be byte-identical. A target or bound-revision change requires a target-bound validation receipt. It contains target retriever id/version, strategy id/digest, evaluation-set digest and metric id. It also binds measured value, acceptance threshold, pass/fail outcome and corpus/model/policy revisions. Activate only when measured value meets or exceeds the declared threshold. A valid receipt below threshold refuses activation and retains the prior strategy. A different retriever never receives a copied strategy by default. Reuse R081.8 feedback and R082 budgets.

Producer/consumer: Authenticated crossmodal -> `medulla-plan::exec` R081.8 feedback -> selected retriever. Preserve existing R081.8.1-.6 tiering, feedback and refusal behavior.

Source record SHA-256: `213700ec5b9e8648657ec47d0c587483a978db10f4661475b467be451d3bb2e1`. Verification remains planned until independently served by each named owner.

### Extension of R053

Preserve the existing `R053` obligation and all prior children. Add `MEDULLA-FEDERATED-QUERY-R053.100`. The child definitions below state only the mapped residual and its exact owner boundary.

#### `MEDULLA-FEDERATED-QUERY-R053.100` — EG:37

Extend the existing Cypher federation renderer so every generated property key is emitted as a backtick-quoted identifier. Embedded backticks use the Cypher grammar escape representation, and values remain parameters rather than interpolated identifiers. The renderer is shared by every Cypher generation path. The build gate validates generated query fixtures and fails on any property key that is unquoted or malformed. It must not add a second renderer or rely on SQL identifier quoting.

Producer/consumer: `ForeignSourceSpec::Cypher` federation renderer -> generated Cypher -> configured build gate. Preserve R053 typed source registration. Cypher Manual naming rules define backtick quoting and doubled backtick representation.

Source record SHA-256: `803f4e4ffbcd939af750e23451469835555beaa37e14ce555ffd0a59c0a3ac48`. Verification remains planned until independently served by each named owner.

### Extension of R032

Preserve the existing `R032` obligation and all prior children. Add `MEDULLA-FEDERATED-QUERY-R032.100`. The child definitions below state only the mapped residual and its exact owner boundary.

#### `MEDULLA-FEDERATED-QUERY-R032.100` — AU:43

Extend the existing authenticated R032 `PROPAGATE` result with a separate historical-risk dimension. Bind target node/revision, direction and bounded HOPS. Also bind ordered layer taxonomy/weights, authorized failure-dataset id/revision/window/digest, observation counts, policy revision and request digest. For each node with observations compute `failure_rate = failures / observations` and `layer_contribution = layer_weight * failure_rate`, with weights and rates in [0,1]. For a path, compute `path_risk = 1 - product(1 - layer_contribution)` over its unique nodes. Aggregate duplicate paths to a node by maximum path risk. list upstream and downstream path sets separately. Suppress repeated-node cycles within a path and order ties by hop count, node id and path-edge ids. Return per-node path, layer contribution, counts, coverage state and risk. Missing per-node history yields `unknown` and a partial result with `aggregate_risk = null`. An unavailable or unauthorized dataset refuses. The new score is an additional dimension and cannot replace or alter R032 Noisy-OR or Independent-Cascade results.

Producer/consumer: Medulla owns graph impact query/risk decision; Meristem requests and consumes the result. Existing numeric risk helpers are not this two-direction historical impact contract.

Source record SHA-256: `327ced0e0605f34366c662017d82ac892a481c5ca5f40bba2f3693ba6a5f7649`. Verification remains planned until independently served by each named owner.

## Final mapped contract extensions
These definitions are planned contracts. They do not claim implementation or served evidence.

### Rollup `MEDULLA-FEDERATED-QUERY-R086` — ordered n-ary hypothesis-only link prediction

The rollup has one required child, `MEDULLA-FEDERATED-QUERY-R086.100`, linked in generated status. The child is held because current `GraphLearnPredict` handles binary pairs and can write `PredictedEdge`. It cannot serve ordered n-ary, unseen-entity, hypothesis-only inference. Preserve the existing binary operation and write authority. The missing model, auth action, producer and Meristem receipt decisions are stated in the child requirement. Both rows remain SPECIFIED.

**Source record SHA-256:** `7223250e7f899a187aad0b152e597c6174b772c49779ca2bdd12d3ba68f4f5ef`.

### `MEDULLA-FEDERATED-QUERY-R081.101` — AU:126

Build a document-only state keyed by document id/content digest, encoder revision and compression-policy revision. Store ordered segment boundaries, compressed token representations and the key/value projections required by the scorer. The state must not depend on candidate order or query context. At query time, score queries against stored projections without decoding/generation. Return document digest, state revision, segment policy, score and scorer revision. Measure interaction cost against the declared full-token baseline using the same document/query set and report denominator and result digest.

**Producer/consumer boundary:** Medulla retrieval owns document-state construction and PlanCtx reranking. Query embeddings/context remain query inputs and do not alter the reusable state. Preserve existing FQR R081 tiering and selection bounds.

**Source record SHA-256:** `deca151180a749cb3784d9946da0de17205eca89c92e5eb4f275859e1d4be165`.

**Preserved parent:** `MEDULLA-FEDERATED-QUERY-R081` remains unchanged.

### `MEDULLA-FEDERATED-QUERY-R081.102` — GRAPHOS:27

Persist an index-time distilled scorer with corpus/index revision, teacher model revision and teacher-judgment dataset digest. Bind scorer artifact digest and quality metric/threshold policy. The scorer is eligible for query use only when its measured quality reaches the declared held-out target-set threshold. Query-time retrieval applies the stored scorer without any model-service call. It never distills or repairs the scorer on demand. A below-threshold, stale or unbound artifact refuses activation and leaves the prior scorer active.

**Producer/consumer boundary:** Medulla owns retrieval learning/ranking and the stored scorer. Meristem may execute evaluation. Arbora catalog ranking is separate. Use the existing authenticated UnifiedQuery -> run_unified_with planning route. Do not invent a public operation name.

**Source record SHA-256:** `baac22c9fb42470957b5b91499c6e42e1bb2410d24446d15f6f364638c88138e`.

**Preserved parent:** `MEDULLA-FEDERATED-QUERY-R081` remains unchanged.

## Mapped retrieval-selection extension
### `MEDULLA-FEDERATED-QUERY-R081.100` — EG:41

Given query vector q and candidate matrix V, select a joint coefficient vector x by minimizing `||q - Vᵀx||₂² + λ||x||₁`. V rows are revision-pinned embeddings in the same declared embedding space. Require xᵢ >= 0 and existing result-count/tenant bounds. λ, solver version, convergence tolerance, embedding-space revision and input digest are bound to the request. Return selected document ids, nonnegative coefficients, reconstruction residual, solver status and policy revision in deterministic coefficient-descending then document-id order. Do not substitute independent dense/lexical dual-score ranking. Preserve the distinct R081.7 mechanism. Refuse mismatched embedding revisions, invalid λ, solver non-convergence or a result set that exceeds existing bounds.

**Producer/consumer boundary:** Medulla retrieval selection owns the joint objective and set result. The existing served UnifiedQuery/retrieval path consumes it. Preserve R081.1-.9 selection and tenant bounds. No new caller-controlled score authority.

**Source record SHA-256:** `bceeed106b5db2933cf5161d58b4203fc7afe9d714503a31d68323992906c23b`.

**Preserved parent:** `R081` remains unchanged.

## Cross-owner viewport-bounded query

`ViewportQueryV1` extends the authenticated `UnifiedQuery` path. `ResolveViewportSelectionV1` resolves only the exact point or aggregate bin named by its typed token. V1 uses `min(W×H, 262,144)` scatter bins, `min(4W, 65,536)` line bins and an encoded-byte ceiling of `min(16,777,216, 65,536 + 96×max_bin_count)`, where W/H are validated viewport pixels. Those caps depend on viewport and variant, never source cardinality. Line outputs preserve first/last/min/max/count and explicit gaps. Scatter returns count and axis extrema. Both bind source/index revision, viewport and policy digest and refuse stale/unauthorized/cap-exceeding requests.

The served acceptance uses an indexed billion-point source and proves pan/zoom/selection without full-source transfer. Arbora owns its transport adapter and Overstory R001.2 owns rendered interaction. This specification does not claim runtime delivery.

## Definition boundaries and explicit holds

The exact source-backed contracts and missing owner decisions for the 12 mapped rows are in the corresponding `requirements.md` rows and `plan.md` dispositions. Existing production attach points are named only where the repository has an owning operation. Unbound producers remain held. No implementation or served evidence is claimed.
