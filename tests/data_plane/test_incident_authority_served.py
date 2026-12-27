"""MEDULLA-UNIFIED-DATA-PLANE-R760.3: the five served incident methods.

Every method answers under the verified tenant of the request carrier; a
tenant named in the request body is not part of the wire shape and is
refused, never used.
"""

from __future__ import annotations

import json
import math
import os
import time

import msgpack
import pytest
from conftest import TEST_TENANT, request_context

GRAPH = "__commons__"


def _body(payload):
    if isinstance(payload, (bytes, bytearray)):
        return msgpack.unpackb(payload, raw=False)
    return payload


def _reading(entity: str, at_ms: int) -> dict:
    return {
        "entity_ref": entity,
        "signal": "latency",
        "observed": 300.0,
        "baseline": 100.0,
        "at_ms": at_ms,
    }


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R760.3")
@pytest.mark.asyncio
async def test_five_methods_served_under_caller_tenant(start_medulla_server) -> None:
    from medulla.client import MedullaClient

    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        recorded = _body(
            await client._send(
                "IncidentRecordAnomaly",
                {"anomaly": _reading("svc:r760-3", 10), "window_ms": 60_000},
                GRAPH,
            )
        )
        [incident_id] = recorded["incident_ids"]
        assert recorded["nodes_written"] >= 2

        joined = _body(
            await client._send(
                "IncidentCorrelate",
                {"anomalies": [_reading("svc:r760-3", 20)], "window_ms": 60_000},
                GRAPH,
            )
        )
        assert joined["incident_ids"] == [incident_id], "the open incident is reused"

        record = _body(
            await client._send("IncidentEvidence", {"incident_id": incident_id}, GRAPH)
        )
        assert record["tenant"] == TEST_TENANT
        assert len(record["signature_digest"]) == 64
        assert len(record["evidence"]) == 2

        claims = _body(
            await client._send(
                "IncidentRelatedClaims", {"incident_id": incident_id}, GRAPH
            )
        )
        assert claims == []

        with pytest.raises(Exception, match="TRANSITION_REFUSED"):
            await client._send(
                "IncidentSetStatus",
                {"incident_id": incident_id, "status": "resolved"},
                GRAPH,
            )
        moved = _body(
            await client._send(
                "IncidentSetStatus",
                {"incident_id": incident_id, "status": "acknowledged"},
                GRAPH,
            )
        )
        assert moved["incident_ids"] == [incident_id]

        with pytest.raises(Exception, match="ANOMALY_RESOURCE_REQUIRED"):
            await client._send(
                "IncidentCorrelate",
                {"anomalies": [_reading("", 30)], "window_ms": 60_000},
                GRAPH,
            )
        # A body tenant is not part of the wire shape: it never selects a scope.
        with pytest.raises(Exception, match="INVALID_ARGUMENT|unknown field"):
            await client._send(
                "IncidentEvidence",
                {"incident_id": incident_id, "tenant": "tenant:other"},
                GRAPH,
            )
    finally:
        await client.close()

    other = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context={**request_context(), "tenant": "tenant:other"},
    )
    try:
        with pytest.raises(Exception, match="INCIDENT_NOT_FOUND|AUTH_TENANT_MISMATCH"):
            await other._send("IncidentEvidence", {"incident_id": incident_id}, GRAPH)
    finally:
        await other.close()


