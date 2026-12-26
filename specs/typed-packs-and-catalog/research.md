# typed-packs-and-catalog — Research

## Decision: One Turtle to ObjectModel extractor

**Decision.** A single extractor in the pack compiler (`MEDULLA-TYPED-PACKS-R650.7`) turns the pack ontology Turtle into the `ObjectModel`; it feeds the shape converter and `GraphSchemaClasses.interfaces`. One path, no second model.

## Decision: DiffOntology is a read op of the GraphSchema write method

**Decision.** `GraphSchemaOp::DiffOntology` stays an op of `Method::GraphSchema` and returns its report in the one `GraphSchemaCommitted` body (`ontology_diff`), rather than becoming a second method with its own result type. The method keeps its graph write authority; the op is classified a read in `READ_ONLY_OPS` by its audit token, and the handler installs and writes nothing. The impact snapshot projects RDF resources only, so engine bookkeeping nodes never break an import.

**Why.** A second method would duplicate the route, the capability row and the result contract for one read. The op token ties the classification to the operation, so the two cannot drift.

**Revision bodies.** Only the active revision's body is stored (R103.2), so a diff reads the active revision against a candidate or itself. A change request for a breaking import names the bound importer as owner and reviewer until stewardship assignments for ontologies exist (R802.3).

## R807: where conformance evidence lives

**Decision.** The `ConformanceEvidence` record is a field of the connector's head row, written by the same admitted commit as the head and changed only by revocation. It is not a new owner table. Its lifecycle is `ConformanceEvidenceMachine` (`Active`, terminal `Revoked`); expiry is the stored `expires_at` compared with the read time, so no clock writes the record. The lifetime is the registry knob `conformance.evidence_ttl_ms`.

**Why.** The row names a record per tenant, connector and immutable revision, and a read of "the current record". A head always names exactly one current revision, so evidence on the head is that record, atomic with the import and keyed by tenant and connector, which makes another tenant's record unreachable by construction. A new owner table would force a layout lineage row, a pinned digest and an offline upgrade step for no extra capability. Old head rows carry no evidence and read as absent. A pack that re-imports unchanged does not renew the evidence; renewal is a new revision.
## Domain pack run (R097.700)

**Decision.** `Method::DomainPack` carries the manifest inline. `Preview` is a catalog-admin read; `Run` commits one `BatchUpdate` through the mutation gateway (`Route::DomainPack`), the route the finance factor record uses. A relation target must be an entity of the same run or a stored node of the writer's tenant; a node of another tenant is never overwritten.

**Why.** There is no second registry for manifests: the request is the manifest, and its `integrity_sha256` is what makes it trustworthy. One gateway batch gives the durable log, audit and CDC the same view as every other write, without minting a `ChangeEnvelope` inside a handler (envelopes are compiled at the request boundary from a verified context).
- Decision (R002.7, R094.2): the blueprint travels in the optional `body` field of the publish request. It is a `ComponentBody::PromptBlueprint`, not part of the `SystemPrompt` facts. The facts carry only the pin (`body_sha256`, `schema_revision`), and the digest of the definition covers them. The body is canonical JSON (sorted keys, no whitespace) so the pin, the stored bytes and the export agree whatever key order the caller sent. The export carries numbers past double precision as decimal strings with their JSON Pointers, so it is lossless without a second number encoding.
- Decision (R094.3): an import is a publish of the base revision's own draft with only the blueprint pin and body replaced, committed through the one publish path with the base revision as the compare-and-set head. The base is checked against the head before staging (`BLUEPRINT_STALE_BASE`) and again by the owner write, whose `PROMPT_HEAD_STALE` is renamed for the import. A profile refusal (`PROMPT_SCHEMA_INVALID`) is renamed `BLUEPRINT_MALFORMED`. There is no separate operation id: the verified request's idempotency key already makes a retried import one write.
- Decision (R094.8): the receipt fact lives in the existing tenant-scoped write-back idempotency table (`write_back_idempotency`, already documented as one binding per source effect), keyed `source-effect:<component>:<revision>:<receipt digest>`, not in a new table, so the owner layout and its pinned digest do not change. The digest is the key, so a replay is a no-op and the same digest with other bytes is `RECEIPT_DIGEST_REUSED`. The revision existence check reads the committed revision row first (revisions are append-only). The graph edge `cp:appliedToSource` is projected from these rows by R002.12.
- Decision (R002.9): the export and the render share one pinned-prompt reader (`read_pinned_prompt`), so there is one place that checks the revision row, its pin and its engine body. The receipt scope is the verified request tenant, and `receipt_digest` (framed pins, then variables digest, then scope) is one pure function in `medulla-agent-types` so R002.13 recomputes it without a cross-crate call. A schema revision other than the revision's own is `PROMPT_SCHEMA_INVALID`; an unavailable body store is `PROMPT_PRODUCER_UNAVAILABLE`.
- Decision (R094.6): a proposal fact lives in the same write-back idempotency table as the R094.8 receipt, under the `proposal:` key prefix, so no table or layout changes and no second evidence store exists. The row is keyed by payload digest: replay is a no-op, the same digest with another comparison is `PROPOSAL_DIGEST_REUSED`. Authority fields exist on the request only to be refused by name (`PROPOSAL_SELF_APPROVED`).
## R103.6: how a served SPARQL query reads a runtime-imported ontology

