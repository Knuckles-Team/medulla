"""Every way to write a row, against every kind of row, with the one expected answer.

MEDULLA-IDENTITY-R760.35 and R760.45: a caller changes a row exactly when it is its own or
its owner opened it for changes. A row it only reads stays as it is, and the refusal says so.
R760.5 and R760.9: a write of a row it may not read changes nothing. It answers as for an absent row, or is
refused with the text of an absent row. R760.4: only its owner removes a row or changes its
access keys. A plain replacement by somebody else keeps every stored access key.
"""

from __future__ import annotations

import os
import re
import uuid
from collections.abc import Callable, Iterator
from dataclasses import dataclass

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import (
    ADDS_TO_A_ROW,
    CHANGES,
    CREATES,
    CREATES_ONLY,
    EDGE_ADDS,
    EDGES,
    KNOWS,
    MERGES,
    REFUSES_A_TAKEN_ID,
    REMOVALS,
    TEXT,
    RefusedInAnswer,
    Target,
    labelled,
)

try:
    from conftest import register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import register_commons_agents, request_context

pytestmark = pytest.mark.spec(
    "MEDULLA-IDENTITY-R760.4",
    "MEDULLA-IDENTITY-R760.5",
    "MEDULLA-IDENTITY-R760.9",
    "MEDULLA-IDENTITY-R760.35",
    "MEDULLA-IDENTITY-R760.45",
)

WRITER, OTHER = "matrix-writer", "matrix-other"
#: Replacements that name no access key and therefore keep the stored ones.
KEEP_ACCESS = frozenset({"node-add", "batch-add", "many-graphs-add"})
REPLACES = CREATES.keys() - ADDS_TO_A_ROW - KEEP_ACCESS
ACCESS_KEYS = (
    "_owner_id",
    "_owner",
    "_shared_scope",
    "_grants",
    "_grant_rights",
    "_visibility",
)

#: What the writer may do with a row: change it, read it, or not know of it.
CHANGES_IT, READS_IT, HIDDEN = "changes", "reads", "hidden"
#: Row kinds: who stores the row, its access keys, and what the writer may do with it.
ROWS: dict[str, tuple[str, dict[str, object], str]] = {
    "own": ("writer", {}, CHANGES_IT),
    "own private": ("writer", {"_shared_scope": "private"}, CHANGES_IT),
    "of another agent": ("other", {}, READS_IT),
    "shared with all": ("other", {"_shared_scope": "commons"}, READS_IT),
    "opened for all": (
        "other",
        {"_shared_scope": "commons", "_grant_rights": {"*": "write"}},
        CHANGES_IT,
    ),
    "granted": ("other", {"_shared_scope": "private", "_grants": WRITER}, READS_IT),
    "granted to a third": (
        "other",
        {"_shared_scope": "private", "_grants": "matrix-third"},
        HIDDEN,
    ),
    "shared by name": (
        "other",
        {"_shared_scope": "org", "_grants": [WRITER]},
        READS_IT,
    ),
    "opened by name": (
        "other",
        {
            "_shared_scope": "org",
            "_grants": [WRITER],
            "_grant_rights": {WRITER: "write"},
        },
        CHANGES_IT,
    ),
    "shared by name with a third": (
        "other",
        {"_shared_scope": "org", "_grants": ["matrix-third"]},
        HIDDEN,
    ),
    "private of another agent": ("other", {"_shared_scope": "private"}, HIDDEN),
    "of the system": ("system", {}, HIDDEN),
    # Nobody owns it, so everybody who reads it changes it.
    "of the system, for all": ("system", {"_shared_scope": "commons"}, CHANGES_IT),
}


#: The refusal of a row the caller may not read: the text of an absent one.
UNREADABLE = "refused: INVALID_ARGUMENT: node 'ROW' does not exist"
#: The refusal of a row the caller reads and may not change.
READING = "shared with you for reading"
#: The refusal of a write that takes the access keys of another owner's row away.
NOT_ITS_OWNER = (
    "node 'ROW' confers authority: only its owner may change its access keys"
)


@dataclass
class Scene:
    graph: str
    system: SyncMedullaClient
    writer: SyncMedullaClient
    other: SyncMedullaClient

    def store(self, kind: str) -> Target:
        author, access, _ = ROWS[kind]
        target = self.absent()
        getattr(self, author).nodes.add(
            target.node,
            {
                **labelled("Note"),
                "key": target.key,
                "text": "original",
                TEXT: "original",
                # A sweep by importance passes over a row that has none.
                "importance": 0.5,
                **access,
            },
        )
        return target

    def absent(self) -> Target:
        key = uuid.uuid4().hex
        return Target(self.graph, f"<urn:matrix:{key}>", key)

    def stored(self, target: Target) -> object:
        if not self.system.nodes.has(target.node):
            return None
        return self.system.nodes.properties(target.node)


