# MEDULLA-MEDIA-VOCAB — Research

## Grounding

- Vocabulary module: `crates/medulla-core/ontology/media-v1.ttl:658` declares `:MediaWork`, the root of MEDULLA-MEDIA-VOCAB-R001.1.
- Content module: `crates/medulla-core/ontology/content-v1.ttl:25` declares `:Feed` for MEDULLA-MEDIA-VOCAB-R002.1.
- Reused transcript classes: `crates/medulla-core/ontology/personal-v1.ttl:194` (`:Transcript`) and `crates/medulla-core/ontology/personal-v1.ttl:224` (`:TranscriptSegment`).
- Production loader: `crates/medulla-graph-core/src/graph/schema_sources.rs:1369` registers the media module, and `crates/medulla-graph-core/src/graph/schema_sources.rs:1458` registers the content module.
- Vocabulary tests: `crates/medulla-core/tests/media_vocab_a.rs:40` (`load`) parses each module for MEDULLA-MEDIA-VOCAB-R001.1 to MEDULLA-MEDIA-VOCAB-R020.2.
- Mapping helpers: `crates/medulla-core/tests/media_vocab_a.rs:1323` (`apply_mapping`) and `crates/medulla-core/tests/media_vocab_a.rs:3732` (`assert_mapping_rows_resolve`).
- Source authority: `crates/medulla-virtual-graph/src/source_selection/live.rs:293` (`connected_sources_from_turtle`) and `crates/medulla-graph-core/src/graph/schema_sources.rs:515` (`attach_dynamic`).
- Ingest entry: `crates/medulla-protocol-types/src/protocol/method/method_10.rs:313` (`SourceIngest`) carries tags, papers, bookmarks and media derivations.
- Media tags: `crates/medulla-h-ingest/src/source_ingestion/media_tag.rs:60` (`materialize_media_tags`) for MEDULLA-MEDIA-VOCAB-R001.100.2.
- Meeting transcripts: `crates/medulla-core/src/meeting_transcript.rs:95` (`apply_revision`) and `crates/medulla-server-graph/src/dispatch/graph_pipeline/meeting_transcript.rs:19` (`route_meeting_transcript`).
- Bookmarks: `crates/medulla-h-retrieve/src/bookmark.rs:269` (`search`) and `crates/medulla-h-query/src/query/bookmark_relations.rs:77` (`relations`).
- Papers: `crates/medulla-h-ingest/src/paper_ingest/validate.rs:119` (`validate_paper`) and `crates/medulla-h-ingest/src/paper_ingest/cites.rs:37` (`write_citations`).
- Media memory: `crates/medulla-work-types/src/memory.rs:607` (`MediaAttachment`), `crates/medulla-modality/src/media_memory.rs:116` (`plan_media_write`) and `crates/medulla-h-graph-gateway/src/graph_ops/memory_surface.rs:565` (`admit_remember`).
- Media store: `crates/medulla-h-ingest-repository/src/blob.rs:573` (`handle_media_tombstone`) and `crates/medulla-server-blob/src/blob/media.rs:21` (`media_holder`).
- Refusal registry: `crates/medulla-decision-types/src/decision/code_registry.rs:305` (`module_tables`), owned by MEDULLA-DECISION-ENGINE-R010.100.
- Existing rows: MEDULLA-TYPED-PACKS-R105.8 (media module in the parent catalog) and MEDULLA-TYPED-PACKS-R105.10.4 (content module registration).
- Cross-repo rows: SCION-SOURCE-INGEST-R005.8, ARBORA-OPS-R065.4, OVERSTORY-APPS-R001.6, MERISTEM-HARNESS-CYCLE-R068 and CONN-POSTIZ-AGENT-R009; each has a document in `contracts/`, except the post-to-stream link.

## Assumptions