**Decision.** `handle_sparql` derives, on every read, a view of the active ontology Turtle of each `SchemaSourceOrigin::Ontology` source composed into the request graph and unions it into the default graph beside the pack graphs. An attached pack is not added, because it has a graph of its own. Of the core vocabulary the evaluator adds the stated edges between classes and between properties alone, for a pattern that names one of their predicates (MEDULLA-FEDERATED-QUERY-R767): packs hang their classes on core classes, and without these edges a path over subclasses ends at the edge of the pack.

**Why.** The composed schema is the only record of an imported ontology, and a derived view of it cannot outlive a revision or a withdrawal. No second store is written; the graph's composed digest joins the result-cache key so a cached answer never survives a schema change.

## R105: one parent-catalog link rule, no standalone ontology

**Decision.** Every connector ontology joins the core through `rdfs:subClassOf` edges. Two functions in `crates/medulla-rdf-update/src/pack.rs` hold the rule: `is_parent_ontology_iri` (`:98`) and `ontology_orphan_classes`. Both entry points use them: `ConnectorPack.Import` and `GraphSchema.ImportOntology`. An `owl:imports` of the parent catalog or one of its modules refuses with `ONTOLOGY_PACK_IMPORTS_CORE`. A declared class with no subclass path to a parent class refuses with `ONTOLOGY_ORPHAN`. Composition still keeps one `pack:` exception for a parent import (`crates/medulla-server-api/src/schema_compose.rs:249`); C-4 records it. There is no `standalone` request, no standalone grant, no warn mode and no environment switch.

**Why.** An import edge pulls the whole core into a pack's identity and lets a pack look linked when its classes are not. A subclass edge is the only link a class query can follow. `R105` and `R107` disagreed about a governed `standalone` exception. `R105` wins (decision TYPED-PACKS-NO-STANDALONE): an orphan can never be stored, so a grant has nothing to cover. The parent-import test of `R105.1` now asserts the refusal. Its row named the earlier acceptance only as a test name. The `ontology-import:` pack requirement that names the parent catalog stays a resolved claim (`R105.1`). It is a requirement annotation, not an `owl:imports` edge.

## R107: release contracts without a standalone exception

**Decision.** The grant record and its refusal code are removed with no replacement (hard cutover). `R107.3` and `R107.4` keep only the contract-release half: `diff_release` runs in `run_import` before the commit, a breaking release is held pending with `CONTRACT_BREAK_PENDING` (first `catalog.contract_break_report_max` breaks), a removed class still named by stored data refuses `CLASS_IN_USE`, and a refused or pending release leaves the active version unchanged. There is no `orphan_report` read op.

**Factual fix.** The earlier `R107.3` text said a grant check runs "where `R105` resolves `standalone`". `R105` never had a `standalone` request: its only orphan control was a warn switch, now removed. An orphan report would always be empty, because an orphan class is refused before commit.

## R107.3 and R107.4: where the release lives

**Decision.** The active release summary (version record, tool field paths with declared types, mapping ids) is a field of the connector's head row, written by the import commit that moves the head. A breaking release is stored as `pending_release` on the same row by one compare-and-set write and never moves the head. Ontology and shapes documents of the prior release are read from the head's own published members, not copied into the summary. The version string is the import record id.

**Why.** One row holds the head and both releases, so a pending release cannot outlive or race the head it was diffed against, and queries keep resolving through the active head with no extra read. The presence of `pending_release` is the `pending` state of `PackReleaseMachine`; approval and rejection (R107.6) move it through that machine.

**Factual fixes.** `rejection_for` is not used: the results carry violations directly, because the first N breaks are data, not an error string. A tool removed as a whole is a pack withdrawal, not a field break, so only fields of tools the release keeps are compared. `CLASS_IN_USE` matches graphs by the record id their `pack:<connector>` source was composed from and by the tenant that source records. Medulla is multi-tenant: one store holds many tenants' graphs, and two tenants that import the same archive get the same record id, so the record id alone does not separate them.

**LAYOUT-REGEN needed** is not required: the head row gains optional fields with serde defaults.

## R107.4: which graphs the class-in-use check reads

**Decision.** The check reads only the importing tenant's graphs that compose its `pack:<connector>` source, chosen from catalog metadata without opening any graph. The `Pack` schema-source origin records the verified tenant whose head it attaches (`GraphSchema.AttachPack` and the pack projection both write it). That origin is part of the graph's schema sources, which the durable catalog row (`graph_meta`) already holds. A resident graph answers from its installed sources. A catalog-only graph answers from its catalog row (`PersistenceBackend::graph_catalog_schema_sources`); it is never lazily opened. A source attached before the tenant was recorded counts for every tenant, and records the tenant the next time the same record is attached. A source never moves to another tenant's pack (`SCHEMA_SOURCE_REGRESSION`).

