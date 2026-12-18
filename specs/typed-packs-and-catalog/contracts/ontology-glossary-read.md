# Seam: ontology glossary read for published pages

Provider: medulla MEDULLA-TYPED-PACKS-R801.8
Consumer: pipelines PIPE-PAGES-R072

## Wire shape

The served read method `Method::ReadGlossary { scheme }` (scope `glossary:read`, a method of its own because every `Glossary` op writes) returns one view per term of the requested concept scheme: the preferred label, the definition, the superclasses, the source ontology IRI and a `defined` flag. A term whose definition is empty reads back `defined: false` with its empty definition; the engine invents no text. The pipelines page reader generates the glossary of a published page from this read and the pre-publish gate fails the page when the glossary it carries does not match the read term for term. The read writes nothing and answers the verified tenant's terms only.

## Refusal codes

- `INVALID_ARGUMENT`: the scheme is unknown or the request is malformed. The read answers no term.

## Authoritative types

`GlossaryTermView { term_iri, label, definition, superclass: Vec<String>, source_ontology: Option<String>, defined }` of `crates/medulla-catalog-source-types/src/glossary.rs`. The consumer renders the view; it holds no second definition text and no second glossary.

## Test vectors

`tests/typed_packs/test_glossary_served.py::test_read_glossary_returns_label_definition_superclass_and_source_ontology` and `::test_a_term_without_a_definition_is_reported_undefined` in medulla. The consumer proves the page side with `tests/hooks/test_page_reader.py::test_the_glossary_is_generated_from_the_ontology_terms` (planned) in pipelines.
