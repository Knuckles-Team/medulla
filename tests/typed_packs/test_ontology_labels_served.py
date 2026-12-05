"""Bundled ontology labels carry a language tag (MEDULLA-TYPED-PACKS-R816).

A bundled module is imported as a runtime ontology under a private namespace, and a
served SPARQL query filtered by English returns the label of every class it declares.
"""

from __future__ import annotations

import re
import uuid
from pathlib import Path

import pytest
from _sparql_solutions import solution_values
from ontology_pack_support import connect

ONTOLOGY = Path(__file__).resolve().parents[2] / "crates" / "medulla-core" / "ontology"
CORE = "https://knuckles-team.github.io/ontology/core#"


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R816")
@pytest.mark.asyncio
async def test_a_label_query_filtered_by_english_returns_every_class_label() -> None:
    text = (ONTOLOGY / "hr-v1.ttl").read_text()
    namespace = f"http://example.org/labels/{uuid.uuid4().hex}#"
    header = re.search(r"^<([^>]+)> a owl:Ontology", text, re.M)
    assert header is not None
    iri = f"http://example.org/labels/{uuid.uuid4().hex}"
    body = text.replace(header.group(1), iri).replace(CORE, namespace)
    classes = set(re.findall(r"^:(\w+) a owl:Class", body, re.M))
    assert classes, "the module declares classes"
    client = await connect()
    try:
        await client.rdf.import_ontology(
            "label-check", iri, "1", body, idempotency_key=f"import:{uuid.uuid4().hex}"
        )
        rows = solution_values(
            await client.rdf.sparql(
                "SELECT ?c ?l WHERE { ?c a <http://www.w3.org/2002/07/owl#Class> ; "
                "<http://www.w3.org/2000/01/rdf-schema#label> ?l . "
                'FILTER(lang(?l) = "en") }'
            )
        )
        labelled = {row["c"].removeprefix(namespace) for row in rows if row["c"]}
        assert classes <= labelled, sorted(classes - labelled)
    finally:
        await client.rdf.withdraw_ontology(
            "label-check", iri, 1, idempotency_key=f"withdraw:{uuid.uuid4().hex}"
        )
        await client.close()