For a candidate that is fully resident, a class is in use when the graph's `type` label index (the `rdf:type` fold) holds it, or when the class node has an incoming `rdf:type` edge (a resource typed more than once keeps only one folded `type`). For a candidate that is catalog-only, hibernated or not fully materialized, a class is in use when the durable node table holds the class node; that read is a point read by node id, and it counts any stored reference to the class. The check runs on the import's blocking thread and reads engine state with a blocking lock acquisition there; it never blocks a runtime worker.

**Why.** The catalog already records each graph's schema sources, so the tenant goes on the source it describes: one record, no second registry. The label index answers a resident graph in time proportional to the classes checked, not to the graph's triples. A graph that is not resident has no type index in memory, and reading the node table by the class node id fails closed: it can refuse a release that an index would allow, never the reverse. The origin's digest bytes are unchanged for a source with no recorded tenant, so stored graphs keep their composed digest.
**WIRE-REGEN needed:** `PackViolationCode` gained `CONTRACT_BREAK_PENDING` and `CLASS_IN_USE` and `ServerErrorCode` the same two; `medulla/generated/connector_pack.py` is edited by hand and the wire vectors need a refresh.

## R001.100 nested schema compatibility

- The pack entry wire shape gains no field. The nested field schema is the entry's existing `input_schema` / `output_schema` document, and `schema_version`, `compat_revision` and the base digest are top-level `x-medulla-*` members of that document, so the section digest already binds them and the pack digest, the archive builder and the generated clients are unchanged (one source of truth, no second registry).
- The active release (`PackRelease.schemas`) records each entry's schema (key: entry URI plus `#in` or `#out`) with its digest and, when it replaced another, the verdict, base digest and changed paths. `judge` runs `judge_schemas` before the release diff: a base digest the active release does not hold is `PACK_PLAN_STALE`, a `Breaking` verdict is `PACK_SCHEMA_INCOMPATIBLE`; both refuse before anything commits and leave the head unchanged. Import dispatches no tool.
- The requirements row named `validate_schema` at `validation.rs:399`; the function is at line 505, corrected in the row (a factual path fix, not a narrowing).
- WIRE-REGEN: `PackViolationCode` gains `PACK_SCHEMA_INCOMPATIBLE` and `PACK_PLAN_STALE`; `medulla/generated/connector_pack.py` is edited by hand in the same commit.

## R002.12 native-component projection
- The pack worker stays a single consumer on the pack import topic (R054), so native component events are drained by a second durable consumer, `native-component-projection`, on the component revision topic. Both are started by `connector_pack_projection::spawn` and share the worker's claim, settle, tenant and service-identity helpers.
- One `PromptRevision` node per component and entry revision (`prompt-revision:<component>:<revision>`): a re-delivered or stale event finds its node and writes nothing, so an old event never overwrites or hides a newer revision. Dependencies become `ComponentRef` nodes with a typed `requires` edge carrying the pinned definition digest.
- The write goes through the existing graph gateway under the projection service identity. The gateway context assembly that `commit_pack_projection` held inline is now `commit_internal_graph_write`, used by both projections (one path, no copy).
- The tenant graph is `component__<digest>` (`native_component_projection_graph_name`), hashed like the pack graph so the name leaks nothing. A failed write that may succeed later leaves the lease unresolved (redelivered); a refused one is rejected as a failed projection and can be rewound through the Agent Library outbox operator.
- The requirements row named `commit_schema_projection` as the admission helper; that helper carries pack documents only, so the row text now names the shared gateway commit. This is a mechanism correction, not a narrowing of the proof.

## R100.3 to R100.5: skill package rendering on read

- A skill's ontology references are the whitespace-separated component ids of its `ontology_refs` front-matter key, recorded by the pack importer as the attribute `skill.ontology_refs`. A reference is defined when a published ontology component of that id exists in the reading tenant; anything else renders as `RENDER_DANGLING_ONTOLOGY_REF` naming the term.
- The listing loads each skill's body from the engine body store before the pure projection runs (`read_skill_body`, behind the `blob` feature; without it no body is readable and the row says `RENDER_BODY_MISSING`). Nothing is cached: every list and lookup renders from what it just read.
- A skill row carries `package` (the rendered package with graph revision and content digest) and `package_refusal` (the typed refusal text when no package could render). The graph revision of a package is the skill's `entry_revision`; its code delta is the pack's `source_revision` and its digest.
- The L3 proofs are hosted in the `medulla-handler-admin` served pack harness: `medulla-capabilities` cannot reach `medulla-server-consensus` (decision FQ-R707.6).
- Wire change: `FleetSkillRow` gains `package` and `package_refusal` (hand-edited in `medulla/generated/fleet_catalog.py`); a wire-vector refresh is needed. New codes `RENDER_BODY_MISSING` and `RENDER_DANGLING_ONTOLOGY_REF` are registered in `server_error_code.rs`.
**Wire.** The new entry kind, six violation codes and the `external_coverage` field of the inspection change the wire; the generated Python models and the wire vectors are regenerated by the gate (WIRE-REGEN). `medulla/generated/connector_pack.py` carries the new enum member.
## Decision: the catalog write guard (R108.4)

