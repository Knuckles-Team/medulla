# MEDULLA-INGEST-WORKER — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine owns the ingest queue, its policy and every admission rule. The runner process belongs to the connector SDK, and arbora hosts it. Two served paths carry the work. The queue path (`IngestEnqueue`, `IngestQueueDepth`, `TaskQueueClaim`, `TaskQueueAck`) enters at `crates/medulla-server-router` and runs in `crates/medulla-handler-ingest-repository/src/ingest_queue.rs`. The batch path (`SourceIngest`) enters at `crates/medulla-server-graph` and runs in `crates/medulla-handler-ingest/src/source_ingestion.rs`. Each batch kind has one admission function in `crates/medulla-handler-ingest/src/source_ingestion/`.

```text
runner (SDK) --> register_worker > admit_worker_task > TaskQueueClaim > TaskQueueRenew > TaskQueueAck
producer     --> IngestEnqueue > validate > lane + partition > TaskQueueEnqueue
connector    --> SourceIngest > prepare > resolve_mappings > match batch.kind > one envelope > finish
```

| Concern | Owning code | Rows |
|---|---|---|
| Job types, lanes, retry | `crates/medulla-ingest-job-types/src/ingest_job.rs` | `MEDULLA-INGEST-WORKER-R001.1` to `MEDULLA-INGEST-WORKER-R001.8` |
| Queue producer and depth report | `crates/medulla-handler-ingest-repository/src/ingest_queue.rs`, router arms in `crates/medulla-server-router/src/dispatch/router/source_ingest.rs` | `MEDULLA-INGEST-WORKER-R001.4`, `MEDULLA-INGEST-WORKER-R001.4.1`, `MEDULLA-INGEST-WORKER-R001.11` |
| Ingest ack and claim rules (pure) | `crates/medulla-ingest-job-types/src/ingest_job.rs` (`on_ingest_ack`, `on_ingest_claim`, `ingest_lane_of_queue`) | `MEDULLA-INGEST-WORKER-R001.9`, `MEDULLA-INGEST-WORKER-R001.12` |
| Task store, load, dead letter, claim admission | `crates/medulla-jobs/src/store/task_queue.rs`, `crates/medulla-handler-jobs-workers/src/task_queue.rs`, `crates/medulla-handler-jobs-workers/src/worker_admission.rs` | `MEDULLA-INGEST-WORKER-R001.4.1`, `MEDULLA-INGEST-WORKER-R001.9`, `MEDULLA-INGEST-WORKER-R001.12`, `MEDULLA-INGEST-WORKER-R604.3` |
| Job types, lanes, retry | `crates/medulla-ingest-job-types/src/ingest_job.rs` | `MEDULLA-INGEST-WORKER-R001.1` to `MEDULLA-INGEST-WORKER-R001.8` |
| Queue producer and depth report | `crates/medulla-handler-ingest-repository/src/ingest_queue.rs`, router arms in `crates/medulla-server-router-boundary/src/dispatch/router/source_ingest.rs` | `MEDULLA-INGEST-WORKER-R001.4`, `MEDULLA-INGEST-WORKER-R001.4.1`, `MEDULLA-INGEST-WORKER-R001.11` |
| Ingest ack and claim rules (pure) | `crates/medulla-ingest-job-types/src/ingest_job.rs` (`on_ingest_ack`, `on_ingest_claim`, `ingest_lane_of_queue`) | `MEDULLA-INGEST-WORKER-R001.9`, `MEDULLA-INGEST-WORKER-R001.12` |
| Task store, load, dead letter, claim admission | `crates/medulla-jobs/src/store/task_queue.rs`, `crates/medulla-handler-jobs-workers/src/task_queue.rs`, `crates/medulla-handler-jobs-workers/src/worker_admission.rs` | `MEDULLA-INGEST-WORKER-R001.4.1`, `MEDULLA-INGEST-WORKER-R001.9`, `MEDULLA-INGEST-WORKER-R001.12`, `MEDULLA-INGEST-WORKER-R604.3` |
| Metrics | `crates/medulla-kernel/src/metrics/ingest.rs` | `MEDULLA-INGEST-WORKER-R001.13`, `MEDULLA-INGEST-WORKER-R604.5` |
| Drains | `crates/medulla-handler-ingest-repository/src/ingest_drain.rs` | `MEDULLA-INGEST-WORKER-R605.2` |
| Documents and transcripts | `crates/medulla-handler-ingest/src/source_ingestion/documents.rs`, `transcript.rs` | `MEDULLA-INGEST-WORKER-R003.8`, `MEDULLA-INGEST-WORKER-R003.14` |
| Readers and dedup | `crates/medulla-document/src/fragment.rs`, `crates/medulla-compute-assemble/src/sketch.rs` | `MEDULLA-INGEST-WORKER-R700.1`, `MEDULLA-INGEST-WORKER-R702.1` |
| Governance, permissions, sweep, containers | `crates/medulla-handler-ingest/src/source_ingestion/` | `MEDULLA-INGEST-WORKER-R900.2`, `MEDULLA-INGEST-WORKER-R902.2`, `MEDULLA-INGEST-WORKER-R903.2`, `MEDULLA-INGEST-WORKER-R904.3` |

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain of `rust-toolchain.toml`; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: The workspace crates named in Project Structure. Reader crates (`lopdf`, `zip`, `quick-xml`, `calamine`, `mail-parser`, `csv`) enter only after `tests/test_third_party_source_policy.py` passes, each behind a feature `reader-<format>`.
- **Storage**: The durable job store behind `MEDULLA-DURABLE-KERNEL-R072` holds tasks. Graph nodes and edges hold atoms, proposals, containers and evidence. No second store exists.
- **Testing**: Rust unit and handler tests per crate, served Python tests under `tests/ingest/`, nightly benches.
- **Target Platform**: Linux x86_64 and aarch64 hosts without AVX2 assumptions.
- **Project Type**: Library crates and one handler crate.
- **Performance Goals**: Claim with admission p99 under 1 ms at 64 workers. Materialization p99 under 300 ms per 1,024-record batch. Each row states its own budget.
- **Constraints**: Handler crates never call a sibling handler; a call across handlers goes through a seam in `crates/medulla-server-ops/src/api/ingest.rs`. Every refusal has one stable code and changes no state.
- **Scale/Scope**: 116 leaf rows in five user stories and 13 `FR-` labels.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Every row lands in a Rust crate and the engine store.
- **R-II. Every wait has a deadline**: pass. Leases, grace windows and sweep intervals are named values.
- **R-III. Every row sets budgets and names a benchmark**: pass. Hot-path rows name a nightly bench group of `MEDULLA-DECISION-ENGINE-R178.1`.
- **R-IV. Crates are small, layered and cut over hard**: pass. Rows name post-split crates, and no handler calls a sibling handler.
- **Organization standards**: pass. Rows follow the spec standard and the ecosystem boundaries.

