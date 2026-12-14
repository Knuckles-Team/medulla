"""A multi-source read joins only across approved links the caller may read
(MEDULLA-CQ-XSRC-R004.5).

The deployed engine admits one tenant, so another tenant's nodes appear in the
graph only as nodes stamped with that tenant (``_tenant``), exactly as
``tests/identity/test_tenant_scope_served.py`` seeds them. Here every entity
node of the ``ansible-tower.q2`` case is stamped for another tenant and the
links between them are approved. The caller's three-source read must not join
through them, because the walk follows only edges whose endpoints the read
scope lets the caller read. The control journey stamps nothing, so the same
links are the caller's own and the same read joins: the empty answer is the
scope's doing, not the data's.

The read-chokepoint proof, with an edge between a readable and an unreadable
node, is ``planning.rs::tenant_scope_served_tests::
the_same_as_walk_follows_only_edges_the_caller_may_read``.
"""

from __future__ import annotations

import asyncio
import uuid
from pathlib import Path
from typing import Any

import pytest
from test_competency_served import CASES, _connect, _items, _links, _prepare, _read

from medulla.generated import query

CASE = next(case for case in CASES if case.id == "ansible-tower.q2")
FOREIGN_TENANT = "tenant-other"


def _journey(tmp_path: Path, owner_tenant: str | None) -> dict[str, Any]:
    """Read the case's three sources and approve its links between entity nodes
    stamped for ``owner_tenant`` (the caller's own when ``None``)."""
    run = uuid.uuid4().hex[:8]
    answers: list[dict[str, Any]] = []
    fixtures: list[Any] = []

    async def exercise() -> None:
        client = await _connect()
        try:
            digests = await _prepare(client, CASE)
            executions = {}
            for source in CASE.sources:
                execution, fixture = await _read(
                    client, CASE, tmp_path, source, run, digests
                )
                executions[source] = execution
                fixtures.append(fixture)
            join_keys = {
                (source, item["id"]): item["joinKey"]
                for source in CASE.sources
                for item in _items(CASE, source)
            }
            entities = {entity for pair in _links(CASE) for entity in pair}
            for stream, record_id in sorted(entities):
                properties: dict[str, Any] = {
                    "type": "Entity",
                    "name": join_keys[(stream, record_id)],
                }
                if owner_tenant is not None:
                    properties["_tenant"] = owner_tenant
                await client.nodes.add(f"{stream}:{record_id}", properties)
            for (left_stream, left_id), (right_stream, right_id) in _links(CASE):
                await query.send_approve_entity_link(
                    client,
                    {
                        "left": {"application": left_stream, "entity_id": left_id},
                        "right": {"application": right_stream, "entity_id": right_id},
                    },
                )
            answers.append(
                await client.query.uql(
                    CASE.uql, foreign_executions=list(executions.values())
                )
            )
        finally:
            await client.close()

    try:
        asyncio.run(exercise())
    finally:
        for fixture in fixtures:
            fixture.close()
    return answers[0]


@pytest.mark.spec("MEDULLA-CQ-XSRC-R004.5")
def test_links_between_another_tenants_nodes_do_not_join(
    clean_graph, tmp_path: Path
) -> None:
    answer = _journey(tmp_path, FOREIGN_TENANT)
    assert answer["kind"] == "rows", answer
    assert answer["rows"] == [], answer


@pytest.mark.spec("MEDULLA-CQ-XSRC-R004.5")
def test_the_same_links_between_the_callers_own_nodes_join(
    clean_graph, tmp_path: Path
) -> None:
    answer = _journey(tmp_path, None)
    assert answer["kind"] == "rows", answer
    assert len(answer["rows"]) >= CASE.min_rows, answer
