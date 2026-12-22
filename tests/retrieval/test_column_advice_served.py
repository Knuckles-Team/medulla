"""Workload-aware column vectorization advice, served (MEDULLA-FEDERATED-QUERY-R077.6).

Real text-search statements run over the wire; ``information_schema.vector_advice``
then ranks the columns by the traffic the tenant's reads recorded.
"""

from __future__ import annotations

import uuid

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    second_tenant_engine,
    spawn_one_engine,
    tenant_request_context,
)

from medulla.client import EngineResponseError, SyncMedullaClient

OTHER_TENANT = "tenant:advice-other"


@pytest.fixture
def advice_graph(tmp_path):
    """One engine only this test touches.

    The advice counters live on the tenant's table store and their schema
    revision is a digest over the whole catalog: any DDL anywhere in the
    tenant's table catalog moves the revision, and entries observed under
    an older revision restart (MEDULLA-FEDERATED-QUERY-R077.6.3). On the
    shared session engine another test's concurrent DDL silently restarts
    the traffic under measurement, and earlier tests' tables keep
    contributing their recorded uses to `total_text_search_uses`. A
    measurement of "the uses this test issued" needs a deployment where
    only this test issues them — so each test measures on its own engine,
    provisioned with the suite's identity like the session engine is.
    """
    with spawn_one_engine(tmp_path) as engine:
        bootstrap = SyncMedullaClient.connect(
            socket_path=engine.socket_path,
            auth_secret="test-medulla-secret",
            verified_context=bootstrap_context(),
        )
        try:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            bootstrap.close()
        yield engine


def _table(client) -> str:
    name = f"advice_{uuid.uuid4().hex[:10]}"
    client.query.sql(
        f"CREATE TABLE {name} (id BIGINT PRIMARY KEY, title TEXT, body TEXT, qty "
        f"BIGINT)"
    )
    client.query.sql(
        f"INSERT INTO {name} VALUES (1, 'alpha', 'first long body text', 1), "
        f"(2, 'beta', 'second long body text', 2)"
    )
    return name


def _advice(client, table: str) -> dict[str, dict]:
    rows = client.query.sql(
        "SELECT table_name, column_name, eligibility, reason, score, sample_count "
        "FROM information_schema.vector_advice"
    )
    return {r["column_name"]: r for r in rows if r["table_name"] == table}


# proves R077.6.3: Column advice: usage recording and the advice relation
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R077.6.3")
def test_advice_relation_reads_production_observations(advice_graph):
    """MEDULLA-FEDERATED-QUERY-R077.6.3"""
    client = advice_graph.client
    table = _table(client)
    before = _advice(client, table)
    assert before["body"]["sample_count"] == 0
    for _ in range(3):
        client.query.sql(f"SELECT id FROM {table} WHERE body LIKE '%long%'")
    client.query.sql(f"SELECT id FROM {table} WHERE qty = 1")
    after = _advice(client, table)
    assert int(after["body"]["sample_count"]) == 3
    assert int(after["title"]["sample_count"]) == 0
    assert int(after["qty"]["sample_count"]) == 0


# proves R077.6.4: Column advice: refusal scoped to the question
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R077.6.4")
def test_unembeddable_types_refuse_without_side_effects(advice_graph):
    """MEDULLA-FEDERATED-QUERY-R077.6.4"""
    client = advice_graph.client
    table = _table(client)
    listing = _advice(client, table)
    assert listing["qty"]["eligibility"] == "unsupported_type"
    with pytest.raises(EngineResponseError) as refused:
        client.query.sql(
            "SELECT * FROM information_schema.vector_advice "
            f"WHERE table_name = '{table}' AND column_name = 'qty'"
        )
    assert "COLUMN_TYPE_UNSUPPORTED" in str(refused.value)
    # the refusal left the listing intact and created no binding
    assert _advice(client, table)["body"]["eligibility"] in {
        "eligible",
        "insufficient_observations",
    }