## Project Structure

```text
crates/medulla-ingest-job-types/src/ingest_job.rs        existing: envelope, lanes, partition key, retry
crates/medulla-ingest-job-types/src/source_ingestion.rs  existing: batch, receipt, batch kind (extended)
crates/medulla-ingest-job-types/src/source_document.rs   existing: normalized document, quarantine
crates/medulla-ingest-job-types/src/source_transcript.rs existing: transcript thread and message
crates/medulla-types/src/                            existing: knowledge_atom, ontology_proposal, extracted_fact, ingest_rules, source_governance; new: ingest_lanes, ingest_drain, ingest_materialize, data_prep_declaration
crates/medulla-handler-ingest/src/                         existing: source_ingestion.rs; new: ingest_queue, ingest_drain, atom_context, data_prep_declaration, source_ingestion/*
crates/medulla-document/src/                         existing: processing, transcript, html; new: atoms, fragment, readers
crates/medulla-compute-assemble/src/sketch.rs                 existing: MinHashSketch (LshIndex added)
crates/medulla-core/src/                             new: source_hierarchy
crates/medulla-kernel/src/metrics/                   existing: outbox; new: ingest
crates/medulla-server-router-boundary/src/dispatch/router/source_ingest.rs  existing: dispatch arms
crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs  existing: SourceIngest route
crates/medulla-server-ops/src/api/ingest.rs          existing: IngestApi and JobsApi seams
tests/ingest/                                        new: served Python tests
benches/                                             new: root benches named by the rows
```

