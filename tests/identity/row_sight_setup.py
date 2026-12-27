"""A row of every kind a reader may or may not see, in the commons.

Tests of reads and of writes share it. The author and the reader are members of one
tenant. The engine takes no request of another tenant on this graph, so its System
identity writes the row that belongs to one. Two rows belong to another principal the
reader's own agent carries: the row rules admit the reader to both, so only the rule for
the rows of principals withholds them. Every row holds a secret of its own, so a test
judges an answer by the secret it contains and never by the id.
"""

from __future__ import annotations

import os
import uuid
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from typing import Any

from conftest import (
    NAMED_ACTIONS,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)

from medulla.client import SyncMedullaClient

GRAPH = "__commons__"
MARKING = "row-sight"
VECTOR = [0.25, 0.5, 0.75, 1.0]
#: The rows by kind: whose they are, and how they are shared.
KINDS = ("own", "private", "named", "shared", "marked", "sourced", "foreign")
#: The rows of the other principal of the reader's agent, by kind, with their label.
OF_PRINCIPAL = {"unit": "KnowledgeUnit", "preference": "Preference"}


def _connect(context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=GRAPH,
        verified_context=context,
    )


@dataclass
class RowSightSetup:
    """The rows and the people."""

    word: str
    label: str
    reader: SyncMedullaClient
    #: The reader itself, in a request that holds the marking of the marked row.
    holder: SyncMedullaClient
    author: SyncMedullaClient
    #: The reader's agent, carrying the principal that keeps two rows to itself.
    principal: SyncMedullaClient
    system: SyncMedullaClient
    ids: dict[str, str] = field(default_factory=dict)
    secrets: dict[str, str] = field(default_factory=dict)

    def told(self, answer: Any) -> set[str]:
        """The kinds of row whose secret the answer contains."""
        text = _text(answer)
        return {kind for kind, secret in self.secrets.items() if secret in text}


def _text(answer: Any) -> str:
    """The answer with every byte string readable, also inside other values."""
    if isinstance(answer, (bytes, bytearray)):
        return bytes(answer).decode("utf-8", "replace")
    if isinstance(answer, list) and answer and all(type(n) is int for n in answer):
        # A byte string the engine sends as the numbers of its bytes, as an image is.
        if all(0 <= n < 256 for n in answer):
            return bytes(answer).decode("utf-8", "replace")
    if isinstance(answer, dict):
        return " ".join(f"{_text(k)} {_text(v)}" for k, v in answer.items())
    if isinstance(answer, (list, tuple, set)):
        return " ".join(_text(value) for value in answer)
    return str(answer)


def register_marking(client: SyncMedullaClient, name: str) -> None:
    """Register a marking the way every graph does it: a node that names it."""
    client.nodes.add(f"marking:{name}", {"type": "Marking", "_shared_scope": "org"})


def _write_rows_of_principal(setup: RowSightSetup) -> None:
    """A private knowledge unit and a private preference of the other principal."""
    word = setup.word
    secrets = {kind: f"secret-{uuid.uuid4().hex}" for kind in OF_PRINCIPAL}
    rows: dict[str, dict[str, Any]] = {
        "unit": {
            "name": word,
            "word": word,
            "secret": secrets["unit"],
            "owner": f"usr:p-{word}",
            "owner_tenant": TEST_TENANT,
            "version": 1,
            "share_scope": "private",
        },
        "preference": {
            "key": word,
            "value": secrets["preference"],
            "share": "private",
        },
    }
    for kind, label in OF_PRINCIPAL.items():
        node = f"{kind}-{word}"
        setup.principal.nodes.add(node, {"type": label, **rows[kind]})
        setup.principal.graph.add_embedding(node, VECTOR)
        setup.ids[kind], setup.secrets[kind] = node, secrets[kind]


@contextmanager
def row_sight_setup() -> Iterator[RowSightSetup]:
    """Write the rows, and remove them afterwards."""
    word = f"w{uuid.uuid4().hex}"
    author, reader = f"usr:a-{word}", f"usr:r-{word}"
    # The engine's own identity needs the marking like everybody else, to clean up.
    system = _connect(request_context(scopes=["*", f"marking:{MARKING}"]))
    clients = [system]
    ids: dict[str, str] = {}
    try:
        register_commons_agents(author, reader)
        register_marking(system, MARKING)
        # `*` names no action of an administrator, so the others are named beside it.
        marked = ["*", *NAMED_ACTIONS, f"marking:{MARKING}"]
        contexts = (
            request_context(agent_id=reader),
            request_context(agent_id=reader, scopes=marked),
            request_context(agent_id=author, scopes=marked),
            request_context(agent_id=reader, principal=f"usr:p-{word}"),
        )
        for context in contexts:
            clients.append(_connect(context))
        _, plain, holder, writer, principal = clients
        setup = RowSightSetup(
            word, f"Sight_{word}", plain, holder, writer, principal, system, ids
        )
        rows: dict[str, tuple[SyncMedullaClient, dict[str, Any]]] = {
            "own": (setup.reader, {"_shared_scope": "private"}),
            "private": (setup.author, {"_shared_scope": "private"}),
            # Shared with one person, who is not the reader.
            "named": (
                setup.author,
                {"_shared_scope": "org", "_grants": [f"usr:n-{word}"]},
            ),
            "shared": (setup.author, {"_shared_scope": "org"}),
            "marked": (
                setup.author,
                {"_shared_scope": "org", "_markings": [MARKING]},
            ),
            # Shared by its own keys, and closed to everybody by its source.
            "sourced": (
                setup.author,
                {
                    "_shared_scope": "org",
                    "source_access_public": False,
                    "source_access_read_roles": [f"nobody-{word}"],
                },
            ),
            "foreign": (
                system,
                {
                    "_owner_id": f"usr:s-{word}",
                    "_shared_scope": "org",
                    "tenant": f"other-{word}",
                },
            ),
        }
        assert tuple(rows) == KINDS
        for kind, (keeper, sharing) in rows.items():
            node, secret = f"{kind}-{word}", f"secret-{uuid.uuid4().hex}"
            keeper.nodes.add(
                node,
                {
                    "type": setup.label,
                    "name": word,
                    "word": word,
                    "secret": secret,
                    **sharing,
                },
            )
            keeper.graph.add_embedding(node, VECTOR)
            setup.ids[kind], setup.secrets[kind] = node, secret
        _write_rows_of_principal(setup)
        yield setup
    finally:
        try:
            for node in ids.values():
                system.nodes.remove(node)
        finally:
            for client in clients:
                client.close()
