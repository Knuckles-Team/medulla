"""The hand-written Python pack client against the Rust round-trip vectors."""

from __future__ import annotations

import copy
import json
import pickle
from pathlib import Path
from typing import Any

import pytest
from pydantic import ValidationError

from medulla.connector_pack import (
    ConnectorPackArchive,
    PackEntries,
    _annotations_digest,
    _entry_digest,
    pack_content_digest,
    pack_digest,
    paginate_entries,
)
from medulla.generated.connector_pack import ConnectorPackIndex, PackEntry

pytestmark = pytest.mark.no_engine

_VECTORS = (
    Path(__file__).resolve().parents[1]
    / "crates"
    / "medulla-types"
    / "tests"
    / "fixtures"
    / "connector_pack_digest_vectors.json"
)


def _samples() -> list[dict[str, Any]]:
    samples = json.loads(_VECTORS.read_text(encoding="utf-8"))["samples"]
    assert samples, "the Rust vector file lost every sample"
    return samples


def _entries(index: ConnectorPackIndex) -> list[PackEntry]:
    return [entry for page in index.pages for entry in page.entries]


def _digest(index: ConnectorPackIndex) -> str:
    return pack_digest(index.connector, index.catalog, index.server, _entries(index))


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R001.5")
def test_python_client_matches_pack_vectors() -> None:
    for sample in _samples():
        wire = sample["index"]
        index = ConnectorPackIndex.model_validate(wire)
        # Accept and emit the Rust wire shape unchanged.
        emitted = index.model_dump(mode="json", exclude_none=True)
        assert ConnectorPackIndex.model_validate(emitted) == index
        assert _digest(index) == sample["pack_digest"]
        assert (
            pack_content_digest(index.connector, index.server, _entries(index))
            == sample["pack_content_digest"]
        )
        for entry in [index.server, *_entries(index)]:
            expected = sample["entries"][entry.uri]
            assert _entry_digest(entry).hex() == expected["entry_digest"]
            annotations = entry.annotations
            assert annotations is not None
            assert (
                _annotations_digest(annotations).hex() == expected["annotations_digest"]
            )

        missing = copy.deepcopy(wire)
        del missing["pages"][0]["entries"][0]["name"]
        with pytest.raises(ValidationError):
            ConnectorPackIndex.model_validate(missing)

        extra = copy.deepcopy(wire)
        extra["pages"][0]["entries"][0]["unexpected"] = True
        with pytest.raises(ValidationError):
            ConnectorPackIndex.model_validate(extra)

        changed = copy.deepcopy(wire)
        changed["pages"][0]["entries"][0]["name"] += "-changed"
        assert (
            _digest(ConnectorPackIndex.model_validate(changed)) != sample["pack_digest"]
        )


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R001.5")
def test_an_archive_computes_the_digest_of_each_entry_once(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    index = ConnectorPackIndex.model_validate(_samples()[-1]["index"])
    plain = _entries(index)
    archive = ConnectorPackArchive(b"", index.server, tuple(plain))
    expected = [_entry_digest(entry) for entry in plain]
    computed: list[str] = []

    def counted(entry: PackEntry) -> bytes:
        computed.append(entry.uri)
        return _entry_digest(entry)

    monkeypatch.setattr("medulla.connector_pack._entry_digest", counted)
    names = (index.connector, index.catalog, index.server)
    whole = pack_digest(*names, archive.entries)
    content = pack_content_digest(index.connector, index.server, archive.entries)
    pages = paginate_entries(archive.entries)
    assert sorted(uri for uri in computed if uri != index.server.uri) == sorted(
        entry.uri for entry in plain
    )
    # Another process gets the digests along with the entries.
    there = pickle.loads(pickle.dumps(archive))
    assert there == archive and list(there.entries.digests) == expected
    monkeypatch.undo()
    assert whole == pack_digest(*names, plain)
    assert content == pack_content_digest(index.connector, index.server, plain)
    assert pages == paginate_entries(plain)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R001.5")
def test_changed_entries_get_digests_of_their_own() -> None:
    index = ConnectorPackIndex.model_validate(_samples()[-1]["index"])
    entries = PackEntries(_entries(index))
    before = entries.digests
    other = entries[0].model_copy(update={"name": "another-name"})
    changed = PackEntries([other, *entries[1:]])
    assert changed.digests[0] != before[0] and changed.digests[1:] == before[1:]