New files that rows add are marked `new` in their own `Shape:` sentence.

## Phase 0: Research

The unknowns below were open when the rows were written. Each is decided in [research.md](research.md):

- Whether governance refusal is per record or per batch, and where retention policy lives (R900.2 to R900.5).
- What the governance bench measures (R900.6).
- Whether access sync owns the read roles or the markings (R902.2).
- Whether a new served method is its own chain, and where data-prep declarations are served (R001.1007 to R001.1009).
- How reconcile runs and plans are stored (R903.2), what a container with an unknown parent does (R904.2) and how atoms are packed (R003.2).
- How claim-time admission and the lane table fit (R604.3), and what the batch report counts (R606.1).
The unknowns that remained are resolved in [research.md](research.md): the governance and reconcile decisions and the ingest state machines.
Three unknowns were resolved in [research.md](research.md):

- Where does a record batch's governance refusal land, per record or per batch?
- How does a source deletion reconcile without a side table?
- How does `prepare` admit a non-record batch kind without a second pipeline?
Unknowns and their resolution are in [research.md](research.md). They cover how a containers batch is planned once and compiled to served methods, and how a knowledge scope names a container without a node id the client cannot compute (R904.3). Each is decided there with the rejected alternative.

## Phase 1: Design

The rules below bind every row.

1. **The engine owns state and policy.** Queue, leases, retry, dead letter, depth and metrics are engine behaviour. Job bodies parse files, call models and touch sources with SDK credentials, so the engine never runs a source effect or holds a source secret.
2. **One admission path.** Every connector batch converges on `prepare` and `admit_records`. The batch kind selects the admission function. Authorization and the committed-replay shortcut come first; mappings resolve once; validators share that snapshot.
3. **One envelope per batch.** A batch commits one accepted or quarantine envelope. A normalization failure returns a prepared quarantine outcome and never bypasses the commit. A quarantine stores restricted evidence only and never advances a checkpoint.
4. **No second policy writer.** The ack handler is the only dead-letter writer. The claim handler evaluates admission itself. One routing function and one gauge set exist.
5. **Cross-handler calls use seams; ingest rules are pure.** The queue producer in `medulla-handler-ingest` reaches the task queue through `jobs_seam` (`JobsSeam`, installed in `crates/medulla-server/src/seams_install.rs`). The task-queue handler in `medulla-handler-jobs` calls `on_ingest_ack` and `on_ingest_claim`, which are pure functions of `crates/medulla-ingest-job-types/src/ingest_job.rs`, directly. No seam carries an ingest decision.
6. **Wire changes carry no shim.** A changed Rust wire type updates the generated Python models in `medulla/generated/` and gets a Rust round-trip vector in the same change.
7. **Names and ids.** Ids are framed digests built with `Digest256::framed` under a domain tag per kind. No component name carries a version suffix.
8. **Knobs.** Each tunable value is a named knob with a default, bounds and a unit; security-relevant values are `Fixed`.

