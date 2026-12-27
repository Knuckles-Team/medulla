"""A search whose index is missing is refused, and a damaged index is built again.

An index is derived data. Its fault may cost a refusal or a new build, never a smaller
answer (MEDULLA-FEDERATED-QUERY-R769.1).
"""

import shutil
import time
from pathlib import Path

import msgpack
import pytest
from test_native_no_auth_served import rpc, server

pytestmark = [
    pytest.mark.no_engine,  # The case owns its isolated process.
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R769.1"),
]

ROWS = 20
SEARCH = "MATCH (:IndexedNote) |> TEXT 'zebra' |> LIMIT 50"
SCAN = "MATCH (:IndexedNote)"


def _write(sock, first: int) -> None:
    for number in range(first, first + ROWS):
        row = {"type": "IndexedNote", "text": f"zebra number {number}"}
        params = {
            "node_id": f"note-{number}",
            "properties_msgpack": msgpack.packb(row),
        }
        reply = rpc(sock, "AddNode", params, key=f"index-refusal-{number}")
        assert reply.get("error") is None, reply


def _found(sock, text: str) -> int | str:
    """How many notes an answer names, or its refusal."""
    reply = rpc(sock, "Uql", {"text": text})
    if reply.get("error"):
        return str(reply["error"])
    rows = msgpack.unpackb(reply["result"])["Rows"]["rows"]
    return len({row["id"] for row in rows if row["id"].startswith("note-")})


def _text_indexes(data: Path) -> list[Path]:
    """The directory of each text index of a graph; the engine names it."""
    return [meta.parent for meta in data.rglob("meta.json") if "obs" not in meta.parts]


def test_a_fault_of_the_text_index_never_makes_an_answer_smaller(tmp_path) -> None:
    data = tmp_path / "data"
    with server(tmp_path) as sock:
        _write(sock, 0)
        assert _found(sock, SEARCH) == ROWS
    kept = _text_indexes(data)
    assert kept, "the engine keeps no text index"

    # The description of the index is damaged, then its segments are gone.
    for damage in (
        lambda file: file.name == "meta.json" and file.write_bytes(b"{"),
        lambda file: file.name != "meta.json" and file.unlink(),
    ):
        for index in kept:
            for file in list(index.iterdir()):
                damage(file)
        with server(tmp_path) as sock:
            deadline = time.monotonic() + 30
            while isinstance(found := _found(sock, SEARCH), str):
                assert "INDEX_NOT_READY" in found
                assert time.monotonic() < deadline, "the index is not built again"
                time.sleep(0.1)
            assert found == ROWS

    # Nothing can be kept where the index belongs.
    for index in kept:
        shutil.rmtree(index)
        index.write_text("not a directory")
    with server(tmp_path) as sock:
        for _ in range(2):
            refused = _found(sock, SEARCH)
            assert isinstance(refused, str) and "INDEX_NOT_READY" in refused
            assert str(data) not in refused, "a refusal names no path"
        assert _found(sock, SCAN) == ROWS
