# Seam: research evidence door

Provider: arbora ARBORA-FLEET-R052.6
Consumer: medulla MEDULLA-CQ-RESEARCH-R010
Consumer: medulla MEDULLA-CQ-RESEARCH-R011

## Wire shape

Arbora registers the operation `report.research_evidence` beside `report.supply_chain_impact` (`ARBORA-FLEET-R052.6`), served through the intent tools over MCP and REST. The operation takes the research question, calls the engine method `Method::ResearchEvidence` (`MEDULLA-CQ-RESEARCH-R003`), and passes the engine's typed `ResearchEvidenceReport` through unchanged. It adds no tool beyond the six intent tools and composes no part of the report. The connected sources it reports come from `Method::SourceCoverage` (`MEDULLA-SRC-AUTH-R004.6.1`). The reporting clause of `MEDULLA-CQ-RESEARCH-R011` rides the same door: report rows carry their evidence status unchanged and the operation composes nothing.

## Refusal codes

When the engine contract lacks the method, the operation returns `ENGINE_METHOD_UNAVAILABLE` and no report, as the supply-chain companion does. Inside the engine, an unavailable path is a typed abstention of the report, never a silent gap: `EngineUnavailable`, `NoPrediction`, `Unanswerable` and the delegated source reasons (`MEDULLA-CQ-RESEARCH-R004`).

## Authoritative types

The report types in `crates/medulla-source-types/src/research_report.rs` and the question enum of `MEDULLA-CQ-RESEARCH-R003`. The operation registration belongs to the arbora spec `ARBORA-FLEET-R052.6`; the reply mirrors its `{ report, sources_used[], abstentions[] }` shape.

## Test vectors

`crates/medulla-handler-sparql/tests/research_method_surface.rs` (planned) proves the method body returns a report matching the typed model (L1, `MEDULLA-CQ-RESEARCH-R010`). The served vector is the companion of `tests/api/test_supply_chain_impact_served.py` in the arbora repository: one recorded engine answers and one engine without the method refuses with `ENGINE_METHOD_UNAVAILABLE` (L3, owned by the arbora spec).