- One pure guard (`check_catalog_write`, `flag_ownerless`) decides; the route supplies the facts. The class hierarchy is the subclass closure of `cat:Asset` in the embedded catalog ontology, and the marking of a person field is the `catn:fieldMarking` annotation on its property (`cat:email` and `cat:phone` carry `pii`). The ontology is the one source for both.
- The markings a writer holds are its verified request scopes of the form `marking:<name>`, read from the carrier of the request's read authority. A wildcard scope grants no marking: a marking is always an explicit grant.
- The guard runs in `handle_add_triples` before the integrity check and before the write lands, so a refusal changes nothing (the write runs on a staged copy that a refused response discards). It applies to asset nodes the catalog mints (subject prefix `urn:medulla:asset:`); other subjects keep the existing integrity-policy path, which several served fixtures rely on.
- A node declared without `cat:hasOwner` commits with `cat:flag "owner_missing"`, as `emit_asset` does. The stewardship report of R802.8 lists it.
- `emit_asset` writes only family classes that are fixed constants under `cat:Asset`, so it cannot emit an orphan class. The Agent Library publish route that commits emitted nodes (R108.3) calls the same guard through its commit path.

## Open metadata sync adapter placement (R110.5)

**Decision.** `OpenMetadataSyncAdapter` lives in `crates/medulla-virtual-graph/src/open_metadata_sync.rs`, beside the `SyncAdapter` trait and `ArchitectureSyncAdapter`, not in `medulla-catalog-types`: the virtual-graph crate depends on the catalog types, so an adapter there would close a dependency cycle. The pure mapping stays in `medulla-catalog-types` (`inbound_mutations`, `outbound_record`); the type view is read once from the ontology annotations in `medulla-rdf`.

**Why.** One adapter table, one trait, one place for adapters; the ontology stays the only source of the type mapping. A relationship becomes a node of its edge class because the sync batch writes nodes only. A classification or relationship type with no catalog class is left out of the digest and of the writes; R110.6 reports it.

## Domain pack refusals and evidence (R097.701)

**Decision.** Three manifest refusals have their own registered codes: `DOMAIN_PACK_INTEGRITY_MISMATCH` (digest), `DOMAIN_PACK_MAPPING_INVALID` (empty selector, or a target its class does not declare) and `DOMAIN_PACK_CLASS_UNKNOWN` (a mapping onto a class absent from the target graph's composed ontology). `DOMAIN_PACK_INVALID` stays for bounds and names. The composed ontology a pack's mapping resolves against is the target graph's composed schema: the core plus every admitted pack, because packs roll up to the core (R105). It is the same vocabulary `GraphSchemaClasses` serves, read through one function in `medulla-server-ops` (`terms::composed_vocabulary`) by both `Preview` (after the caller's read-access check on the graph) and `Run`. A mapping names either a class the manifest declares (its target must be declared on it) or a composed class (its target must be a composed property or relation); a class in neither is unknown. The resolved manifest adds the composed classes the mappings use, so evaluation and the integrity digest are unchanged. Each promoted node carries `domain_pack`, `domain_pack_version`, `domain_pack_integrity_sha256` and `domain_pack_source` (the source row id, or the markdown artifact id); the source is recorded by evaluating row by row, so the evaluator's output is unchanged.

**Why.** One code per refusal cause lets a caller act without parsing text. Evidence on the node keeps every promoted fact traceable to the exact manifest revision and source without a second store.

**Spec fix.** None to the row text. WIRE-REGEN: two new codes in the error-code contract.

## Read-only claim premises and the pack end-to-end proof (R045.7, R045.9)

**Decision.** The `HarnessConfig` premise builder (MEDULLA-DECISION-ENGINE-R128.8) already existed, so `require_supported_question_kind` no longer refuses the kind; the R045.7 row text that said it did was a factual error and is corrected. The read-only label is built by `read_only_claim_premises` in the harness-config family: one Claim premise per declared tool the request tenant's library holds with a read-only claim, labelled `unproven` for an MCP hint and `certified` otherwise. The capability rules project `read_only_hint` as a class only for a connector or certified declarer, and `read_only_unproven` as its own class otherwise.

**Why.** One source of truth for the fact (`PackAnnotations::read_only_unproven`, stored on the tool facts at admission), no second registry, and the lookup is by component id inside the request tenant, so another tenant's tool never contributes a premise.

**R045.9 location.** The proof drives a served pack import and a served decision over one store. The pack-import harness is private to `medulla-server-served-tests`, so the test lives there (the row named a root-crate file that could not reach it); the row text, test-spec and this note say so. Tool sizes are read back from the imported components' stored facts.
## R805.7: how usage becomes data product proposals
Decision: a `UsageCluster` analytics job clusters the `asset_usage.reads` series of the caller's tenant and graph per usage period. A cluster is two or more assets that at least `data_product.cluster_min_principals` principals each read in the same period, built greedily over sorted asset names. The owner candidate is the common principal with the most reads (lowest id on a tie) and is the reviewer of the `open` change request that holds the proposal. Why: the jobs layer refuses server-side graph-row reads (`reads_graph_rows_server_side`), so the glossary bindings come from the caller as inline input, exactly as the association job takes its transactions; the proposal and its change request publish as one typed row through the durable analytics-result path, so both are graph facts that survive restart.

