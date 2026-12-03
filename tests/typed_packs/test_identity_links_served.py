"""Identity merging lives in an optional module (MEDULLA-TYPED-PACKS-R820).

The core modules declare ``:aliasOf`` without any ``owl:sameAs`` axiom. A tenant that
wants alias links to merge identity imports the optional identity module through
``GraphSchema`` ``ImportOntology``; only then does a served read of the graph's
vocabulary show ``:aliasOf`` as a sub-property of ``owl:sameAs``, the axiom the
reasoner turns into a merge.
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
SUB_PROPERTY_OF = "http://www.w3.org/2000/01/rdf-schema#subPropertyOf"
SAME_AS = "http://www.w3.org/2002/07/owl#sameAs"


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R820")
@pytest.mark.asyncio
async def test_importing_the_identity_module_enables_alias_merging() -> None:
    module = (ONTOLOGY / "identity-links-v1.ttl").read_text()
    header = re.search(r"^<([^>]+)> a owl:Ontology", module, re.M)
    assert header is not None
    namespace = f"http://example.org/alias/{uuid.uuid4().hex}#"
    iri = f"http://example.org/alias/{uuid.uuid4().hex}"
    # The module is imported under a private namespace, never touching the core.
    body = module.replace(header.group(1), iri).replace(CORE, namespace)
    query = (
        f"SELECT ?s WHERE {{ <{namespace}aliasOf> <{SUB_PROPERTY_OF}> ?s . "
        f"FILTER(?s = <{SAME_AS}>) }}"
    )
    client = await connect()
    try:
        assert not solution_values(await client.rdf.sparql(query))
        await client.rdf.import_ontology(
            "identity-links",
            iri,
            "1",
            body,
            idempotency_key=f"import:{uuid.uuid4().hex}",
        )
        assert solution_values(await client.rdf.sparql(query)) == [{"s": SAME_AS}]
    finally:
        await client.rdf.withdraw_ontology(
            "identity-links", iri, 1, idempotency_key=f"withdraw:{uuid.uuid4().hex}"
        )
        await client.close()
