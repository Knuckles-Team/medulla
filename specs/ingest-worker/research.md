# MEDULLA-INGEST-WORKER research

## Decisions

- **Governance refusal is per record (R900.2, R900.4, R900.5).** A record whose `_governance` member is invalid, conflicts, or lacks required retention is skipped and counted in `GovernanceReport.refused`. The rest of the batch commits. A refused record writes nothing: governance parses before the raw blob is admitted or the node is built. `affected_count` counts admitted records. `governed` includes refused records because they carry the member.
- **Retention policy is one engine knob (R900.2).** `ingest.retention_required` is a scalar Tunable knob. The knob table has no list type, and a second per-tenant configuration mechanism would split one rule across two places. A tenant that needs the rule runs on an engine that sets it.
- **The governance bench measures the governance step (R900.6).** `admit_records` needs a live blob store and mapping resolution, which would measure those rather than governance parsing. The bench calls `admit_record_governance`, the pure step `admit_record` runs first.
- **Access sync owns the read roles, not the markings (R902.2).** A snapshot carries principals and groups, so the update sets `source_access_public` and `source_access_read_roles`; groups appear as `group:<id>` and the read gate expands them. Markings come from governance and feed the replacement subject digest unchanged. `admit_access` and `admit_groups` are pure and return methods and per-item refusals; the `prepare` wiring is R902.3.
- **A new served method is its own chain (R001.1008).** `DataPrepDeclare` and `DataPrepDeclarationRead` need the method variants, scope, result contract, write classification, capability descriptor, canonical batch compile arm and generated client in one change, after `declare_data_prep` (R001.1007) exists.
- **Data-prep declarations are served from the graph pipeline, with an untyped payload (R001.1007 to R001.1009).** The declaration is a graph write that needs the request graph, row authority and placement fence, so it is routed beside `DocumentDelete` in `route_native_store_ops` and commits through `apply_one_change_envelope`; the stateless `source_ingest.rs` router has no graph. The wire payload is `serde_json::Value`, decoded by `validate_declaration`, so an unknown key or path-like value is refused with `DATA_PREP_DECLARATION_INVALID` instead of a generic decode failure. The replace is one digest-keyed write-set (node upsert, new field nodes and edges, removal of absent edges), so an equal write-set replays and a reader never sees a mixed set. The call answers `DataPrepDeclareReceipt{content_digest, written, unchanged}` until R001.1010 swaps in the shared `IngestBatchReport`. A request tenant that differs from the verified tenant is `INGEST_TENANT_MISMATCH`, the code R001.4 already uses.

- **A transcripts batch is an extension batch with typed items (R003.15, R003.16, R003.20).** Transcript items are typed threads and messages, not mapped records, so the batch takes the extension path and never resolves mappings. The rejected option ran the validator after `resolve_mappings`, which no extension batch calls. Item 0 is the one thread header and carries `dialect`; the dialect is a provenance label because the producer already parsed the lines. Concept refs are checked by one held-node read per distinct ref. Concept links need a new predicate, `:mentionsConcept`, because no existing predicate has a segment domain.
- **The near-duplicate index is durable bucket nodes (R702.3).** Each band of an original's signature names one `LshBucket` node in the batch graph, written in the batch envelope. The rejected option was an in-process cache rebuilt from stored signatures: it is a second copy of graph state that goes stale on another node and after a failed commit. The graph-version fence already serializes two batches that touch one bucket. A near duplicate is never indexed, so every link points at an original.
- **Row-version evidence is the record's raw blob (R901.2).** `admit_record` already stores the raw record as a content-addressed blob, so the evidence digest is that blob's digest. The record node carries the `SourceRowVersion` shape as its `row_version` property. The rejected options were a second artifact write and a separate evidence node, which would be a parallel route for the same bytes. Older versions stay readable through the change-envelope lineage.