- A-1: The `mv:` and `cv:` prefixes are documentation prefixes only. Status: resolved-by-fact `crates/medulla-core/ontology/media-v1.ttl:1`. Decision: every term stays in the one core namespace.
- A-2: Production loads `content-v1.ttl`. Status: resolved-by-fact `crates/medulla-graph-core/src/graph/schema_sources.rs:1458`. Decision: rows cite the registered entry, and its shapes stay test-only.
- A-3: Citation edges need the cited paper ids from the connector side. Status: resolved-by-fact `crates/medulla-h-ingest/src/paper_ingest/cites.rs:37`. Decision: Medulla reads `citation_edges` from the paper payload and adds no second path.
- A-4: The vision producer of media tags stays with its owner. Status: decided D-1. Decision: no row names the producer, and a tag carries only a producer id.
- A-5: A row whose cited code differs from its text keeps its target. Status: decided D-2. Decision: the clauses state the current code, and the gap is listed under Contradictions.

## Gap sweep

- crud: MEDULLA-MEDIA-VOCAB-R657.1
- consumers: MEDULLA-MEDIA-VOCAB-R001.101.3
- config: MEDULLA-MEDIA-VOCAB-R650.4
- docs: MEDULLA-MEDIA-VOCAB-R005.4
- observability: n/a: no row adds a metric or a trace event; provenance digests on nodes are evidence, covered by MEDULLA-MEDIA-VOCAB-R650.5
- security-privacy: MEDULLA-MEDIA-VOCAB-R001.102.4
- performance: MEDULLA-MEDIA-VOCAB-R650.6
- deploy: n/a: the modules ship inside the engine binary through `include_str!`, so no deploy step changes
- non-goals: n/a: spec.md "Scope and interfaces" excludes bulk media ingest and the archive, file and genealogy vocabularies

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-9, C-10, C-11, C-12, C-13, C-17, C-18
- cross-repo-index: C-14, C-15
- constitution: C-16
- ecosystem-boundaries: none found; connector operations stay in pointer rows MEDULLA-MEDIA-VOCAB-R028 to MEDULLA-MEDIA-VOCAB-R033, owned by connector repositories
- C-1: Rows MEDULLA-MEDIA-VOCAB-R002 to MEDULLA-MEDIA-VOCAB-R003.1 and spec.md said `content-v1.ttl` was unregistered. MEDULLA-TYPED-PACKS-R105.10.4 registers it. Resolution: resolved MEDULLA-TYPED-PACKS-R105.10.4; the rows and spec.md now cite `schema_sources.rs:1458`.
- C-2: MEDULLA-TYPED-PACKS-R105.8 also specifies classes of `media-v1.ttl`, such as `:MediaItem`. Resolution: decided D-3.
- C-3: MEDULLA-MEDIA-VOCAB-R002.5.3 asks for one `:cites` edge per declaration. `cites.rs:55` writes one edge per distinct cited paper. Resolution: decided D-2.
- C-4: MEDULLA-MEDIA-VOCAB-R650.2 sets `derived_from` to the citing node. `plan_media_write` sets the blob digest, and `MemoryRemember` calls only `match_derivation`. Resolution: decided D-2.
- C-5: MEDULLA-MEDIA-VOCAB-R650.3 and MEDULLA-MEDIA-VOCAB-R650.4 name four parameters and a chunk read. The code takes five parameters and reads the manifest. Resolution: decided D-2.
- C-6: MEDULLA-MEDIA-VOCAB-R001.101.2 marks summaries stale on a correction only. The code marks them stale on append, correct and delete. Resolution: decided D-2.
- C-7: MEDULLA-MEDIA-VOCAB-R001.100.3 expects `ResultPayload::Null` and a cross-tenant case. The code answers JSON null, and the test has no cross-tenant case. Resolution: decided D-2.
- C-8: MEDULLA-MEDIA-VOCAB-R001.102.5 lists `BOOKMARK_EMBEDDER_AMBIGUOUS`. One tenant binding makes that code unreachable inside `search`. Resolution: decided D-2.
- C-9: MEDULLA-MEDIA-VOCAB-R001.103 lists `EXPLANATION_ARTIFACT_EXTERNAL_DEPENDENCY`. No code refuses it yet. Resolution: decided D-2.
- C-10: MEDULLA-MEDIA-VOCAB-R005.3 and MEDULLA-MEDIA-VOCAB-R016.3 to MEDULLA-MEDIA-VOCAB-R019.3 specify abstaining legs. Their tests answer fully. Resolution: decided D-2.
- C-11: MEDULLA-MEDIA-VOCAB-R005.4 and its fourteen siblings expect "media-v1 / content-v1". Each test reads one module name per connector. Resolution: decided D-4.
- C-12: MEDULLA-MEDIA-VOCAB-R014.1, MEDULLA-MEDIA-VOCAB-R015.1 and MEDULLA-MEDIA-VOCAB-R017.1 to MEDULLA-MEDIA-VOCAB-R019.1 name mapping helpers. Their tests check terms only. Resolution: decided D-2.
- C-13: MEDULLA-MEDIA-VOCAB-R020.1 loads media, retrieval and content. The test loads the media schema only. MEDULLA-MEDIA-VOCAB-R654 names an L3 test, which is a unit test. Resolution: decided D-2.
- C-14: The seam document named the default-content rows of five connectors. The rows depend on their `R002` rows. Resolution: resolved CONN-SCHOLARX-CONNECTOR-CONTENT-R002; `contracts/connector-operations.md` now names each row's owner.
- C-15: CONN-AUDIO-TRANSCRIBER-R005 and CONN-AUDIO-TRANSCRIBER-CONNECTOR-CONTENT-R002 both specify the transcript list operation. Resolution: resolved CONN-AUDIO-TRANSCRIBER-R005; MEDULLA-MEDIA-VOCAB-R028 depends on the served-tools row.
- C-17: MEDULLA-MEDIA-VOCAB-R001.102.2 listed `BOOKMARK_RECORD_INVALID` under search. Only `map_bookmark` at ingest emits it, as a message prefix. Resolution: decided D-6.
- C-18: MEDULLA-MEDIA-VOCAB-R650.3 said a memory call commits derivation nodes. `MemoryRemember` only matches a derivation. Resolution: decided D-6.
- C-16: Constitution article R-III asks each row for budgets and a benchmark. Vocabulary rows state none, and MEDULLA-MEDIA-VOCAB-R650.6 measures no peak memory. Resolution: decided D-5.

