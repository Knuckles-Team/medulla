# MEDULLA-CQ-DOC — Data model

This spec adds no engine type. It adds one fixture ontology module, read only by its tests.

## Entities

### Kinship fixture ontology

- Module: `kinship`; the namespace derives from the engine's core ontology constant.
- Classes: `Person`, `Man` and `Woman` (disjoint, both under `Person`), `Estate`, `Place`.
- Object properties: `hasParent` (inverse `hasChild`), `hasSibling`, `marriedTo` and `hasFriend` (symmetric), `livesAt`, `owns`.
- Datatype properties: `name` (`xsd:string`), `birthYear` (`xsd:integer`).
- Shapes: `PersonShape` (`name` `sh:minCount 1`), `SpouseShape` (`marriedTo` `sh:maxCount 1`).
- Owner: `tests/fixtures/doc_competency/ontology/kinship.ttl` (planned).

## Retrieval question

- Fields: `id`, `text`, `keywords`, `kind` (`direct` or `context_dependent`) and `judgments` (document id, character range and grade 1 to 3).
- Owner: `tests/fixtures/doc_competency/retrieval/questions.jsonl` (`MEDULLA-CQ-DOC-R012`).
- Rule: a returned chunk takes the highest grade of the judged spans that it overlaps by at least half of the judged span.