- D-1: the reasoner's per-fact consistency check runs under the `ingest.admission_reasoning_steps` budget (A-3).
- D-2: the codec's test vector is a captured real export, and the codec refuses unknown versions (A-4).
- D-3: one container id rule holds for containers and record edges, and the batch connector is the source. The record edge already hashes the batch connector. The container path changes: it must refuse an item whose `source` differs from the batch connector. The rows stay.
- D-4: R001.3 keeps the specified claim order by partition key. The claim path of MEDULLA-DURABLE-KERNEL-R072 owns that order and does not read the key yet.
- D-5: R605.3 keeps its rule. A routing record that names an unusable graph leaves the batch on the request graph, and the row names no refusal.
- D-6: `MASS_DELETE_PERCENT` is the one guard threshold. The literal `20` in the lifted-guard report is a code cleanup, and R903.5 is unchanged.
- D-7: a stage machine starts in its declared initial state without an event. Constructors that set `Classical` meet R911.1 and R911.2, and every later change goes through `apply`.
- D-8: R604.2 and R604.5 keep their specified callers. `queue_class_for` and `set_lane_gauges` exist, and the claim and scrape callers are still to build.
- D-9: R605.6 and R606.6 keep their served-path budgets. The present benches time the store calls and the label step only, so the benches widen, not the rows.
- D-10: R910.1 describes records batches. An extension batch keys its stream on its own `source-permissions:` object id, which the receipt chain treats the same way.
- D-11: the overstory canvas row and the skill-graphs round-trip row are not filed yet. This spec keeps the citations as planned cross-repo work. The owning repositories must file those rows before the dependent work lands.
- D-12: a row family states its budgets and its benchmark on its hot-path proof row. Its other rows inherit them, as `plan.md` states under article R-III.
- D-13: extraction job envelopes carry the drain id and the staging target, as `MEDULLA-INGEST-WORKER-R921.11` specifies. The model part of the provenance stays the worker's.
- D-14: the engine serves a visual unit's bytes through `ReadVisualUnit`, as `MEDULLA-INGEST-WORKER-R922.9` specifies.

## Decision: reconcile runs and plans are graph facts (R903.2)
The enumeration run and the plan are nodes written through the durable mutation path, never a side table. The run is the explicit machine `enumeration_run`; the extension carries the run metadata (`EnumerationPage`) because the earlier bare id list could not name a run, a page or completeness. The plan stores one due time per record so a record that stays missing keeps its first grace window and a record that reappears leaves the plan. The sweep commits through the internal mutation path and sends Document nodes through the `DocumentDelete` cascade planner, so the cascade rule exists once.
- **A container whose parent is unknown is refused (R904.2).** `upsert_containers` writes an edge only to a node that exists, and never drops the parent a container named. A parent outside the batch must already be held; a connector sends parents with or before their children. The edge is single-parent, so a move removes the old `containedIn` edge in the same call.
- **Atoms pack sentences, readers are feature-gated (R003.2, R700.1).** `decompose` takes the knob value as a parameter so the pure crate reads no registry; sentences pack greedily to the word limit. `medulla-modality` is a plain dependency of `medulla-document` (it was optional under `contract`) because `Fragment` carries `ModalityKind`; the reader parser crates stay behind empty `reader-<format>` features until their reader row passes the third-party policy test.
- **The batch report is the receipt's, with written counted as affected records (R606.1).** `SourceIngestionReceipt.report` counts `written` as records plus relationships affected, `refused` from governance, and `unchanged` as zero until `stamp_record` (R606.2) classifies by content hash; `classes` is empty until then.

## Ingest state machines (R911.1 to R911.4, R912.1)

- The two enrichment stages (`EnrichmentWorkStage`, `EnrichmentStage`) are a one-way ladder: classical, embedding, language model. One event `Escalated` climbs one rung; the last rung is terminal. `EnrichmentStage::after_abstention` builds a candidate stage from the initial stage by applying `Escalated` once per rung past the second, so a rung past the last stage is refused by the machine instead of by a `match`.
- `IngestStage` is the pipeline order fetch, extract, embed, index with events `Fetched`, `Extracted`, `Embedded`; `IngestStage::after_completed` replays them from the initial stage.
- `ThroughputState` starts `Unknown` and becomes `Complete` on `TelemetryFresh`; `TelemetryStale` returns it to `Unknown`. `measure_window` has no caller outside its tests, so it returns the typed refusal instead of hiding it.
- The enumeration run keeps one machine, now declared as `EnumerationRunMachine` with edges N01 to N03; `StagedRun::transition` is the only writer of `state`.
- **Readers cut into units derived from the byte knob (R700.2).** A source is cut at record boundaries into `ingest.reader_max_bytes / 1024` byte units, so one knob sets both the size limit and the unit size. Each unit is converted on its own thread, and a reader holds the source plus one copy of the text, which is the 2 times bound. Text-layer fragment spans address the source bytes; the HTML reader's spans address the extracted text. The reader row that needs a parser crate (PDF, Office Open XML, spreadsheet, email) adds its reader to the same registry.
- **A containers batch is planned once and compiled to methods (R904.3).** `plan_containers` in `source_hierarchy.rs` holds the rules (validation, cycle and depth check, unknown-parent refusal, dropped old edge); `upsert_containers` applies its plan to a graph core and `admit_containers` compiles the same plan into `AddNode`, `RemoveEdge` and `AddEdge` methods of the served batch, so there is one implementation. A record's container is named by its mapped `container_id` property and resolved under the record's own connector as the container source. The planner's refusals keep their codes; a code not yet on the wire is reported as the registered `SOURCE_CONTAINER_INVALID`. R904.3 is proved by the served container write and its receipt. The scoped search over a subtree is the proof of MEDULLA-FEDERATED-QUERY-R704.3, so R904.3 does not wait on that read.

