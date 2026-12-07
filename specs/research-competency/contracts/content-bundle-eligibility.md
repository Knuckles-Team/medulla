# Seam: content-side bundle eligibility

Provider: medulla MEDULLA-CQ-RESEARCH-R011
Consumer: universal-skills US-SKILL-GRAPH-BUILDER-R001
Consumer: universal-skills US-SECOND-BRAIN-SYNC-R003

## Wire shape

The engine ingests a research bundle as a typed pack (`MEDULLA-TYPED-PACKS-R701`) and refuses it against the closed vocabulary; it neither projects a corpus into a bundle nor cures a bundle (the distill route `MEDULLA-TYPED-PACKS-R700.9` is retired). Bundle authorship is content-side: the universal-skills builder names, classifies, places and flattens a graph from a curated source (`US-SKILL-GRAPH-BUILDER-R001`), the skill-graphs repository owns the graph format (`SG-CONTENT`), and the second-brain sync leg proposes catalog changes for human review only (`US-SECOND-BRAIN-SYNC-R003`). A bundle projected from a research corpus carries established rows only; whether a row is established is decided by the engine's status shapes (`MEDULLA-CQ-RESEARCH-R001.2`), never by the producer.

## Refusal codes

The engine refuses a bundle whose front matter or entries leave the closed sets: an unknown `skill_type`, a bad digest and an oversized bundle are refused by the pack import (`MEDULLA-TYPED-PACKS-R700.2` and the `R700.4` refusal codes). A content producer never triggers an engine refusal for unestablished rows: the sync leg does not apply, it only proposes (`US-SECOND-BRAIN-SYNC-R003`).

## Authoritative types

The status and layer vocabulary of `MEDULLA-CQ-RESEARCH-R001.1` and the shapes of `R001.2` in this repository; the builder pipeline and the sync leg in the universal-skills repository; the pack wire types are the generated `ConnectorPack` members (`MEDULLA-TYPED-PACKS-R700`).

## Test vectors

`tests/research_competency/test_competency_served.py::test_status_gates_entry_and_promotion` (planned) (L3) proves the eligibility leg of `MEDULLA-CQ-RESEARCH-R011`: one claim per status ingests through the `R007` corpus, the report groups rows by status, a frontier row reads proposed and never accepted, and promotion follows the receipt leg. The builder-side round trip is owned by `US-SKILL-GRAPH-BUILDER-R005.2` in the universal-skills repository.
