# MEDULLA-CQ-DOC — Quickstart

The shortest proof runs the question table against a disposable engine. The served proof is `tests/doc_competency/test_competency_served.py::test_every_question_is_answered`.

## Scenario

1. Build the corpus with `tests/fixtures/doc_competency/make_corpus.py`.
2. Start the served harness; it admits the kinship ontology and ingests the corpus.
3. Each case asks its question through the Python client and asserts the answer and its passages.

## Commands

```text
uv run python tests/fixtures/doc_competency/make_corpus.py
uv run pytest tests/doc_competency -m "not slow"
uv run pytest tests/doc_competency -m slow
```

Graded retrieval quality (R012):

```text
uv run pytest tests/doc_competency -k q11
```