ANOMALIES = 10_000
ENTITIES = 100
# MEDULLA-UNIFIED-DATA-PLANE-R760.6 states this budget for the release profile.
P99_BUDGET_MS = 25.0


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R760.6")
@pytest.mark.asyncio
async def test_anomalies_correlate_into_one_incident(start_medulla_server) -> None:
    from medulla.client import MedullaClient

    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        profile = (await client.health())["build_profile"]
        prefix = f"svc:r760-6-{os.getpid()}-"
        readings = [
            _reading(f"{prefix}{i % ENTITIES}", i // ENTITIES) for i in range(ANOMALIES)
        ]
        request = {"anomalies": readings, "window_ms": 60_000}
        started = time.perf_counter()
        joined = _body(await client._send("IncidentCorrelate", request, GRAPH))
        elapsed_ms = (time.perf_counter() - started) * 1_000.0
        assert len(joined["incident_ids"]) == ENTITIES, "one incident per signature"
        # One write: each incident node and one evidence node for its one series.
        assert joined["nodes_written"] == 2 * ENTITIES

        # Every reading is found through its incident ...
        held = [
            (reading["entity_ref"], reading["at_ms"])
            for incident_id in joined["incident_ids"]
            for reading in _body(
                await client._send(
                    "IncidentEvidence", {"incident_id": incident_id}, GRAPH
                )
            )["evidence"]
        ]
        assert sorted(held) == sorted((r["entity_ref"], r["at_ms"]) for r in readings)
        # ... and a question for the class finds the row of each series.
        rows = [
            _body(properties)
            for _, properties in await client.nodes.list_by_label("HealthAnomaly")
        ]
        rows = [row for row in rows if row["entity_ref"].startswith(prefix)]
        assert len(rows) == ENTITIES
        for row in rows:
            assert (row["at_ms"], row["last_at_ms"]) == (0, ANOMALIES // ENTITIES - 1)
            assert row["readings_form"] == "at_ms,observed,baseline"
            kept = json.loads(row["readings"])
            assert row["reading_count"] == len(kept) == ANOMALIES // ENTITIES
            assert kept[:2] == [[0, 300.0, 100.0], [1, 300.0, 100.0]]
            assert row["lowest"] == row["highest"] == row["observed"] == 300.0

        # The same readings again join the same incidents and write nothing:
        # evidence an incident already holds is never rewritten.
        replay = _body(await client._send("IncidentCorrelate", request, GRAPH))
        assert sorted(replay["incident_ids"]) == sorted(joined["incident_ids"])
        assert replay["nodes_written"] == 0
        # The bound stands last, so the answers above are judged when it is missed.
        if profile == "release":
            assert elapsed_ms < P99_BUDGET_MS, f"correlate took {elapsed_ms:.1f} ms"
    finally:
        await client.close()


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R760.6")
@pytest.mark.asyncio
async def test_no_way_in_takes_readings_that_do_not_fit(start_medulla_server) -> None:
    """A write whose form, number and text of the readings disagree is refused."""
    from medulla.client import MedullaClient

    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    row = {
        "type": "HealthAnomaly",
        "entity_ref": "svc:way-in",
        "readings_form": "at_ms,observed,baseline",
        "reading_count": 2,
        "readings": "[[1,2.0,3.0],[2,2.0,3.0]]",
    }
    try:
        for name, value in (
            ("reading_count", 3),
            ("readings_form", "observed,at_ms"),
            ("readings", "[[1,2.0,3.0]]"),
            ("readings", "[[1, 2.0, 3.0], [2, 2.0, 3.0]]"),
        ):
            damaged = {**row, name: value}
            with pytest.raises(Exception, match="readings of an evidence row"):
                await client.nodes.add("anom-way-in", damaged)
            operations = [
                {"op": "upsert_node", "id": "anom-way-in", "properties": damaged}
            ]
            with pytest.raises(Exception, match="readings of an evidence row"):
                await client.lifecycle.batch_update(operations)
        for number in (math.nan, math.inf):
            reading = {**_reading("svc:way-in", 1), "observed": number}
            with pytest.raises(Exception, match="finite"):
                await client._send(
                    "IncidentCorrelate",
                    {"anomalies": [reading], "window_ms": 60_000},
                    GRAPH,
                )
        rows = await client.nodes.list_by_label("HealthAnomaly")
        assert not [found for found in rows if "way-in" in found[0]]

        await client.nodes.add("anom-way-in", row)
        for change in ("reading_count = 3", "readings = '[]'", "readings_form = 'x'"):
            with pytest.raises(Exception, match="readings of an evidence row"):
                await client.query.cypher_write(
                    f"MATCH (n) WHERE n.entity_ref = 'svc:way-in' SET n.{change}"
                )
        rows = await client.nodes.list_by_label("HealthAnomaly")
        [kept] = [_body(found[1]) for found in rows if found[0] == "anom-way-in"]
        assert {key: kept[key] for key in row} == row
    finally:
        await client.close()
