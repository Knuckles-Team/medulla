"""MEDULLA-IDENTITY-R945: an administrator has the scope and the capability.

Three persons ask for what only an administrator may do. One holds the scope in the
token and no capability in the engine, one the capability and no scope, one both. The
engine's own contract says which methods are an administrator's.
"""

from __future__ import annotations

import asyncio
import uuid
from collections.abc import Iterator
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    register_commons_agents,
    request_context,
)

from identity.test_graph_right_served import _answer
from identity.test_malformed_requests_served import _example, _methods
from medulla.client import MedullaClient, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R945")

# The door of a share is its owner's, and these say in other words who may ask.
OTHER_DOORS = {"Shutdown"}


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    """The walk sends the methods of an administrator, so it has its own engine."""
    return {}


def _connect(agent: str, scopes: list[str]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        verified_context=request_context(agent_id=agent, scopes=scopes)
    )


@pytest.fixture
def person(dedicated_engine: Any) -> str:
    """A registered person without the administrator capability."""
    name = f"service:person-{uuid.uuid4().hex[:8]}"
    register_commons_agents(name)
    return name


@pytest.fixture
def system(dedicated_engine: Any) -> Iterator[SyncMedullaClient]:
    opened = SyncMedullaClient.connect(verified_context=request_context())
    yield opened
    opened.close()


def _administers(action: str) -> bool:
    return action.endswith((":admin", ":control")) or action.startswith(
        ("admin:", "security:", "observe:")
    )


def _administrative() -> list[str]:
    """The methods whose action is an administrator's, by the engine's contract."""

    async def read() -> list[dict[str, Any]]:
        client = await MedullaClient.connect(verified_context=request_context())
        rows: list[dict[str, Any]] = []
        try:
            page = await client.describe_contract()
            rows += page["methods"]
            while page["next_cursor"] is not None:
                page = await client.describe_contract(cursor=page["next_cursor"])
                rows += page["methods"]
        finally:
            await client.close()
        return rows

    rows = asyncio.run(read())
    return [row["id"] for row in rows if _administers(row["policy"]["authz_action"])]


def test_the_scope_alone_administers_nothing(
    person: str, system: SyncMedullaClient
) -> None:
    methods = _methods()
    asked = [m for m in _administrative() if m in methods and m not in OTHER_DOORS]
    assert len(asked) > 50, asked
    wrong = []
    for scopes in (["*"], ["kg:admin"]):
        client = _connect(person, scopes)
        try:
            for method in asked:
                model = methods[method]
                schema = model.model_json_schema() if model else {"type": "object"}
                params = _example(schema, schema.get("$defs", {}), True, True)
                said = _answer(client, method, params, "__commons__")
                if said is not None and "ADMIN_RIGHT_MISSING" not in said:
                    wrong.append(f"{scopes} {method}: {said}"[:300])
        finally:
            client.close()
    assert not wrong, "\n".join(wrong)


def test_the_capability_alone_administers_nothing(system: SyncMedullaClient) -> None:
    narrow = _connect(TEST_AGENT_ID, ["kg:read", "kg:write"])
    try:
        said = str(_answer(narrow, "CatalogList", {}, "__commons__"))
        assert said.startswith("ACCESS_DENIED") and "required scope" in said, said
        assert str(_answer(system, "CatalogList", {}, "__commons__")).startswith(
            "answered"
        )
    finally:
        narrow.close()


def test_a_withdrawn_capability_closes_at_the_next_request(
    person: str, system: SyncMedullaClient
) -> None:
    client = _connect(person, ["*"])
    try:

        def register(role: str, roles: list[str]) -> None:
            system.consensus.register_identity(
                person,
                role,
                [],
                roles,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )

        def asks() -> str:
            return str(_answer(client, "CatalogList", {}, "__commons__"))

        assert "ADMIN_RIGHT_MISSING" in asks()
        register("System", [])
        assert asks().startswith("answered"), asks()
        register("Agent", ["commons-access"])
        assert "ADMIN_RIGHT_MISSING" in asks()
    finally:
        client.close()