- **A container path is ids joined by `/`, and the counts are observation evidence (R904.5).** `source_path` holds container ids from the root down, never titles, because titles repeat and change; `/` is the separator and an id holding `/` is refused at `SourceContainer::validate`, so a path splits without ambiguity. The path is a write-time value computed by `plan_containers` from the batch or the held parent, not a derived read, so a scope check reads one property. `ContainerReport` follows `AccessReport` and `ReconcileReport`: stored in the receipt properties, restored on replay, outside the receipt digest. The rejected options were titles (not unique), an array property (a prefix test then needs a second index) and a side table. The served `subtree` read is owned by `MEDULLA-FEDERATED-QUERY-R704.3`; this row does not add a second route to it.

## Comparison with a public ontology-guided extraction pipeline (rows R701.8 to R701.10, R913, R002.8 to R002.10)

The comparison project is a public ontology-guided extraction pipeline. Its ontology extraction selects the relevant part of the ontology for each chunk, bypasses selection for small ontologies, and rejects triples that break domain, range or subclass rules. A public linked-data algebra project has operations that induce an ontology from instance data (`ExtractClasses`, `ExtractDatatypeProperties`, `ExtractObjectProperties`, `ExtractOntology`).

| Capability | Spec row | State |
|---|---|---|
| Ontology-guided fact extraction with evidence spans | `MEDULLA-INGEST-WORKER-R701` | Covered |
| Reject facts that break domain and range, with direction repair | `MEDULLA-INGEST-WORKER-R701.2`, `R701.4` | Covered |
| Domain and range checks that honor the subclass hierarchy | `MEDULLA-INGEST-WORKER-R701.8` to `R701.10` | New. The grounder compared classes by equality. |
| Per-chunk ontology slice and the small-ontology bypass | `MEDULLA-INGEST-WORKER-R913` | New |
| Ontology induction from text, held as a draft until checks pass | `MEDULLA-INGEST-WORKER-R002` | Covered |
| Ontology induction from instance data of a SPARQL endpoint | `MEDULLA-INGEST-WORKER-R002.8` to `R002.10`, `SCION-CENTRALIZED-CAPABILITIES-R053` | New |
| Document readers for PDF, office, HTML, delimited text; OCR | `MEDULLA-INGEST-WORKER-R700`, `SCION-SOURCE-INGEST-R908` | Covered |
| Extraction lineage from document to chunk to fact | `MEDULLA-INGEST-WORKER-R003.19`, `R700`, `MEDULLA-REPO-INGEST-R652` | Covered |
| Document removal leaves no orphan vectors or triples | `MEDULLA-UNIFIED-DATA-PLANE-R651` | Covered |
| Document library: register, list, processing state | `MEDULLA-INGEST-WORKER-R003`, `R910`, `R904`, `ARBORA-RELEASE-R003.2` (`ingest.jobs.status`) | Covered |
| Collections that partition documents | `MEDULLA-INGEST-WORKER-R904` | Covered |
| User-wired processing flows from blueprints | none | Not adopted. See below. |

Rejected: user-defined flow blueprints. The project lets an operator wire processors into named flows. Here the ingest stages, lanes and tiers are fixed by `MEDULLA-INGEST-WORKER-R604` and `R605`, and the order of work is an engine decision. A second wiring layer would be a second planner, which the spec standard forbids.

Starting defaults. The thresholds of 2 instances and 2 usages in R002.8, and the slice cap of 32 classes in R913.1, are starting defaults. A measurement on this platform replaces them.

## Document intelligence comparison (rows R920 to R922, R913.5, R002.11 to R002.17, R605.7 to R605.10, R700.11, R700.12)

The reference is a managed document intelligence product. It parses PDF, office, plain text, Markdown and EPUB files, with OCR and a vision model. It chunks by layout and tables, builds a document-to-chunk lexical graph with embeddings, and extracts entities and relationships per chunk with a language model. A schema guides the extraction; a person refines it on a canvas or with an assistant that answers "can this model answer X?". It resolves entities by fuzzy match, where existing data wins, and links each entity to its source chunks. Managed background jobs import thousands of documents, and a portable JSON or YAML format carries the schema. It has no formal reasoning: no shape validation of extracted facts, no consistency check and no entailment.

