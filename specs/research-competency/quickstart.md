# MEDULLA-CQ-RESEARCH — Quickstart

Run the proofs of the research-evidence competency. The recorded acceptance runs without
network; the served proofs run against a locally served engine. Files marked (planned) land
with the implementation of their row.

## Recorded acceptance (exit gate)

The exit-gate status report over the recorded corpus (`MEDULLA-CQ-RESEARCH-R007`,
`MEDULLA-CQ-RESEARCH-R008`):

```
pytest tests/research_competency/test_competency_served.py -k "status_report or machine_checked"
```

The five served question kinds and the typed abstentions
(`MEDULLA-CQ-RESEARCH-R003`, `MEDULLA-CQ-RESEARCH-R004`):

```
pytest tests/research_competency/test_competency_served.py -k "question_served or engine_refusal"
```

## Unit and ontology proofs

The research vocabulary declarations and the bootstrap load
(`MEDULLA-CQ-RESEARCH-R001.1`, `MEDULLA-CQ-RESEARCH-R001.3`):

```
cargo test -p medulla-rdf --test research_declarations
```

The claim-discipline shapes (`MEDULLA-CQ-RESEARCH-R001.2`):

```
cargo test -p medulla-rdf --test research_shapes
```

The report model, its refusals and the deterministic assembly
(`MEDULLA-CQ-RESEARCH-R002`):

```
cargo test -p medulla-source-types research_report
```

The class-only question fixtures (`MEDULLA-CQ-RESEARCH-R006`) and the abstention matrix
(`MEDULLA-CQ-RESEARCH-R004`):

```
cargo test -p medulla-rdf --test research_query_fixtures && cargo test -p medulla-handler-sparql --test research_abstentions
```

## Served proofs

The served tests named in `test-spec.md` (the `tests/research_competency/` rows,
`MEDULLA-CQ-RESEARCH-R003`) run against a served engine, for example the journey:

```
pytest tests/research_competency/test_competency_served.py -k research_journey
```

A source test alone is not served acceptance: the answer must come back through the served
`Method::ResearchEvidence` of `MEDULLA-CQ-RESEARCH-R003`, and the client-level proofs
(`MEDULLA-CQ-RESEARCH-R007`, `MEDULLA-CQ-RESEARCH-R009`) through the Python client.