## Operational metadata views (R108.8)

**Decision.** Query history, execution frequency, last use and user activity are a plan source, `Op::UsageScan { view }` (UQL `USAGE QUERIES` / `USAGE ASSETS`), not a served method and not a new counter. The served query dispatch already counts each answered question per asset and principal in `asset_usage.queries`; that series now also carries the question digest as a `query` tag, so the top-queries view ranks digests. A question that read several assets wrote one point per asset, so its runs by one principal are the most any one asset recorded. `USAGE ASSETS` adds the `ToolCall` nodes of the caller's narrowed graph view whose `valid_from` falls in the window, each one use of its `tool_name`, and counts the distinct `RunTrace` nodes with an edge to those calls. The window is the registry knob `catalog.top_queries_window_days`.

**Why.** The row asks for a view inside the query engine over existing provenance. A plan source composes with `LIMIT`, `WHERE` and fusion, reuses the served read chokepoint (tenant from the verified carrier, graph view narrowed before any answer) and needs no second store. The digest is computed from what the caller sent, so the log never holds a result row. A plan that reads the usage log is never result-cached, since the log changes without a graph write. Wire change: `Op::UsageScan` and `UsageView` (hand-edited Python model; wire-vector refresh needed, see WIRE-REGEN).

## Review

- Author: the crate-split spec lane, which re-pointed paths and added row clauses
- Reviewer: independent-review-split-B
- R-1: R051 cited `crates/medulla-handler-admin/src/graph_schema.rs`, now a test-module root; the handlers live in `medulla-handler-admin-schema`. Closed by: MEDULLA-TYPED-PACKS-R051
- R-2: R051 line cites for the gateway route, `attach_dynamic`, `GraphSchemaSource` and `composed_digest` were stale. Closed by: MEDULLA-TYPED-PACKS-R051
- R-3: R097.2.3 cited `apply_pack_source` in the moved file and stale lines for the import chain. Closed by: MEDULLA-TYPED-PACKS-R097.2.3
- R-4: R097.2.5 cited itself for upgrade but stated no upgrade; the stored coverage now has only the bound form. Closed by: MEDULLA-TYPED-PACKS-R097.2.5
- R-5: R002.1 cited `run_import` at line 66 and `read_engine_body` at 205; they are at 99 and 211. Closed by: MEDULLA-TYPED-PACKS-R002.1
- R-6: R002.2 cited `commit.rs:58` and `planning.rs:317`; the functions are at 81 and 427. Closed by: MEDULLA-TYPED-PACKS-R002.2
- R-7: R002.3 cited `resolve_component` at `planning.rs:260`; it is at line 370. Closed by: MEDULLA-TYPED-PACKS-R002.3
- R-8: R002.4 cited `withdraw_absent` at `planning.rs:353`; it is at line 463. Closed by: MEDULLA-TYPED-PACKS-R002.4
- R-9: R002.6 cited `handle_component_content` at line 16; it is at line 17. Closed by: MEDULLA-TYPED-PACKS-R002.6
- R-10: R062 cited the record table at `catalog.rs:33`; the `GraphSchema` record is at line 34. Closed by: MEDULLA-TYPED-PACKS-R062
- R-11: R090.1 cited `to_turtle` at line 45 and the fixture constant at 110; they are at 80 and 216. Closed by: MEDULLA-TYPED-PACKS-R090.1
- R-12: R108.3 said three arms call `commit_asset`; `data_product.rs` calls it too. Closed by: MEDULLA-TYPED-PACKS-R108.3
- R-13: five added Outcome sentences ran past 20 words. Closed by: MEDULLA-TYPED-PACKS-R110.6
## Grounding