- **Owner.** Medulla's ingest handlers: `crates/medulla-handler-ingest`, the jobs handler `crates/medulla-handler-jobs` and the router arms that call them. The engine owns queue, lease, retry, dead-letter and metric state (rule 1).
- **Cohesion.** Every connector batch converges on `prepare` and `admit_records` and commits one envelope (rules 2 and 3). A row extends that path or the one task-queue path; none adds a second.
- **Dependency direction.** Handlers reach each other only through the seams in `crates/medulla-server-ops/src/api/ingest.rs`, installed in `seams_install.rs` (rule 5). Source and document types sit below the handlers.
- **Interface depth.** A connector sends source batches and reads the receipt. A worker claims and acknowledges tasks. The served methods each row names are the whole surface.
- **Special cases.** A normalization failure returns a quarantine outcome that commits restricted evidence and never advances a checkpoint (rule 3). A record with invalid governance is refused alone and the rest of its batch commits (R900.2).
- **State.** Tasks, leases and dead letters live in the one job store. Reconcile runs and plans are graph facts (R903.2). Nothing is held in a side table.
- **Environment.** Engine knobs (`ingest.retention_required` and the scheduler settings each row names); no per-tenant configuration file (rule 8).
- **Owner.** Medulla. The queue, lease and retry policy live in `crates/medulla-server-ops/src/api/ingest.rs` and its handler crate; job bodies belong to the connectors through the SDK.
- **Cohesion.** Admission, normalization, quarantine and the commit of one batch envelope share `prepare`, so they live in one module tree.
- **Dependency direction.** Handler dispatch points down to the type, record and blob crates. The queue handler reaches the task queue only through `jobs_seam`, and the task-queue handler reaches ingest only through `ingest_seam`.
- **Interface depth.** The served ingest and jobs methods. Rows extend the existing modules and add no parallel entry point.
- **Special cases.** None per connector or source kind beyond the single `admit_extension` dispatch. A retired behaviour is deleted in the same change, with no shim.
- **State.** The job lifecycle and the `enumeration_run` machine are explicit; envelopes, receipts and plans are graph facts written through the durable mutation path.
- **Environment.** Each tunable is a named knob read once at startup and bounds-checked; no handler reads an environment variable.

Data entities are in [data-model.md](data-model.md). The shortest served proof is in [quickstart.md](quickstart.md). Each seam to another repository has a document in `contracts/`.

### Kernel
One line per answer.

- **Owner.** Medulla: `crates/medulla-handler-ingest/src/source_ingestion.rs` and its `source_ingestion/` modules for admission, `crates/medulla-types` for the pure ingest rules and machines. Every connector batch reaches one `prepare`.
- **Cohesion.** Record and permission admission share one receipt, one envelope builder and one refusal vocabulary, so they live in one module directory.
- **Dependency direction.** The served ingest handlers in `medulla-server-ops` call down into `medulla-handler-ingest`, which calls `medulla-source-types` and `medulla-types`; none of those points back up.
- **Interface depth.** One entry point (`prepare`), one receipt type, one refusal set per kind. The kind logic modules expose only their admission function.
- **Special cases.** None per connector. A batch kind selects an admission function; a connector never adds a branch to `prepare`.
- **State.** Explicit machines for the ingest stage, the throughput window and the enumeration run (R911, R912); no boolean or nullable flag sits beside a state field.
- **Environment.** Every tunable is a registered knob read through the knob registry (rule 8); the ingest path reads no environment variable.
The seven design answers that bind every row:

- **Owner.** Medulla's engine ingest handlers (queue, task queue and admission) and the job bodies they run. The SDK owns source effects and source credentials; the engine holds neither.
- **Cohesion.** Every connector batch converges on `prepare` and `admit_records`. A batch commits one envelope. The ack handler is the only dead-letter writer.
- **Dependency direction.** The queue handler and the task-queue handler reach each other through `jobs_seam` and `ingest_seam`, installed in `crates/medulla-server/src/seams_install.rs`. The ingest writer and the retrieval reader share `IN_CONTAINER` from `source_hierarchy`; `source_hierarchy` imports no retrieval code.
- **Interface depth.** The served methods each row names and the batch kinds that `prepare` accepts. No row adds a public surface beyond them.
- **Special cases.** One: a normalization failure returns a prepared quarantine outcome and still commits an envelope; it never bypasses the commit.
- **State.** Queue, leases, retry, dead letter and checkpoints are engine state in the job store. Job bodies keep none.
- **Environment.** Each tunable is a named knob with a default, bounds and a unit; security-relevant values are `Fixed`. Retention is `ingest.retention_required`.