| Capability | The reference product | This platform | Rows |
|---|---|---|---|
| Readers: PDF, office, HTML, delimited text | yes | yes | `MEDULLA-INGEST-WORKER-R700` |
| Readers: EPUB, plain text, Markdown | yes | added | `MEDULLA-INGEST-WORKER-R700.11`, `R700.12` |
| OCR of image records | yes | yes | `SCION-SOURCE-INGEST-R908` |
| OCR of scanned PDF pages and vision text for figures, with model provenance | yes, no provenance | added; derived text names model, revision and prompt digest, and is marked derived everywhere | `MEDULLA-INGEST-WORKER-R922`, `SCION-SOURCE-INGEST-R922` |
| Structure-aware chunks: headings, lists, tables with header context, captions | yes | added; rows and items never cut, typed refusal past a hard limit, every span re-extracts | `MEDULLA-INGEST-WORKER-R920` |
| Lexical graph: document, chunk, atom, embeddings | yes | yes | `MEDULLA-INGEST-WORKER-R003`, `R701.3` |
| Per-chunk extraction guided by a schema | yes | added; the prompt holds labels, comments and shape constraints of the admitted ontology only | `MEDULLA-INGEST-WORKER-R913.5`, `SCION-SOURCE-INGEST-R921` |
| Shape validation of each fact before admission | no | added | `MEDULLA-INGEST-WORKER-R921.3` |
| Consistency check by a reasoner before admission | no | added | `MEDULLA-INGEST-WORKER-R921.3` |
| Refused facts kept as typed candidates with a reason | no | added | `MEDULLA-INGEST-WORKER-R921.1`, `R921.8` |
| Entailment of implied facts with propagated confidence | no | added | `MEDULLA-INGEST-WORKER-R921.6` |
| Fact explanation down to the source span | source chunk link only | added; one served proof for asserted, entailed and linked facts | `MEDULLA-INGEST-WORKER-R921.7` |
| Entity resolution by fuzzy match, existing data wins | yes, destructive merge | added; blocking, full-text and vector candidates, scored; non-destructive `owl:sameAs`, explainable and revocable; a source of higher authority may win | `MEDULLA-UNIFIED-DATA-PLANE-R030.5` to `R030.12` |
| Measured resolution quality | no | added; precision and recall on a labelled fixture | `MEDULLA-UNIFIED-DATA-PLANE-R030.11` |
| Entity traversal that returns source passages | yes | added to the existing entity mode | `MEDULLA-FEDERATED-QUERY-R653.11` |
| Schema proposal from sample documents | yes | added; stratified sample, typed revision edits | `MEDULLA-INGEST-WORKER-R002.11`, `R002.12` |
| "Can this model answer X?" | an assistant's judgement | added; a competency question runs against a sample extraction in a staging graph | `MEDULLA-INGEST-WORKER-R002.13` |
| Canvas and assistant for the schema | yes | added; through the door only | `OVERSTORY-APPS-R055` |
| Managed background jobs with progress over thousands of documents | yes | added; per-stage progress, pause, resume, cancel, restart-safe, 10,000-document benchmark | `MEDULLA-INGEST-WORKER-R605.7` to `R605.10` |
| Portable ontology format | JSON or YAML | added; portable JSON or YAML, OWL Turtle, JSON-LD and SHACL, with a documented lossless subset and a loss report | `SCION-CONNECTOR-CONTROL-R936` |
| Exit gate: questions answered end to end on a fixture corpus | no | added | `MEDULLA-CQ-DOC-R001` to `R011` |

### Decision: who owns the ontology codecs

- Decision: the connector SDK owns the codecs between the portable JSON or YAML form, OWL Turtle, JSON-LD and SHACL (`SCION-CONNECTOR-CONTROL-R936`). The skill-graphs package distributes the format's documentation and proves its own ontology modules round-trip through the codec (`SG-CONTENT-R006`). Arbora serves import and export operations that call the codec, then the engine's `ImportOntology` or schema export (`ARBORA-OPS-R988.1`).
- Why the SDK: the SDK already owns ontology pack generation and Turtle handling (`scion_sdk/manifest/pack_turtle.py`, `scion_sdk/turtle_reader.py`), and its RDF library already parses and writes JSON-LD. The routing table gives the SDK "ontology pack generation", and ARBORA-OPS-R018.1 already sends ontology generation to the SDK pack generator.
- Why not the engine: the engine's triple loader parses Turtle, N-Triples, N-Quads and TriG only (`handle_add_triples` in `crates/medulla-handler-sparql/src/rdf/triples.rs`). A foreign schema format is a translation, not a fact operation. The engine receives Turtle through `ImportOntology` (MEDULLA-TYPED-PACKS-R103) and keeps one parser.
- Why not skill-graphs as the code owner: skill-graphs is a content-only package; its own guide forbids code scripts. It packages and documents; it does not implement.
- Shape validation stays in the engine; the SDK holds no SHACL engine (SCION-CONNECTOR-CONTROL-R067.4). The codec maps SHACL shapes as data only.