## Decisions

- D-1: No row names the producer of media tags. A tag carries `producerId` and `producerRevision` only.
- D-2: A row keeps its specified target when the code differs. The clauses state the current code. The owning lane closes the gap in code or tests.
- D-3: `media-v1.ttl` holds two disjoint term sets. MEDULLA-TYPED-PACKS-R105.8 owns the catalog classes. This spec owns the competency terms. MEDULLA-MEDIA-VOCAB-R001.6 proves no class IRI repeats.
- D-4: A docs-truth cell names the one module that declares the connector's terms. "media-v1 / content-v1" names the candidate set.
- D-5: Vocabulary and test-only rows run no hot path, so they carry no budget. MEDULLA-MEDIA-VOCAB-R650.6 keeps its memory budget, and its bench must add a peak-memory measure.
- D-6: A row lists a refusal only when its trigger path emits it. The ingest refusal `BOOKMARK_RECORD_INVALID` stays in the row text. The R650.3 trigger names the ingest path only.

## Alternatives

- A separate media ontology namespace. Rejected: the platform keeps one core namespace, and prefixes stay documentation only.
- Bulk ingest of media metadata into the graph. Rejected: the platform is virtual-first, so mappings read connectors on demand.
- Rewriting rows to match the current code. Rejected: that weakens specified behaviour, so gaps stay visible as contradictions.
- One Medulla row per missing connector operation. Rejected: the connector repositories own their operations, so Medulla keeps pointer rows only.

## Review

- Author: spec-readiness author agent MPV
- Reviewer: spec-readiness reviewer agent MPV-R
- R-1: MEDULLA-MEDIA-VOCAB-R001.102.2 Refuses named `BOOKMARK_RECORD_INVALID`, which only ingest emits. Closed by: decided D-6
- R-2: MEDULLA-MEDIA-VOCAB-R001.102.2 partial-failure cell cited an edge mutation, but search writes nothing. Closed by: MEDULLA-MEDIA-VOCAB-R001.102.2
- R-3: MEDULLA-MEDIA-VOCAB-R650.3 trigger claimed a memory-call derivation commit, which the code does not do. Closed by: decided D-6
- R-4: Checked refusal codes of R001.100.2, R001.101.2 to .7, R002.5.x, R650.4, R655 and R657 against code tables and emit sites. All are real and reachable. Closed by: MEDULLA-MEDIA-VOCAB-R001.101.2
- R-5: Checked failure-mode cells for R001.102.2, R001.102.4, R657.1 and R657.2, and the authz n/a reasons. The stale-generation race check exists at `bookmark.rs` after the probe. Closed by: MEDULLA-MEDIA-VOCAB-R001.102.4