# proves R077.6.6: Column advice: hot-path proof
# proves R077.6: Workload-aware column vectorization advice
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R077.6.6")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R077.6")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R077.6.2")
def test_workload_changes_advice(advice_graph, tmp_path):
    """MEDULLA-FEDERATED-QUERY-R077.6.2: the ranking follows the traffic, not the
    statistics."""
    client = advice_graph.client
    table = _table(client)
    indexes_before = _index_names(client)
    idle = _advice(client, table)
    assert float(idle["body"]["score"]) == 0.0
    assert float(idle["title"]["score"]) == 0.0

    for _ in range(60):
        client.query.sql(f"SELECT id FROM {table} WHERE body LIKE '%long%'")
    body_first = _advice(client, table)
    assert body_first["body"]["eligibility"] == "eligible", body_first["body"]
    assert float(body_first["body"]["score"]) > float(body_first["title"]["score"])
    assert float(body_first["title"]["score"]) == 0.0
    # the integer column stays out of the ranking whatever the traffic
    assert body_first["qty"]["eligibility"] == "unsupported_type"

    for _ in range(180):
        client.query.sql(f"SELECT id FROM {table} WHERE title LIKE '%a%'")
    title_first = _advice(client, table)
    assert float(title_first["title"]["score"]) > float(title_first["body"]["score"])
    assert float(title_first["body"]["score"]) > 0.0

    # unembeddable refusal: a pinned read of the integer column refuses, and the
    # listing of the other columns is unaffected
    with pytest.raises(EngineResponseError) as unsupported:
        client.query.sql(
            "SELECT * FROM information_schema.vector_advice "
            f"WHERE table_name = '{table}' AND column_name = 'qty'"
        )
    assert "COLUMN_TYPE_UNSUPPORTED" in str(unsupported.value)
    assert _advice(client, table)["body"]["eligibility"] == "eligible"

    # tenant isolation: a deployment serves one tenant, so another tenant's traffic
    # is refused here before it reaches a counter, and on its own deployment a table
    # of the same name starts from no observations and counts only its own
    ours = int(_advice(client, table)["body"]["sample_count"])
    with SyncMedullaClient.connect(
        socket_path=advice_graph.socket_path,
        verified_context=tenant_request_context(OTHER_TENANT),
    ) as stranger:
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            stranger.query.sql(f"SELECT id FROM {table} WHERE body LIKE '%long%'")
    with (
        second_tenant_engine(tmp_path / "o", OTHER_TENANT) as other_engine,
        SyncMedullaClient.connect(
            socket_path=other_engine.socket_path,
            verified_context=tenant_request_context(OTHER_TENANT),
        ) as other,
    ):
        other.query.sql(
            f"CREATE TABLE {table} (id BIGINT PRIMARY KEY, title TEXT, body TEXT, qty "
            f"BIGINT)"
        )
        other.query.sql(
            f"INSERT INTO {table} VALUES (1, 'alpha', 'first long body', 1)"
        )
        assert int(_advice(other, table)["body"]["sample_count"]) == 0
        for _ in range(5):
            other.query.sql(f"SELECT id FROM {table} WHERE body LIKE '%long%'")
        assert int(_advice(other, table)["body"]["sample_count"]) == 5
        assert int(_advice(client, table)["body"]["sample_count"]) == ours

    # zero automatic bindings: no amount of traffic created or queued a binding
    assert _index_names(client) == indexes_before

    # stale schema: a DDL change moves the catalog revision, so the counters seen
    # under the old revision rank as stale. A pinned read refuses; a listing does
    # not refuse on account of that column and still shows every column
    client.query.sql(f"CREATE TABLE {table}_moved (id BIGINT PRIMARY KEY)")
    stale = _advice(client, table)
    assert stale["body"]["eligibility"] == "insufficient_observations"
    assert stale["body"]["reason"] == "SCHEMA_REVISION_STALE"
    assert float(stale["body"]["score"]) == 0.0
    assert set(stale) == {"id", "title", "body", "qty"}
    with pytest.raises(EngineResponseError) as refused:
        client.query.sql(
            "SELECT * FROM information_schema.vector_advice "
            f"WHERE table_name = '{table}' AND column_name = 'body'"
        )
    assert "SCHEMA_REVISION_STALE" in str(refused.value)
    assert _index_names(client) == indexes_before


def _receipt_rows(client, table: str) -> dict[str, dict]:
    rows = client.query.sql(
        "SELECT table_name, column_name, eligibility, score, sample_count, "
        "total_text_search_uses, policy_revision, demand_contribution, "
        "length_contribution, distinct_contribution "
        "FROM information_schema.vector_advice"
    )
    return {r["column_name"]: r for r in rows if r["table_name"] == table}


def _index_names(client) -> list[str]:
    rows = client.query.sql(
        "SELECT index_name FROM information_schema.medulla_index_status"
    )
    return sorted(r["index_name"] for r in rows)


# proves R077.6.5: Column advice: evidence
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R077.6.5")
def test_receipt_matches_observations_binding_unchanged(advice_graph):
    """MEDULLA-FEDERATED-QUERY-R077.6.5: the receipt explains the score from the uses
    issued."""
    client = advice_graph.client
    table = _table(client)
    indexes_before = _index_names(client)
    for _ in range(40):
        client.query.sql(f"SELECT id FROM {table} WHERE body LIKE '%long%'")
    for _ in range(20):
        client.query.sql(f"SELECT id FROM {table} WHERE title LIKE '%a%'")
    rows = _receipt_rows(client, table)
    body, title = rows["body"], rows["title"]
    assert body["eligibility"] == "eligible", body
    assert int(body["sample_count"]) == 40
    assert int(title["sample_count"]) == 20
    for row in (body, title):
        assert int(row["total_text_search_uses"]) == int(
            rows["body"]["sample_count"]
        ) + int(rows["title"]["sample_count"])
        assert row["policy_revision"].startswith("sql_advice/v1 min_samples=")
        parts = (
            float(row["demand_contribution"])
            + float(row["length_contribution"])
            + float(row["distinct_contribution"])
        )
        assert abs(parts - float(row["score"])) < 1e-9
    assert (
        float(body["demand_contribution"]) > float(title["demand_contribution"]) > 0.0
    )
    # a column that is not eligible carries zero contributions
    qty = rows["qty"]
    assert qty["eligibility"] == "unsupported_type"
    assert float(qty["demand_contribution"]) == 0.0
    assert float(qty["length_contribution"]) == 0.0
    assert float(qty["distinct_contribution"]) == 0.0
    assert _index_names(client) == indexes_before