### Decision: where the language model runs

- Decision: the SDK worker builds the prompt from the served slice, calls the model and sends `facts`, `derived_fragments` and `proposals` batches. The engine never calls a model. Admission, validation, reasoning, entailment and explanation run inside the engine, so a fact never depends on the worker's honesty.

## Grounding

- Entry point: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:692` (`route_source_ingestion_request`).
- Caller: `crates/medulla-handler-ingest/src/source_ingestion.rs:70` (`prepare`) and `:821` (`prepare_extension_batch`).
- Caller: `crates/medulla-handler-ingest/src/source_ingestion/documents.rs:276` (`normalize_record`), which calls `chunk_text` at `:353`.
- Data store: `crates/medulla-handler-ingest-source/src/source_ingestion/facts.rs:725` (`admit_facts`).
- Existing code: `crates/medulla-document/src/fragment.rs:65` (`Fragment`), `:213` (`ReaderRegistry::read`); `crates/medulla-document/src/readers/mod.rs:53` (`ReaderLimits`), `:112` (`text_registry`).
- Entry point: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:850` (`route_source_ingestion_request`).
- Caller: `crates/medulla-handler-ingest/src/source_ingestion.rs:374` (`prepare`) and `:838` (`prepare_extension_batch`).
- Caller: `crates/medulla-handler-ingest/src/source_ingestion/documents.rs:346` (`normalize_record`), which builds the structured chunking at `:432`.
- Data store: `crates/medulla-handler-ingest-source/src/source_ingestion/facts.rs` (`admit_facts`). (row MEDULLA-INGEST-WORKER-R605.7)
- Existing code: `crates/medulla-document/src/fragment.rs:112` (`Fragment`), `:313` (`ReaderRegistry::read`); `crates/medulla-document/src/readers/mod.rs:52` (`ReaderLimits`), `:111` (`text_registry`).
- Existing code: `crates/medulla-shacl/src/icv.rs:178` (`check_write_with_inferences`); the reasoner's `is_consistent_within` in `medulla_reasoner::tableau::abox`.
- Existing code: `crates/medulla-ingestion-types/src/ingest_drain.rs:259` (`DrainState`); `crates/medulla-protocol-types/src/protocol/method/method_11.rs:1057` (`StartSourceDrain`), `:862` (`OntologySlice`).
- Existing code: `crates/medulla-server-graph/src/dispatch/graph_pipeline/web_ingest.rs:514` (`enqueue_extraction`).
- Existing code: `crates/medulla-ingestion-types/src/ingest_drain.rs:259` (`DrainState`); `crates/medulla-protocol-types/src/protocol/method/method_11.rs:1032` (`StartSourceDrain`), `:862` (`OntologySlice`).
- Existing code: `crates/medulla-server-graph/src/dispatch/graph_pipeline/web_ingest.rs:514` (`enqueue_extraction`): one extraction job per chunk, `target` the chunk node id.
- Existing code: `crates/medulla-handler-ingest-changeset/src/web_ingest.rs` (`lower`) stores `text` on every chunk node; `crates/medulla-handler-ingest-source/src/source_ingestion/facts.rs` (`held_chunk`) reads it back. (row MEDULLA-INGEST-WORKER-R921.11)
- Existing row: `MEDULLA-INGEST-WORKER-R700`, `R701`, `R002`, `R605`, `R913`; `MEDULLA-INCREMENTAL-VIEWS-R011`; `MEDULLA-TYPED-PACKS-R103`; `MEDULLA-SRC-AUTH-R004`.
- Contract: `contracts/scion-ontology-extraction.md:1`, `contracts/arbora-document-intelligence-ops.md:1`.
- Cross-repo row: `SCION-SOURCE-INGEST-R908`, `SCION-SOURCE-INGEST-R921`, `SCION-CONNECTOR-CONTROL-R936`, `ARBORA-OPS-R987`, `OVERSTORY-APPS-R055`, `SG-CONTENT-R006`.
<!-- frag:MEDULLA-INGEST-WORKER-R605.7 -->
- Drain model and ack path: `crates/medulla-ingestion-types/src/ingest_drain.rs:259` (`DrainState`), `crates/medulla-handler-ingest-repository/src/ingest_drain.rs:137` (`on_ingest_drain_ack`).
- Wire: `crates/medulla-protocol-types/src/protocol/method/method_11.rs:1057` (`StartSourceDrain`).
- Knob neighbour: `crates/medulla-server-request-context/src/knob_config.rs:591`.
- Table: MEDULLA-INGEST-WORKER-R605.7 `State machine: source-drain` in `specs/ingest-worker/data-model.md:84`.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.7 -->
<!-- frag:MEDULLA-INGEST-WORKER-R605.8 -->
- Ack and status path: `crates/medulla-handler-ingest-repository/src/ingest_drain.rs:137` (`on_ingest_drain_ack`), `crates/medulla-ingestion-types/src/ingest_drain.rs:226` (`DrainAck`) and `:270` (`DrainStatus`).
- Extraction enqueue: `crates/medulla-server-graph/src/dispatch/graph_pipeline/web_ingest.rs:516` (`enqueue_extraction`).
- Dependencies: MEDULLA-INGEST-WORKER-R605.7, MEDULLA-INGEST-WORKER-R001.9.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.8 -->
<!-- frag:MEDULLA-INGEST-WORKER-R605.9 -->
- Method neighbour: `crates/medulla-protocol-types/src/protocol/method/method_11.rs:1066` (`SourceDrainStatus`).
- Plan reuse: `crates/medulla-handler-ingest-repository/src/ingest_drain.rs:181` (`drain_ack_plan`).
- Client: `medulla/client.py:5318` (`start_source_drain`).
- Dependencies: MEDULLA-INGEST-WORKER-R605.7, MEDULLA-INGEST-WORKER-R605.4.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.9 -->
<!-- frag:MEDULLA-INGEST-WORKER-R605.10 -->
- Served drain test neighbour: `tests/ingest/test_source_drain_served.py` (MEDULLA-INGEST-WORKER-R605.5).
- Client: `medulla/client.py:5318` (`start_source_drain`) and `:5328` (`source_drain_status`).
- Dependencies: MEDULLA-INGEST-WORKER-R605.8, MEDULLA-INGEST-WORKER-R605.9, MEDULLA-DECISION-ENGINE-R178.1.
<!-- /frag:MEDULLA-INGEST-WORKER-R605.10 -->
<!-- frag:MEDULLA-INGEST-WORKER-R921.11 -->
- Envelope: `crates/medulla-ingest-job-types/src/ingest_job.rs:80` (`IngestJobEnvelope`), kinds at `:16`.
- Enqueue: `crates/medulla-server-graph/src/dispatch/graph_pipeline/web_ingest.rs:516` (`enqueue_extraction`).
- Staging type: `crates/medulla-ingestion-types/src/extracted_fact.rs:220` (`StagingTarget`).
<!-- /frag:MEDULLA-INGEST-WORKER-R921.11 -->
<!-- frag:MEDULLA-INGEST-WORKER-R922.8 -->
- Machine in code: `crates/medulla-types/src/ingest_machine.rs:113` (states), `:152` (`DOCUMENT_TEXT_MACHINE`), `:193` (`DocumentTextMachine`), test at `:293`.
- Ontology: `crates/medulla-core/ontology/state-machines-v1.ttl:5444`; vocabulary tests at `crates/medulla-rdf/tests/state_machine_vocabulary.rs:1129`.
- Dependency: MEDULLA-INGEST-WORKER-R922.1.
<!-- /frag:MEDULLA-INGEST-WORKER-R922.8 -->
<!-- frag:MEDULLA-INGEST-WORKER-R922.9 -->
- Blob read: `crates/medulla-server-blob/src/blob/engine_bodies.rs:313` (`read_owned_blob`).
- Unit codes: `crates/medulla-handler-ingest/src/source_ingestion/documents.rs` (`DERIVED_UNIT_UNKNOWN`, `DERIVED_DOCUMENT_UNKNOWN`; MEDULLA-INGEST-WORKER-R922.3).
- Reader limits: `crates/medulla-document/src/readers/mod.rs:52` (`ReaderLimits`).
- Dependencies: MEDULLA-INGEST-WORKER-R922.2, MEDULLA-INGEST-WORKER-R922.3.
<!-- /frag:MEDULLA-INGEST-WORKER-R922.9 -->

