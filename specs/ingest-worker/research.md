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

The comparison project is TrustGraph. Its ontology extraction selects the relevant part of the ontology for each chunk, bypasses selection for small ontologies, and rejects triples that break domain, range or subclass rules. Web-Algebra has operations that induce an ontology from instance data (`ExtractClasses`, `ExtractDatatypeProperties`, `ExtractObjectProperties`, `ExtractOntology`).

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
- Why not the engine: the engine's triple loader parses Turtle, N-Triples, N-Quads and TriG only (`handle_add_triples` in `crates/medulla-h-sparql/src/rdf/triples.rs`). A foreign schema format is a translation, not a fact operation. The engine receives Turtle through `ImportOntology` (MEDULLA-TYPED-PACKS-R103) and keeps one parser.
- Why not skill-graphs as the code owner: skill-graphs is a content-only package; its own guide forbids code scripts. It packages and documents; it does not implement.
- Shape validation stays in the engine; the SDK holds no SHACL engine (SCION-CONNECTOR-CONTROL-R067.4). The codec maps SHACL shapes as data only.

### Decision: where the language model runs

- Decision: the SDK worker builds the prompt from the served slice, calls the model and sends `facts`, `derived_fragments` and `proposals` batches. The engine never calls a model. Admission, validation, reasoning, entailment and explanation run inside the engine, so a fact never depends on the worker's honesty.

## Grounding

- Entry point: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:692` (`route_source_ingestion_request`).
- Caller: `crates/medulla-h-ingest-transcript/src/source_ingestion.rs:367` (`prepare`) and `:821` (`prepare_extension_batch`).
- Caller: `crates/medulla-h-ingest/src/source_ingestion/documents.rs:276` (`normalize_record`), which calls `chunk_text` at `:353`.
- Data store: `crates/medulla-h-ingest-repository/src/source_ingestion/facts.rs:725` (`admit_facts`).
- Existing code: `crates/medulla-document/src/fragment.rs:65` (`Fragment`), `:213` (`ReaderRegistry::read`); `crates/medulla-document/src/readers/mod.rs:53` (`ReaderLimits`), `:112` (`text_registry`).
- Existing code: `crates/medulla-shacl/src/icv.rs:178` (`check_write_with_inferences`); the reasoner's `is_consistent_within` in `medulla_reasoner::tableau::abox`.
- Existing code: `crates/medulla-ingestion-types/src/ingest_drain.rs:259` (`DrainState`); `crates/medulla-protocol-types/src/protocol/method/method_11.rs:1032` (`StartSourceDrain`), `:862` (`OntologySlice`).
- Existing code: `crates/medulla-server-graph/src/dispatch/graph_pipeline/web_ingest.rs:426` (`enqueue_extraction`).
- Existing row: `MEDULLA-INGEST-WORKER-R700`, `R701`, `R002`, `R605`, `R913`; `MEDULLA-INCREMENTAL-VIEWS-R011`; `MEDULLA-TYPED-PACKS-R103`; `MEDULLA-SRC-AUTH-R004`.
- Contract: `contracts/scion-ontology-extraction.md:1`, `contracts/arbora-document-intelligence-ops.md:1`.
- Cross-repo row: `SCION-SOURCE-INGEST-R908`, `SCION-SOURCE-INGEST-R921`, `SCION-CONNECTOR-CONTROL-R936`, `ARBORA-OPS-R987`, `OVERSTORY-APPS-R055`, `SG-CONTENT-R006`.

## Assumptions

- A-1: no EPUB, plain text or Markdown reader exists. Status: resolved-by-fact `crates/medulla-document/src/readers/` holds csv, email, extracted, html, ooxml, pdf, spreadsheet and subtitle readers only. Decision: add R700.11 and R700.12.
- A-2: scanned PDF pages yield no text today. Status: resolved-by-fact: the PDF reader of R700.7 emits no fragment for an image-only page, so the document quarantines. Decision: R922 lists such pages as visual units for the worker.
- A-3: the reasoner's consistency check fits a per-fact budget. Status: decided D-1. Decision: `ingest.admission_reasoning_steps` bounds it (default 200,000); a fact that exhausts it is rejected with its reason, never admitted unchecked.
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
- cross-repo-index: none found with `pipelines-hook spec-id-index`
- constitution: none found; the engine stays the only fact store and calls no model
- ecosystem-boundaries: none found; codecs and the model call sit in the SDK, operations in arbora, the canvas in overstory

## Alternatives

- Extend `chunk_text` with table rules. Rejected: it sees text only and cannot know a row boundary once fragments are joined.
- Validate facts in the SDK worker. Rejected: the SDK holds no SHACL engine and no reasoner, and admission must not trust the worker.
- Merge resolved entities by rewriting nodes. Rejected: it destroys the evidence and cannot be reverted.
- Put the ontology codecs in the engine. Rejected: a second parser and a format translation in the fact store.
- Judge "can this model answer X?" with a model. Rejected: a query on a sample extraction is a proof; a model's judgement is not.

## Review

- Author: the spec-doc-intel authoring lane
- Reviewer: pending