### Decisions: governance admission

Governance refusal is per record and writes nothing; the receipt carries `GovernanceReport{governed, refused, marked}`. Retention policy is the engine knob `ingest.retention_required`. The governance bench calls `admit_record_governance`. Rationale is in [research.md](research.md).

Reconcile (R903.2): `sweep.rs` holds the `enumeration_run` machine, `admit_enumeration` (stage pages, check the declared digest, plan with `plan_reconcile_digests`), `split_due`, `sweep_methods` (tombstone or Document cascade, marker and plan update) and `spawn_reconcile_sweep` (started in `src/main.rs`).

### Non-record kind dispatch
`source_ingestion.rs::admit_extension` is the single place `prepare` dispatches a non-record kind; `source_ingestion/proposals.rs` (R002.3) and `source_ingestion/transcript.rs` (R003.14) hold the kind logic. Thresholds come from the `ingest.proposal_min_coverage` and `ingest.proposal_max_redundancy` knobs.
- Ingest queue stack (`MEDULLA-INGEST-WORKER-R001.4.1`): the ingest queue is the `jobs.redb` task queue. `medulla-handler-jobs` owns every store call (enqueue through `JobsSeam`, ack, claim, depth through `JobStore::task_queue_load`). The ingest-specific rules are pure functions in `ingest_job.rs` that `medulla-handler-jobs` calls directly, so no handler calls a sibling handler and no seam round trip carries an ingest decision. The dead-letter row is written in the same `jobs.redb` commit as the failing transition (R001.9); there is no second dead-letter store.
- Claim-time admission (`MEDULLA-INGEST-WORKER-R604.3`): `claim` in `crates/medulla-handler-jobs-workers/src/task_queue.rs` calls `admit_reserved_worker_task` over the inputs of `worker_admission::admission_inputs`, which the served `AdmitWorkerTask` of MEDULLA-DURABLE-KERNEL-R075 also uses.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row in table order, producer first. A model row precedes the rows that wire it. A row lands in one slice with its caller, so no type lands without a production caller. Rows that edit `source_ingestion.rs` (`prepare`, `admit_record`) run in series; rows in separate new files run in parallel.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- Every hot-path row names a nightly bench group and its budget, per article R-III; a bench is a service level and never gates a pull request.
- A public item in an ingest crate has a non-test caller under a handler or server crate. `MEDULLA-CONTRACT-R055` gates this.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.
- A handler crate never calls a sibling handler crate; a call across handlers uses a seam.

## Production caller chain