- Caller: the served `ConnectorPack` method reaches `handle_connector_pack` (`crates/medulla-handler-admin/src/admin/connector_pack.rs:44`), which routes every `ConnectorPackOp` variant.
- Entry point: `serve_import` (`crates/medulla-handler-admin/src/admin/connector_pack.rs:163`) runs `bind_import_context` (`:299`), `preflight_import` (`:329`) and `validate_and_commit` (`crates/medulla-handler-admin-schema/src/admin/connector_pack/import.rs:78`).
- Index validation: `validate_index` (`crates/medulla-handler-admin-pack-validation/src/admin/connector_pack/import/validation.rs:34`).
- Tenant binding: `validate_import_identity` refuses `ACCESS_DENIED` when the request tenant differs from the verified tenant (`crates/medulla-handler-admin/src/admin/connector_pack.rs:364`).
- Pack key: `pack_tenant_key` returns the verified request tenant (`crates/medulla-persistence-catalog-ledgers/src/connector_pack.rs`).
- Importer authority: `authorize_importer` (`crates/medulla-handler-admin/src/admin/connector_pack.rs:532`) refuses `IMPORTER_MISMATCH`; `bootstrap_importer` (`:548`) reads the environment bootstrap value.
- Action map: `ConnectorPackOp::authz_action` (`crates/medulla-catalog-types/src/connector_pack/ops.rs:241`) maps import to `agent:pack-control` and the admin operations to `admin:connector-pack`.
- Glossary model: `GlossaryTerm` and `GlossaryOp` live in `crates/medulla-catalog-source-types/src/glossary.rs:31` and `:189`; the served wiring is `dispatch_glossary` (`crates/medulla-server-graph-served-methods/src/dispatch/glossary.rs`, `MEDULLA-TYPED-PACKS-R801.3`); `MEDULLA-TYPED-PACKS-R801.8` adds the `ReadGlossary` read and the `source_ontology` field, and `PIPE-PAGES-R072` (pipelines) is the published-page consumer behind `contracts/ontology-glossary-read.md`.
- Capability row: `crates/medulla-capabilities/src/domains/storage.rs:28` declares `ConnectorPack` with `DurabilityDomain::ControlRedb`.
- Data store: the pack head and member tables of `AgentLibraryStore`, read by `connector_pack_importer` (`crates/medulla-persistence-catalog-ledgers/src/connector_pack.rs`).
- Projection: `prepare_connector_pack_projection` (`crates/medulla-persistence-catalog-ledgers/src/connector_pack/projection.rs`) plans one head and `commit_connector_pack_projection` (`:223`) commits it.
- Projection graph: `pack_projection_graph_name` (`crates/medulla-catalog-types/src/connector_pack/ids.rs:27`) derives the graph name from the tenant and the connector.
- Projection actor: `originator_context` (`crates/medulla-handler-admin/src/connector_pack_projection.rs:657`) commits as the importer under `CONNECTOR_PACK_PROJECTION_SCOPES` (`crates/medulla-jobs/src/actor_authority.rs:55`).
- System tenant: `RESERVED_SYSTEM_TENANT` (`crates/medulla-mutation-types/src/mutation_scope/identity.rs:13`).
- Parent catalog rule: `is_parent_ontology_iri` (`crates/medulla-rdf-update/src/pack.rs:98`) and `validate_ontology_imports` (`crates/medulla-rdf-update/src/pack.rs:60`).
- Clustered refusal: `LOCAL_ONLY_METHODS` (`crates/medulla-server-mutation/src/mutation/plan.rs:760`).
- Existing rows: MEDULLA-TYPED-PACKS-R001 (contract types), MEDULLA-TYPED-PACKS-R003 (import boundary), MEDULLA-TYPED-PACKS-R007 (importer binding), MEDULLA-TYPED-PACKS-R015 (importer authority), MEDULLA-TYPED-PACKS-R074 (projection grant), MEDULLA-TYPED-PACKS-R105 (parent link).
- Cross-repo rows: MEDULLA-PLACEMENT-R790.3 names the originator a background projection commits as.

## Assumptions

- A-1: A served import binds the pack to the verified request tenant. Status: resolved-by-fact `crates/medulla-handler-admin/src/admin/connector_pack.rs:358`. Decision: the code refuses `ACCESS_DENIED` on a tenant mismatch today, and D-1 moves pack ownership to the system tenant.
- A-2: Import authority today is a per-connector importer binding. Status: resolved-by-fact `crates/medulla-handler-admin/src/admin/connector_pack.rs:532`. Decision: D-1 replaces the binding with a pack-administration role grant.
- A-3: The background projection commits as the importer named on the import record. Status: resolved-by-fact `crates/medulla-handler-admin/src/connector_pack_projection.rs:657`. Decision: D-1 adds the role check on that originator.
- A-4: Row status markers stay as written. Status: decided D-3. Decision: status is computed from evidence, so this pass changes no `(planned)` marker.
- A-5: The core catalog size in rows follows the code assertion. Status: resolved-by-fact `crates/medulla-graph-schema-sources/src/lib.rs:2024` (the assertion that `sources.core.len()` is 79). Decision: MEDULLA-TYPED-PACKS-R105.10.4 states 79 sources.

## Gap sweep