## Assumptions

- A-1: the readers lacked EPUB, plain text and Markdown support when R700.11 and R700.12 were written. Status: resolved-by-fact `crates/medulla-document/src/readers/mod.rs:21`. Decision: R700.11 added `epub.rs` and R700.12 added `text.rs` to the reader registry.
- A-2: a scanned PDF page yields no text fragment. Status: resolved-by-fact `crates/medulla-document/src/readers/pdf.rs:202`. Decision: the PDF reader lists an image-only page as one `VisualUnit` of kind `ImageOnlyPage` for the worker (R922).
- A-3: the reasoner's consistency check fits a per-fact budget. Status: decided D-1. Decision: `ingest.admission_reasoning_steps` bounds it (default 200,000); a fact that exhausts it is rejected with its reason, never admitted unchecked.
- A-5: the extraction worker needs a new served method to read its unit's text. Status: resolved-by-fact `crates/medulla-handler-ingest-changeset/src/web_ingest.rs:415`: the chunk node already holds `text`, and served `GetNodeProperties` reads it. Decision: `MEDULLA-INGEST-WORKER-R921.10` names the existing read; the engine adds no method.
- A-6: the SDK worker's facts header needs a drain id and a staging target the claimed job does not carry (`crates/medulla-ingest-job-types/src/ingest_job.rs`, `IngestJobEnvelope`). Status: decided D-13. Decision: `MEDULLA-INGEST-WORKER-R921.11` adds the context to extraction envelopes; the model part of the provenance stays the worker's.
- A-7: the SDK worker has no served read for a visual unit's bytes; R922.3 lists the units but no method answers their bytes. Status: decided D-14. Decision: `MEDULLA-INGEST-WORKER-R922.9` adds `ReadVisualUnit`. Gap noted, not decided here: no engine path enqueues the SDK worker's `Induction` or `Derived` jobs (`IngestJobKind` has neither kind).
- A-4: the portable format's key names match the reference product's export. Status: decided D-2. Decision: the codec's test vector is a captured real export; the SDK rows name the keys and the codec refuses unknown versions.

