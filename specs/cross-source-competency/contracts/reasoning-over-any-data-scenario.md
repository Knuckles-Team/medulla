# Seam contract: the reasoning-over-any-data scenario

Provider: medulla MEDULLA-CQ-XSRC-R051
Provider: medulla MEDULLA-CQ-XSRC-R051.2
Provider: medulla MEDULLA-CQ-XSRC-R051.1
Consumer: arbora ARBORA-ACCEPTANCE-R006.9

## Wire shape

The scenario sends, through arbora's door (each `write` and `manage` call previews first and is resubmitted with its `plan_ref` and `execute=true`): `manage(op='eg.cluster.RegisterGraphView')` with `graph='recipes'`; `write(op='eg.ingestion.SourceIngest')` with the records of `recipe_records.json`; `manage(op='eg.reasoning.GraphSchema')` attaching `allergens.ttl` as source `allergens`; `ask(intent='Which recipes contain peanut?')`, which resolves to `query.nl` and returns rows and `meta.answer_ref`; `why(op='answer.explain', params={'answer_ref': …, 'row': 0})`. The engine side is the methods named in `MEDULLA-CQ-XSRC-R051.2`.

## Refusal codes

The scenario passes only with no refusal. A detached schema gives an empty answer, not a refusal. The codes of the two seams it uses are in `../../federated-query-and-reasoning/contracts/answer-explanation.md` and `../../unified-data-plane/contracts/bound-virtual-graph.md`.

## Authoritative types

The fixture loader `tests/fixtures/reasoning/load.py` (planned) and the types named in the two seam contracts above.

## Test vectors

`tests/fixtures/reasoning/` (planned, `MEDULLA-CQ-XSRC-R051.1`): `allergen_food.sql`, `allergen_food.r2rml.ttl`, `recipe_records.json`, `allergens.ttl`, `question.json` and `digests.json`, which maps each of the other five file names to its SHA-256. Arbora keeps a byte-identical copy under `tests/scenarios/fixtures/reasoning/` and its scenario test pins the SHA-256 of `digests.json` and compares each file with the value recorded there.