- crud: MEDULLA-TYPED-PACKS-R007
- consumers: MEDULLA-TYPED-PACKS-R018
- config: MEDULLA-TYPED-PACKS-R807
- docs: MEDULLA-TYPED-PACKS-R067
- observability: MEDULLA-TYPED-PACKS-R108.8
- security-privacy: MEDULLA-TYPED-PACKS-R087
- performance: MEDULLA-TYPED-PACKS-R058
- deploy: MEDULLA-TYPED-PACKS-R012
- non-goals: MEDULLA-TYPED-PACKS-R020

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6
- cross-repo-index: none found; MEDULLA-PLACEMENT-R790.3 names the same originator rule that the projection follows, and no other repository owns a `MEDULLA-TYPED-PACKS-` row
- constitution: none found; every row routes through the one dispatch chokepoint and keeps refusals typed
- ecosystem-boundaries: none found; medulla owns records, storage and ontology, and the pack client rows stay in this repository's Python package
- C-1: Pack heads, members and projection graphs are keyed to the verified request tenant (`crates/medulla-persistence-catalog-ledgers/src/connector_pack.rs`, `crates/medulla-catalog-types/src/connector_pack/ids.rs:27`). Rows MEDULLA-TYPED-PACKS-R101.9, MEDULLA-TYPED-PACKS-R041.1, MEDULLA-TYPED-PACKS-R106.6, MEDULLA-TYPED-PACKS-R107.6 and spec.md User Story 2 assume per-tenant packs. Owner decision D3 puts connector pack graphs in the engine's system tenant, read by every tenant. Resolution: decided D-1; owner decision D3 sets the target.
- C-2: Rows MEDULLA-TYPED-PACKS-R015, MEDULLA-TYPED-PACKS-R020 and MEDULLA-TYPED-PACKS-R038 and `authorize_importer` (`crates/medulla-handler-admin/src/admin/connector_pack.rs:532`) take import authority from a per-connector importer binding with an environment bootstrap. Owner decision D3 takes it from a pack-administration role grant. Resolution: decided D-1; owner decision D3 sets the target.
- C-3: The projection job commits as the importer under the scopes `kg:read` and `kg:write` (`crates/medulla-jobs/src/actor_authority.rs:55`), with no role check. It refuses a missing importer with `CONNECTOR_PACK_NO_ORIGINATOR`. Owner decision D3 requires the originator to hold the pack-administration role, else `ACCESS_DENIED`. Resolution: decided D-1; owner decision D3 sets the target.
- C-4: MEDULLA-TYPED-PACKS-R105 refuses a pack `owl:imports` of the core with `ONTOLOGY_PACK_IMPORTS_CORE`. The runtime accepts that import (`crates/medulla-rdf-update/src/pack.rs:77`) and composition keeps it (`crates/medulla-server-api/src/schema_compose.rs:249`). Only the build check `refuse_modules_importing_core` (`crates/medulla-core/src/ontology_codegen.rs:176`) refuses it. Resolution: decided D-2; the row keeps its specified refusal.
- C-5: MEDULLA-TYPED-PACKS-R107.1 says no standalone grant record exists, but `StandaloneGrant` is declared at `crates/medulla-catalog-types/src/connector_pack/contract_version.rs:41`. Resolution: decided D-4; the no-standalone decision of R105 stands.
- C-6: Some row texts state behaviour that the code does not have, and the readiness clauses follow the code. Examples: MEDULLA-TYPED-PACKS-R040 truncates violations after collecting them (`crates/medulla-handler-admin-schema/src/admin/connector_pack/import/planning.rs:828`). MEDULLA-TYPED-PACKS-R073 names 64 core sources, but the bound is 96 (`crates/medulla-catalog-schema-types/src/graph_schema.rs:36`). MEDULLA-TYPED-PACKS-R094.1 refuses `BODY_DIGEST_MISMATCH`, not `CONTENT_DIGEST_MISMATCH`. MEDULLA-TYPED-PACKS-R108.3 logs a failed emit and returns no `CATALOG_EMIT_FAILED` (`crates/medulla-server-router-arms/src/dispatch/router/catalog_emit.rs:66`). Resolution: decided D-5; clauses follow the code, row text keeps the target.

## Decisions

- D-1: Owner decision D3 is binding. Connector pack graphs belong to the engine's system tenant, and every tenant reads them. Only the served pack import writes them. Import authority comes from a pack-administration role grant. A background import job commits as its originator, who must hold that role, else `ACCESS_DENIED`. Rows R007, R015, R020, R038, R074 and R101.9 carry a `Target (D-1):` sentence with this end state. Their other text and their readiness clauses state the current code. The gap is the open work of those rows.
- D-2: MEDULLA-TYPED-PACKS-R105 keeps its specified refusal as the target behaviour, and its served test stays planned. The runtime acceptance and the composition exception are the current state that the row removes.
- D-3: This pass writes readiness clauses from the code and fixes stale paths and line numbers. It changes no status marker and no row meaning.
- D-4: The decision TYPED-PACKS-NO-STANDALONE of MEDULLA-TYPED-PACKS-R105 stands. No served path issues a `StandaloneGrant`; only a test builds one (`crates/medulla-types/tests/pack_contract.rs:26`).

- D-5: A row text keeps its specified behaviour, and its readiness clauses state the current code. The gap between them is the open work of that row. Its bound test proves the row when the code changes. Stale paths and line numbers are fixed in the row text, because they change no meaning.
- D-6: The D-1 move of existing pack heads, members and graphs into the system tenant needs a stored-data migration. No row of this spec defines it yet. The owner files that row before the D-1 code change lands. Until then the upgrade cell of R101.9 states the current key format.

## Alternatives

- Keep per-tenant pack graphs, one copy per tenant. Rejected: owner decision D3 puts one copy in the system tenant, and per-tenant copies multiply storage and drift.
- Keep the per-connector importer binding as the import authority. Rejected: owner decision D3 names a role grant, which the one authorization model already checks.
- Let the projection job act as a service identity. Rejected: MEDULLA-PLACEMENT-R790.3 requires a job to commit as its originator.
- Rewrite the whole row text to the D3 target now. Rejected: the clauses must state the current code, so each row adds one target sentence instead.

## Review