## Gap sweep

- crud: MEDULLA-INGEST-WORKER-R921.4
- consumers: MEDULLA-INGEST-WORKER-R921.7
- config: MEDULLA-INGEST-WORKER-R920.1
- docs: MEDULLA-INGEST-WORKER-R921.8
- observability: MEDULLA-INGEST-WORKER-R605.8
- security-privacy: MEDULLA-INGEST-WORKER-R002.14
- performance: MEDULLA-INGEST-WORKER-R605.10
- deploy: n/a: engine code and knobs only; no new service
- non-goals: n/a: the engine calls no language model (see "Decision: where the language model runs")

## Contradictions

- same-repo: C-1 MEDULLA-UNIFIED-DATA-PLANE-R030.4 names `handle_approve` the only `owl:sameAs` writer, and R030.7 adds policy links. Resolution: resolved MEDULLA-UNIFIED-DATA-PLANE-R030.7, which extracts the one writer `write_same_as` that both call.
- same-repo: C-2 MEDULLA-UNIFIED-DATA-PLANE-R030.2 and R030.3 cited a handler file that does not exist. Resolution: resolved: the rows now cite the `resolve_entity` decision family file.
- same-repo: C-3 R904.2 and R904.3 derive a container id from tenant, connector and container id. The container path hashes each item's own `source` field (`crates/medulla-core-lifecycle/src/source_hierarchy.rs`). The record edge hashes the batch connector (`crates/medulla-handler-ingest/src/source_ingestion.rs:3424`). No check ties the item `source` to the batch connector (`crates/medulla-handler-ingest/src/source_ingestion.rs:1182`). Resolution: decided D-3.
- same-repo: C-4 R001.3 says the claim orders by the partition key, but enqueue stores the key only in its receipt (`crates/medulla-handler-ingest-repository/src/ingest_queue.rs:154`). Resolution: decided D-4.
- same-repo: C-5 R605.3 routes before graph resolution, and `ingest_reroute` returns no route for an unusable record (`crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:721`). Resolution: decided D-5.
- same-repo: C-6 R903.5 states the fixed 20 percent guard. The lifted-guard check repeats the literal `20` instead of `MASS_DELETE_PERCENT` (`crates/medulla-handler-ingest/src/source_ingestion.rs:984`, `crates/medulla-ingestion-types/src/ingest_rules.rs:32`). Resolution: decided D-6.
- same-repo: C-7 R911.1 and R911.2 route stage writes through `apply`, and constructors set the initial stage directly (`crates/medulla-compute/src/parser/enrichment_admission.rs:680`). Resolution: decided D-7.
- same-repo: C-8 R604.2 and R604.5 name callers that do not exist yet (`crates/medulla-types/src/ingest_lanes.rs:108`, `crates/medulla-kernel/src/metrics/ingest.rs:69`). Resolution: decided D-8.
- same-repo: C-9 R605.6 and R606.6 budget the served path, and the benches time narrower steps (`benches/ingest_drain.rs:1`, `benches/ingest_materialize.rs:1`). Resolution: decided D-9.
- same-repo: C-10 R910.1 names the live-set marker, and extension batches use a permissions object id (`crates/medulla-handler-ingest/src/source_ingestion.rs:1280`). Resolution: decided D-10.
- same-repo: C-11 R903.1 names `SourceEnumeration` and `ReconcilePlan`, and the served sweep uses `EnumerationPage`, `StagedRun` and `StoredPlan`. Resolution: resolved `crates/medulla-handler-ingest-documents/src/source_ingestion/sweep.rs` and the decision "reconcile runs and plans are graph facts".
- same-repo: C-12 R001.1010 names `IngestBatchReport`, and the call answers `DataPrepDeclareReceipt`. Resolution: resolved by the data-prep decision above: the receipt stays until R001.1010 lands.
- same-repo: C-13 R912.1 replaces the enumeration transition function, and the replacement is already in the code. Resolution: resolved `crates/medulla-handler-ingest-documents/src/source_ingestion/sweep.rs`.
- cross-repo-index: C-14 the research cites `OVERSTORY-APPS-R055` and `SG-CONTENT-R006`, and the row index holds neither. The overstory index ends at `OVERSTORY-APPS-R054`, and skill-graphs ends at `SG-CONTENT-R005.2`. Every other cited cross-repo row resolves in the index. Resolution: decided D-11.
- constitution: C-15 article R-III asks every row for a latency budget, a memory budget and a benchmark. Only the hot-path proof rows state them, for example R605.6, R606.6 and R001.1011. Resolution: decided D-12.
- ecosystem-boundaries: none found. The engine stores facts and calls no model. The SDK owns the codecs and the model call. Arbora serves the operations, overstory hosts the canvas, and skill-graphs stays content only.