@pytest.fixture(scope="module")
def scene() -> Iterator[Scene]:
    graph = f"medulla-matrix-{uuid.uuid4().hex}"

    def connect(**who: str) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(**who),
        )

    system = connect()
    system.tenants.create(graph, graph_type="Global")
    register_commons_agents(WRITER, OTHER, graph=graph)
    writer, other = connect(agent_id=WRITER), connect(agent_id=OTHER)
    try:
        yield Scene(graph, system, writer, other)
    finally:
        writer.close()
        other.close()
        system.tenants.delete(graph)
        system.close()


def _answer(call: Callable[[], object], *names: str) -> str:
    """What a caller learns from a write, without the names and digests it sent."""
    try:
        text = str(call())
    except (EngineResponseError, RefusedInAnswer) as error:
        text = f"refused: {error}"
    for name in names:
        text = text.replace(name, "ROW").replace(name.strip("<>"), "ROW")
    return re.sub(r"cause-\w+|'(request_sha256|batch_id)': '[^']*'", "digest", text)


@pytest.mark.parametrize("kind", sorted(ROWS))
@pytest.mark.parametrize("write", sorted(CREATES | CHANGES | MERGES | REMOVALS))
def test_a_row_changes_exactly_when_its_writer_may_change_it(
    scene: Scene, write: str, kind: str
) -> None:
    run = (CREATES | CHANGES | MERGES | REMOVALS)[write]
    target = scene.store(kind)
    before = scene.stored(target)
    assert before is not None
    answer = _answer(lambda: run(scene.writer, target), target.node, target.key)
    after = scene.stored(target)
    author, _, right = ROWS[kind]
    if right == READS_IT:
        assert READING in answer or NOT_ITS_OWNER in answer, answer
        assert after == before
        return
    changes = right == CHANGES_IT
    if changes and author != "writer" and write in REPLACES | set(REMOVALS):
        assert NOT_ITS_OWNER in answer or READING in answer, answer
        assert after == before
        return
    if changes:
        assert not answer.startswith("refused"), answer
        assert (after is None) if write in REMOVALS else (after != before)
        if after is not None:
            # An owner that leaves a visibility key out of its own replacement withdraws it.
            for key in ACCESS_KEYS[: 2 if author == "writer" else None]:
                assert after.get(key) == before.get(key), key
        return
    assert after == before, answer
    if write in CREATES:
        assert answer.startswith("refused"), answer
    elif write not in MERGES:
        absent = scene.absent()
        expected = _answer(lambda: run(scene.writer, absent), absent.node, absent.key)
        assert answer in (expected, UNREADABLE)


@pytest.mark.parametrize("kind", sorted(ROWS))
@pytest.mark.parametrize("write", sorted(CREATES_ONLY))
def test_a_create_leaves_a_stored_row_as_it_is(
    scene: Scene, write: str, kind: str
) -> None:
    target = scene.store(kind)
    before = scene.stored(target)
    answer = _answer(lambda: CREATES_ONLY[write](scene.writer, target), target.node)
    assert scene.stored(target) == before
    if write in REFUSES_A_TAKEN_ID:
        readable = ROWS[kind][2] != HIDDEN
        assert answer.startswith("refused"), answer
        assert ("NODE_ID_EXISTS" in answer) == readable, answer


@pytest.mark.parametrize("kind", sorted(ROWS))
@pytest.mark.parametrize("write", sorted(EDGES))
def test_an_edge_changes_when_its_writer_may_change_the_source_and_read_the_target(
    scene: Scene, write: str, kind: str
) -> None:
    for side in ("source", "target"):
        open_a, open_b = scene.store("own"), scene.store("own")
        end = scene.store(kind)

        def ends(row: Target, near: Target = open_a, side: str = side) -> list[str]:
            pair = [row.node, near.node]
            return pair if side == "source" else pair[::-1]

        if write not in EDGE_ADDS:
            scene.system.edges.add(*ends(end), {"relationship": KNOWS})
        scene.system.edges.add(open_a.node, open_b.node, {"relationship": KNOWS})

        def run(row: Target, near: Target = open_a, far: Target = open_b) -> str:
            first, second = ends(row, near)
            return _answer(
                lambda: EDGES[write](
                    scene.writer, scene.graph, first, second, near.node, far.node
                ),
                row.node,
            )

        before = sorted(map(str, scene.system.edges.list()))
        answer = run(end)
        after = sorted(map(str, scene.system.edges.list()))
        right = ROWS[kind][2]
        if right == READS_IT and side == "source":
            assert READING in answer, answer
            assert after == before
        elif right != HIDDEN:
            assert not answer.startswith("refused"), (side, answer)
            assert after != before, side
        else:
            assert after == before, (side, answer)
            assert answer in (run(scene.absent()), UNREADABLE), side