- Author: spec-readiness author agent T
- Reviewer: spec-readiness reviewer agent TPC-R
- R-1: The clauses of R002.11, R803.1, R108.12 and R109.7 sat inside code spans after the pipe repair. Closed by: MEDULLA-TYPED-PACKS-R109.7
- R-2: The repair also dropped a space before an escaped pipe in R087 and added spaces in R803.1 and R108.12. Closed by: MEDULLA-TYPED-PACKS-R087
- R-3: R019 listed R700.8 while R700.8 lists R019, a new dependency cycle. Closed by: MEDULLA-TYPED-PACKS-R019
- R-4: R019 limited supporting files to graph skills, but `validate_skill_file` accepts them for any skill. Closed by: MEDULLA-TYPED-PACKS-R019
- R-5: Rollup R096 listed R074 while R074 lists R096, a dependency cycle. Closed by: MEDULLA-TYPED-PACKS-R096
- R-6: Rollup R105 listed R071.2 and R102.3, which close two cycles back to R105. Closed by: MEDULLA-TYPED-PACKS-R105
- R-7: R108.14 listed R109 while R109 extends R108.14 and lists it, a dependency cycle. Closed by: MEDULLA-TYPED-PACKS-R108.14
- R-8: D-1 left the D3 end state in no row, so an implementer had no row to build. Closed by: decided D-1
- R-9: The D3 tenant move needs a stored-data migration that no row defines. Closed by: decided D-6
- R-10: R003 cited `preflight_import` at line 308, but it starts at line 329. Closed by: MEDULLA-TYPED-PACKS-R003
- R-11: R007 named absent functions `serve_bind`, `serve_unbind`, `serve_retire` and stale lines 201 and 229. Closed by: MEDULLA-TYPED-PACKS-R007
- R-12: The C-1 to C-3 code facts were checked against the cited lines and hold. Closed by: MEDULLA-TYPED-PACKS-R101.9
## R823: instance data in schema members

**Decision.** The schema cap is not raised; individuals leave the schema. A schema member is vocabulary; a typed individual is seed catalog data.

**Why.** The cap counts the delivered members (MEDULLA-TYPED-PACKS-R061.1). The composed N-Triples projection (`compose_pack_documents`) writes every statement with full IRIs on its own line, and it is stored in parts. A survey of every connector pack on current sources measured that projection at about 3.4 times the Turtle size; the figures below use it. Of 79 packs, 8 already exceed 2 MiB and two more are within 4 KiB of it (seven of the eight fail to project on the published engine: the import is accepted and the projection fails with `ATTACH_PACK_SCHEMA_TOO_LARGE`), and in every one of them more than 96 percent of the triples are individuals (generated tool-use contracts, workflow steps and parameter bindings). Raising the cap moves the problem: the same individuals also pass through `validate_rdf_unions` (100,000-triple budget and a tableau step budget) and are held in memory as part of the schema digest. The seed catalog already has the right bounds, validation and replacement semantics (R104).

**Rule alternatives.** (1) Refuse every typed subject that is not meta-vocabulary, with no exceptions: this also refuses access contracts, ingest contracts, surface links, virtual mappings and object-model declarations, which the importer reads from the ontology member and which cannot move to the seed (the seed is not read by those paths). Rejected. (2) Refuse by size only: connectors would learn about the layering problem at the cap, one package at a time. Rejected. (3) The rule of R823.1: meta-vocabulary plus a closed list of engine declaration classes. The list is the only place a type is exempt, and a test ties it to the core modules.

**Catalog vocabulary.** The contract and workflow individuals use properties the connector declares itself. Under R104.4 those are `domain` predicates and a seed triple using one refuses `SEED_BULK_DATA`. Options: a second schema source per pack with role `catalog` (changes composition, digests and the one-source-per-pack identity), an archive-declared role (the importer deliberately never reads a role from the archive), or a per-property, per-part annotation (R823.2). The annotation was chosen: it admits one property in one part, the seed bounds still hold, and it needs no change to the schema source model. A pack can mark every property it declares; the exposure is bounded by 50,000 triples, 8 MiB and SHACL, and bulk records still reach the engine only through ingest.

**Consumers.** `AgentExecutionAnswer` reads the caller's request-graph view and `sync_authorities` reads schema source documents. Both see contracts through the ontology member today. The seed catalog lands in the connector's pack projection graph, so both need a second input (R823.6).

**Sources.** The survey measured each pack as the union of its `ontology` and `shapes` members plus the rendered contracts, one deduplicated N-Triples line per triple, blank nodes scoped by member URI, as `compose_pack_documents` does. The SDK measures with pyoxigraph, the parser and writer family of the engine; the count equals the engine's at the bound (a pack of exactly 2,097,152 bytes projects, one of 2,097,153 fails), so the build refuses what the engine would.

**Sub-parts.** One body per part capped every catalog at 8 MiB and 50,000 triples, and the two largest catalogs would meet that bound next. A part is therefore a numbered list of bodies (`seed://<part>/<n>`), each within the same bounds and replaced alone, and the whole import is bounded by a settings knob rather than a fixed cap. The SDK buckets triples by the SHA-256 of the subject IRI over a power-of-two count, so an unchanged subject keeps its sub-part and doubling the count moves a subject from bucket `b` to `b` or `b + n`; alternatives (fill in sorted order, or bucket modulo any count) renumber many sub-parts when one subject is added, which defeats the per-sub-part replacement.
