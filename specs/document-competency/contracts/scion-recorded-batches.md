# Seam: recorded worker batches and the portable ontology form

Provider: scion-sdk SCION-SOURCE-INGEST-R921.6
Provider: scion-sdk SCION-CONNECTOR-CONTROL-R936.1
Provider: scion-sdk SCION-CONNECTOR-CONTROL-R936.7
Consumer: medulla MEDULLA-CQ-DOC-R001.2
Consumer: medulla MEDULLA-CQ-DOC-R004
Consumer: medulla MEDULLA-CQ-DOC-R011

## Wire shape

The SDK worker's served proof records each `SourceIngest` batch it sends: `facts` batches in admission mode `ontology` with `ExtractionProvenance`, `derived_fragments` batches and `proposals` batches. Each recording is the exact JSON body of the batch. The SDK codec records the Turtle it produces from the portable kinship document. Medulla commits copies under `tests/fixtures/doc_competency/recorded/` and replays them through `Method::SourceIngest` and `GraphSchema` `ImportOntology`.

## Refusal codes

The replay uses the engine codes of the replayed method: `EXTRACTION_PROVENANCE_MISSING`, `ONTOLOGY_NOT_ADMITTED`, `DERIVED_DOCUMENT_UNKNOWN`, `DERIVED_UNIT_UNKNOWN` and `DERIVED_PROVENANCE_MISSING`. The codec codes `ONTOLOGY_CODEC_INVALID`, `ONTOLOGY_CODEC_UNSUPPORTED` and `ONTOLOGY_CODEC_LOSSY` stay on the SDK side.

## Authoritative types

`FactBatch`, `ExtractionProvenance` and `DerivedFragmentBatch` in `crates/medulla-ingestion-types/src/extracted_fact.rs` and `crates/medulla-source-types-machine/src/source_ingestion/batch_kind.rs`. `PortableSchema` in the SDK module `scion_sdk/ontology/interchange.py` (planned).

## Test vectors

`tests/fixtures/doc_competency/recorded/` (planned) in medulla; the SDK records them in `tests/source_ingest/test_ontology_extraction_served.py` (planned).