- `Method::IngestEnqueue` arm (`crates/medulla-server-router/src/dispatch/router/source_ingest.rs::dispatch_source_ingest_methods`, new) to `enqueue_ingest_job` (`crates/medulla-handler-ingest-repository/src/ingest_queue.rs`, new) to `jobs_seam` (`crates/medulla-server-ops/src/api/ingest.rs`) to `JobsSeam::enqueue_ingest_task` (`crates/medulla-handler-jobs-workers/src/jobs.rs`) to `JobStore::submit_task` (R001.4.1).
- `Method::TaskQueueAck` and `TaskQueueClaim` arms of `MEDULLA-DURABLE-KERNEL-R072` (`crates/medulla-handler-jobs-workers/src/task_queue.rs::ack` and `claim`) to the pure `on_ingest_ack` and `on_ingest_claim` of `crates/medulla-ingest-job-types/src/ingest_job.rs`; the claim first runs `admit_reserved_worker_task` over `worker_admission::admission_inputs` (R604.3).
- `Method::IngestEnqueue` arm (`crates/medulla-server-router-boundary/src/dispatch/router/source_ingest.rs::dispatch_source_ingest_methods`, new) to `enqueue_ingest_job` (`crates/medulla-handler-ingest-repository/src/ingest_queue.rs`, new) to `jobs_seam` (`crates/medulla-server-ops/src/api/ingest.rs`) to `JobsSeam::enqueue_ingest_task` (`crates/medulla-handler-jobs/src/jobs.rs`) to `JobStore::submit_task` (R001.4.1).
- `Method::TaskQueueAck` and `TaskQueueClaim` arms of `MEDULLA-DURABLE-KERNEL-R072` (`crates/medulla-handler-jobs-workers/src/task_queue.rs::ack` and `claim`) to the pure `on_ingest_ack` and `on_ingest_claim` of `crates/medulla-ingest-job-types/src/ingest_job.rs`; the claim first runs `admit_reserved_worker_task` over `worker_admission::admission_inputs` (R604.3).
- `Method::SourceIngest` (`crates/medulla-protocol-types/src/protocol/method/method_10.rs`) to `route_source_ingestion_or_resources` (`crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs`) to `route_source_ingestion_dispatch` to `route_source_ingestion_request` to `prepare` (`crates/medulla-handler-ingest/src/source_ingestion.rs`) to the admission function for the batch kind, then `apply_one_change_envelope` (`crates/medulla-server-graph/src/dispatch/change_envelope.rs`) and `finish`.
- `Method::AtomContext`, `Method::SourceDrainStatus` and `Method::IngestQueueDepth` arms of `source_ingest.rs` (new) to `atom_context`, `drain_status` and `queue_depth_report` (fed by `JobsApi::task_queue_load`) in `crates/medulla-handler-ingest/src/`.
- `Method::DataPrepDeclare` and `Method::DataPrepDeclarationRead` (`method_11.rs`) to `route_data_prep` (`crates/medulla-server-graph/src/dispatch/graph_pipeline/data_prep.rs`, reached from `route_native_store_ops`) to `declare_data_prep` and `read_data_prep_declaration` (`crates/medulla-handler-ingest-changeset/src/data_prep_declaration.rs`), then `apply_one_change_envelope` for the write.
- Background: `src/main.rs` starts `spawn_reconcile_sweep` (`crates/medulla-handler-ingest-documents/src/source_ingestion/sweep.rs`, new) and registers the metrics collector.

### Subclass grounding, ontology slice and induction from instance data (R701.8 to R701.10, R913, R002.8 to R002.10)

- R701.8 and R701.9: `admit_facts` builds `GroundingCache` once per batch. The builder reads the `rdfs:subClassOf` closure from the warm reasoner of MEDULLA-INCREMENTAL-VIEWS-R011. `ground` (`crates/medulla-ingestion-types/src/ingest_rules.rs:221`) tests the superclass set instead of equality.
- R913: new `Method::OntologySlice` → router arm beside the ingest arms → new `crates/medulla-handler-ingest-repository/src/ontology_slice.rs::slice_for_unit`. The SDK worker calls it once per unit before its model call.
- R002.8 to R002.10: the SDK worker sends `InstanceProfile` in a `proposals` batch. `SourceIngest` prepare routes it to `judge_proposal` (`ingest_rules.rs:331`). The draft rule of R002.2 is unchanged.

Reuse inventory. The slice reuses the one text embedder of the Uql path and candidate-local BM25 (`medulla-decision-stats`). It adds no index. The profile reuses the proposal types of R002.1.

Decisions. The engine selects the slice, so the worker holds no ranking rule. A tenant with at most `max_classes` classes gets the whole ontology, because selection adds cost and no value there.