## Screen and voice session facts (R650.7 to R650.9)

### Sources

- The reference behaviour is the MIT-licensed open-source macOS app freefall: https://github.com/walidboulanouar/freefall — its README, docs and timing sources were read in full; this section cites it here only, and no row names it. The rows take from it: a computer-use session's screen frames and voice utterances are the agent's own history, kept per session so a later session can recall what the user showed and said.
- The engine's own precedent rows: R650 (multimodal memory over the blob substrate), R650.1 to R650.6 (the model, behavior, wiring, refusals, evidence and hot-path proof this family extends), R651.1 (the `MemoryRecord`), R654 (transcript segment times) and the memory kinds `SessionNote` and `ConversationTurn` in `crates/medulla-work-types/src/memory.rs:558`.
- The owner requirement (lane task, 2026-12-14): store screen and voice history as agent memory, extending the existing video/audio rows of this family.

### Grounding

- `MemoryRecord`: `crates/medulla-work-types/src/memory.rs:629`, with `session_id: Option<ResourceId>` at :638; the kinds `SessionNote` and `ConversationTurn` at :558.
- The remember method: `Method::MemoryRemember` at `crates/medulla-protocol-types/src/protocol/method/method_11.rs:939`; the surface at `crates/medulla-h-graph-gateway/src/graph_ops/memory_surface.rs`.
- The vocabulary: `:MediaDerivation` and `:derivationKind` at `crates/medulla-core/ontology/media-v1.ttl:1285` and :1291; the vocabulary tests at `crates/medulla-core/tests/media_vocab_a.rs`.
- The served reads: `Method::Uql` at `crates/medulla-h-query/src/query/dispatch.rs:402`.
- Cross-repo seams (named on both sides): the producers are the meristem run loop and the axil desktop client, which submit each session fact through the served remember path; those sibling rows are filed on this lane's branches. The medulla decision engine asks the bounded questions of its R905 family over the same sessions.

### Assumptions

- A-6: The frame image and the utterance audio stay raw blobs under the R650 size and type limits; no new limit is filed for session facts. Status: decided D-7. Decision: reuse R650.4's codes and limits.
- A-7: The session link is the existing `session_id` field; the hosts mint the session's `ResourceId` and keep it for the session's life. Status: decided D-8. Decision: no new session vocabulary in this family.
- A-8: The screen reading is a derivation of the frame blob, the same shape as a transcript of an utterance. Status: decided D-9. Decision: add `screen_reading` to `:derivationKind` instead of reusing `caption`.

### Gap sweep

- crud: R650.8 (the remember path stores); no new table or method.
- consumers: the hosts recall through the served reads (R650.9); the decision engine's R905 family asks over the same sessions.
- config: no new knob; the blob limits are R650.4's.
- docs: the family quickstart names the proofs.
- observability: n/a: the stored record is the fact.
- security-privacy: frames and utterances are the user's own session media, tenant-scoped like every memory; the read is `kg:read`.
- performance: n/a: the write path is R650.6's proven hot path.
- deploy: n/a: engine code.
- non-goals: n/a: no session store, no recall method, no frame indexing beyond the blob.

### Contradictions

- same-repo: none found; the rollup rule (no `MediaRemember` or `MediaRecall`) holds — the facts ride the one remember and recall path.
- cross-repo-index: none found with pipelines-hook spec-id-index; the sibling rows are named on both sides in the prose and in this section.
- constitution: none found.
- ecosystem-boundaries: none found; the hosts produce, the engine stores.

### Alternatives

- A new `SessionFact` method beside `MemoryRemember`. Rejected: R650's rollup names one remember path; a second method would be a second predicate over the same store.
- Storing frames engine-side as a dedicated screen store. Rejected: the blob substrate already stores them once with digest dedup; a second store is sprawl.
- Reusing the `caption` derivation kind for screen readings. Rejected: `caption` names a description of a picture for people; `screen_reading` names what the agent read from the frame, and the two would blur in recall.

### Review

- Author: the voice-screen-specs lane
- Reviewer: independent review lane (spec-review), review before merge
