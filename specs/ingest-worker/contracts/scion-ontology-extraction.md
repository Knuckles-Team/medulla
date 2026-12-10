# Seam: ontology-guided extraction and derived text from the SDK worker

Provider: medulla MEDULLA-INGEST-WORKER-R913.5
Provider: medulla MEDULLA-INGEST-WORKER-R921.1
Provider: medulla MEDULLA-INGEST-WORKER-R922.3
Provider: medulla MEDULLA-INGEST-WORKER-R002.11
Provider: medulla MEDULLA-INGEST-WORKER-R921.10
Provider: medulla MEDULLA-INGEST-WORKER-R921.11
Provider: medulla MEDULLA-INGEST-WORKER-R922.9
Consumer: scion-sdk SCION-SOURCE-INGEST-R921.1
Consumer: scion-sdk SCION-SOURCE-INGEST-R921.3
Consumer: scion-sdk SCION-SOURCE-INGEST-R922.2
Consumer: scion-sdk SCION-SOURCE-INGEST-R923.1

## Wire shape

The worker claims an `Extraction` job, whose `target` is a chunk node id. It reads the chunk with served `GetNodeProperties{node_id}` and takes the chunk's `text` as its unit, in the atom shape `{atoms: [{atom: <chunk id>, text}]}`. It reads `OntologySlice` (labels, comments, shape constraints, `slice_digest`) for that text and builds its prompt from the slice and the unit text. It sends `SourceIngest` kind `facts` whose extension is `{"facts": {"header": FactBatchHeader{admission: ontology, provenance: ExtractionProvenance{extractor, model_id, model_revision, prompt_digest, slice_digest}, drain_id, staging}, "facts": [ExtractedFact]}}`; there is no leading header element among the facts. Every claim cites its atom and span. For each visual unit listed in a receipt, it sends kind `derived_fragments` with `DerivedFragmentBatch{document_id, file_sha256, items}`. For induction, it reads `OntologySample` and sends kind `proposals` with `sample_id` set. The language model call stays in the worker; validation, reasoning and admission stay in the engine.

## Refusal codes

`EXTRACTION_PROVENANCE_MISSING`, `ONTOLOGY_NOT_ADMITTED`, `DERIVED_DOCUMENT_UNKNOWN`, `DERIVED_UNIT_UNKNOWN`, `DERIVED_PROVENANCE_MISSING`, `SAMPLE_UNKNOWN` and `SOURCE_BATCH_KIND_MISMATCH`.

## Authoritative types

`FactBatchHeader`, `FactBatch`, `ExtractedFact`, `AdmissionMode`, `StagingTarget` and `ExtractionProvenance` in `crates/medulla-ingestion-types/src/extracted_fact.rs`; `FactsBody` in `crates/medulla-source-types-machine/src/source_ingestion/batch_kind.rs`; `DerivedFragmentBatch` in `crates/medulla-source-types-machine/src/source_ingestion/batch_kind.rs`; `OntologySlice` and `OntologySliceRequest` in `crates/medulla-protocol-types/src/protocol/method/method_11.rs`.

## Test vectors

The recorded batches under `tests/fixtures/doc_competency/recorded/` in medulla and the Rust round-trip vectors beside `FactBatch`.