### Document intelligence (R920 to R922, R913.5, R002.11 to R002.17, R605.7 to R605.10, R700.11, R700.12)

The boundary: the SDK worker calls the language model; the engine validates, reasons, admits and explains. No model call enters the engine.

- R920: `normalize_record` (`crates/medulla-handler-ingest/src/source_ingestion/documents.rs:276`) calls `split_structured` (`crates/medulla-document/src/structured.rs`, new) instead of `chunk_text` (`processing.rs:265`); `decompose` (`atoms.rs:220`) takes `StructuredChunk`, so a table row or list item is one atom unit. Readers set `BlockKind` on each `Fragment` (`fragment.rs:65`).
- R700.11 and R700.12: `readers/epub.rs` reads the spine through the HTML reader; `readers/text.rs` holds `TextReader` and `MarkdownReader`. Both register in `text_registry` (`readers/mod.rs:112`).
- R921: `prepare_extension_batch` (`crates/medulla-handler-ingest/src/source_ingestion.rs:534`) → `admit_facts` (`crates/medulla-handler-ingest-source/src/source_ingestion/facts.rs:725`) → new `admit_against_ontology` when `admission` is `Ontology`. It maps candidates to triples, runs `check_write_with_inferences` (`crates/medulla-shacl/src/icv.rs:178`) and `is_consistent_within` per fact, and commits admitted triples, `FactProvenance` nodes and `RejectedCandidate` nodes in one envelope. Entailment is the incremental closure of MEDULLA-INCREMENTAL-VIEWS-R011.
- R921.7: `Method::ExplainFact` → new `crates/medulla-handler-ingest-repository/src/fact_explanation.rs` → the `RunRules` proof path (`explain: true`) for an entailed fact, the `FactProvenance` node for an asserted one, and the link evidence of MEDULLA-UNIFIED-DATA-PLANE-R030.7 for `owl:sameAs`.
- R922: readers list `VisualUnit`s; the receipt carries them to the worker; `admit_derived_fragments` appends derived chunks and atoms and drives `DocumentTextMachine`.
- R002.11 to R002.17: `OntologySample`, `ProposalRevise` and `CompetencyCheck` arms beside `OntologySlice`; staging facts land in graph `sample:<sample>:<proposal>` under ICV record mode and never in the tenant graph.
- R002.18: `DecisionLog` `review` takes the target `OntologyProposal`; `review_proposal` beside `revision_review` calls the pure `OntologyProposal::review`.
- R605.7 to R605.10: `StartSourceDrain` with `documents` pages document refs through the existing page-task chain; `SourceDrainControl` applies `DrainMachine`.

Reuse inventory. One splitter replaces `chunk_text` for documents; one SHACL engine and one reasoner judge facts; one `owl:sameAs` writer; one drain chain. No new crate and no second store.

### 3.3.7 hardening decisions