## Alternatives

- Extend `chunk_text` with table rules. Rejected: it sees text only and cannot know a row boundary once fragments are joined.
- A dedicated served method that answers a unit's atoms (`MEDULLA-INGEST-WORKER-R921.10`). Rejected: the chunk node already holds the text, and a second read of one node would duplicate `GetNodeProperties`.
- Validate facts in the SDK worker. Rejected: the SDK holds no SHACL engine and no reasoner, and admission must not trust the worker.
- Merge resolved entities by rewriting nodes. Rejected: it destroys the evidence and cannot be reverted.
- Put the ontology codecs in the engine. Rejected: a second parser and a format translation in the fact store.
- Judge "can this model answer X?" with a model. Rejected: a query on a sample extraction is a proof; a model's judgement is not.

## Review

- Author: spec-readiness author agent IW
- Reviewer: spec-readiness reviewer agent IW-R
- R-1: R605.7 pointed at the heading "State machine: source_drain" after the rename to `source-drain`. Closed by: MEDULLA-INGEST-WORKER-R605.7
- R-2: R605.7 cited `method_11.rs:1032` for `StartSourceDrain`, and the variant starts at line 1057. Closed by: MEDULLA-INGEST-WORKER-R605.7
- R-3: the failure-mode intro said the matrix covers only the document intelligence rows. It covers every non-rollup row. Closed by: MEDULLA-INGEST-WORKER-R002.11
- R-4: C-3 and D-3 moved the fix to the record edge. The record edge already matches the rows, and the container path keys on an unchecked item `source`. Closed by: decided D-3
- R-5: C-6 said R903.5 names the guard constant. The row states the fixed 20 percent guard. Closed by: MEDULLA-INGEST-WORKER-R903.5
- R-6: the cross-repo-index scope said none found. Two cited cross-repo rows are absent from the index. Closed by: decided D-11
- R-7: the constitution scope said none found. Article R-III asks every row for budgets, and most rows state none. Closed by: decided D-12
- R-8: the comparison section named two third-party projects in public text. Closed by: MEDULLA-INGEST-WORKER-R701.8
- R-9: checked with no finding: every Refuses code exists in the code or the prior row text. Reachability holds for R003.3, R604.3, R902.3.1, R903.3 and R904.2. The lifecycle rename changes no code identifier. Every cited D-n is defined. Every row has three cells and no clause sits in a code span. Closed by: MEDULLA-INGEST-WORKER-R922.8
