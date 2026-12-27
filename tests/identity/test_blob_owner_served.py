"""A stored blob is handed out to the identity that stored it, to nobody else.

The digest of a blob is no secret: it stands in rows and answers. Knowing it must
not give the bytes, and must not let another identity hold or release the blob.
"""

from __future__ import annotations

import uuid
from collections.abc import Iterator
from typing import NamedTuple

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    register_commons_agents,
    request_context,
    spawn_one_engine,
)

from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-SCM-R007")

SECRET = "test-medulla-secret"  # sanitizer:ignore synthetic
BYTES = b"the result of a task " * 40


class Callers(NamedTuple):
    service: SyncMedullaClient
    person: SyncMedullaClient
    other: SyncMedullaClient


@pytest.fixture(scope="module")
def callers(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Callers]:
    graph = f"blobs-{uuid.uuid4().hex[:8]}"
    people = [f"usr:{name}-{uuid.uuid4().hex}" for name in ("person", "other")]
    clients: list[SyncMedullaClient] = []
    folder = tmp_path_factory.mktemp("blob-owner")
    with spawn_one_engine(folder, {"MEDULLA_ENCRYPTION_KEY": "k" * 32}) as engine:

        def connect(name: str, context) -> SyncMedullaClient:
            clients.append(
                SyncMedullaClient.connect(
                    socket_path=engine.socket_path,
                    auth_secret=SECRET,
                    graph_name=name,
                    verified_context=context,
                )
            )
            return clients[-1]

        try:
            connect(
                "__commons__", bootstrap_context()
            ).consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
            connect("__commons__", request_context()).tenants.create(graph)
            for person in people:
                register_commons_agents(
                    person,
                    socket_path=engine.socket_path,
                    auth_secret=SECRET,
                    graph=graph,
                )
            yield Callers(
                connect(graph, request_context()),
                *(connect(graph, request_context(agent_id=who)) for who in people),
            )
        finally:
            for client in clients:
                client.close()


@pytest.mark.parametrize("stored_by", ["service", "other"])
def test_a_digest_gives_nobody_else_the_bytes(callers: Callers, stored_by: str) -> None:
    owner = getattr(callers, stored_by)
    digest = owner.blob.store(BYTES)
    for way in ("fetch", "incref", "unref"):
        with pytest.raises(EngineResponseError, match="BLOB_NOT_FOUND"):
            getattr(callers.person.blob, way)(digest)
    assert owner.blob.fetch(digest) == BYTES


def test_an_unknown_digest_and_a_foreign_one_are_answered_alike(
    callers: Callers,
) -> None:
    foreign = callers.service.blob.store(BYTES)
    answers = []
    for digest in (foreign, "0" * len(foreign)):
        with pytest.raises(EngineResponseError) as refused:
            callers.person.blob.fetch(digest)
        answers.append(str(refused.value))
    assert answers[0] == answers[1]


def test_the_same_bytes_of_two_identities_stay_two_blobs(callers: Callers) -> None:
    theirs = callers.other.blob.store(BYTES)
    mine = callers.person.blob.store(BYTES)
    assert callers.person.blob.fetch(mine) == BYTES
    assert callers.other.blob.fetch(theirs) == BYTES