<!-- frag:MEDULLA-INGEST-WORKER-R605.7 -->
- Rejected for R605.7: a boolean `paused` flag beside `state`, because a flag lets a drain be paused and complete at once; one closed enum with one writer is used.
- Rejected for R605.7: a page size in bytes, because the unit of work of a document drain is a document; the knob counts documents.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.7 -->
<!-- frag:MEDULLA-INGEST-WORKER-R605.8 -->
- Rejected for R605.8: failing the whole drain on one unreadable document, because one corrupt file in a 100,000-document import would waste the run; the document is counted and listed instead.
- Rejected for R605.8: an unbounded failed list, because a drain over a corrupt corpus would grow the drain node without limit; the list is capped by a knob and the remainder is counted.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.8 -->
<!-- frag:MEDULLA-INGEST-WORKER-R605.9 -->
- Rejected for R605.9: three separate methods (pause, resume, cancel), because they share one request shape and one handler; one method with a closed action enum is used.
- Rejected for R605.9: restart-specific recovery code, because the durable drain node, the page task and its lease already redeliver the page; the row adds none.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.9 -->
<!-- frag:MEDULLA-INGEST-WORKER-R605.10 -->
- Rejected for R605.10: a pull request gate on the 10,000-document run, because the run takes minutes and the engine budget is a service level; it runs nightly and reports through the bench group.
- Rejected for R605.10: the fixture folder `tests/ingest/fixtures/`, because it does not exist; the builder is the module `tests/ingest/_scale_corpus.py` beside the tests.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.10 -->
<!-- frag:MEDULLA-INGEST-WORKER-R921.11 -->
- Rejected for R921.11: letting the worker choose the staging target, because the target must match the drain that produced the chunk; the engine sets it at enqueue.
- Rejected for R921.11: a second queue kind for drain extraction, because `Extraction` already exists and one optional field keeps one envelope.
<!-- /frag:MEDULLA-INGEST-WORKER-R921.11 -->
<!-- frag:MEDULLA-INGEST-WORKER-R922.8 -->
- Rejected for R922.8: a boolean `has_derived_text`, because it cannot tell a document that awaits derivation from one that has no visual units; the three-state machine can.
- Rejected for R922.8: a terminal `Derived` state, because later batches add text for further units; D03 keeps the document in Derived.
<!-- /frag:MEDULLA-INGEST-WORKER-R922.8 -->
<!-- frag:MEDULLA-INGEST-WORKER-R922.9 -->
- Rejected for R922.9: sending unit bytes inside the derived job payload, because the queue payload would carry megabytes per page; the worker reads on demand.
- Rejected for R922.9: a second blob reader for units, because `read_owned_blob` already enforces owner scope and the byte bound.
<!-- /frag:MEDULLA-INGEST-WORKER-R922.9 -->

## Cross-repo seams

- Ingest worker runner: `MEDULLA-INGEST-WORKER-R001.14` provides, `SCION-SOURCE-INGEST-R010` consumes. Contract: [scion-ingest-runner.md](contracts/scion-ingest-runner.md).
- Source batch kinds from connectors: `MEDULLA-INGEST-WORKER-R902.3.1` provides, `SCION-SOURCE-INGEST-R805.1` consumes. Contract: [scion-source-batch-kinds.md](contracts/scion-source-batch-kinds.md).
- Data-prep declaration: `MEDULLA-INGEST-WORKER-R001.1008` provides, `ARBORA-FLEET-R058` consumes. Contract: [arbora-data-prep-declaration.md](contracts/arbora-data-prep-declaration.md).
- Document and transcript batches: `MEDULLA-INGEST-WORKER-R003.8` provides, `SCION-SOURCE-INGEST-R010` consumes. Contract: [scion-document-transcript-ingest.md](contracts/scion-document-transcript-ingest.md).
- Ontology-guided extraction and derived text: `MEDULLA-INGEST-WORKER-R913.5`, `MEDULLA-INGEST-WORKER-R921.1`, `MEDULLA-INGEST-WORKER-R922.3` and `MEDULLA-INGEST-WORKER-R002.11` provide, `SCION-SOURCE-INGEST-R921.1`, `SCION-SOURCE-INGEST-R921.3`, `SCION-SOURCE-INGEST-R922.2` and `SCION-SOURCE-INGEST-R923.1` consume. Contract: [scion-ontology-extraction.md](contracts/scion-ontology-extraction.md).
- Document intelligence operations: `MEDULLA-INGEST-WORKER-R002.14`, `MEDULLA-INGEST-WORKER-R921.7`, `MEDULLA-INGEST-WORKER-R605.9` and `MEDULLA-UNIFIED-DATA-PLANE-R030.8` provide, `ARBORA-OPS-R988.2`, `ARBORA-OPS-R988.3` and `ARBORA-OPS-R988.4` consume. Contract: [arbora-document-intelligence-ops.md](contracts/arbora-document-intelligence-ops.md).
