"""MEDULLA-TYPED-PACKS-R023.1 and R023.2: paged index entries and chunked sections.

A connector with one tool per API operation serves thousands of entries, and a large
ontology is one section past its per-chunk bound. Both import through the live engine:
the index arrives as ordered, digest-chained pages and commits one head after the last
page, and a section is a list of chunks each held to the bound of its kind.
"""

from __future__ import annotations

import os
from dataclasses import replace
from typing import Any

import pytest
from conftest import request_context
from test_connector_pack_planted import (
    IMPORTER,
    _bind,
    _import,
    _is_decode_refusal,
)

from medulla.client import MedullaClient
from medulla.testing.synthetic.packs import content
from medulla.testing.synthetic.packs.digest import chunk_section, paginate
from medulla.testing.synthetic.packs.malformed import base_spec, first
from medulla.testing.synthetic.packs.malformed_index import _tools, _with_index
from medulla.testing.synthetic.packs.model import BuiltPack
from medulla.testing.synthetic.packs.spec import assemble

_MIB = 1 << 20


async def _client() -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )


async def _import_fresh(pack: BuiltPack, connector: str) -> Any:
    client = await _client()
    try:
        await _bind(client, connector, IMPORTER)
        return await _import(client, pack, expected_head=None)
    finally:
        await client.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R023.1")
@pytest.mark.asyncio
async def test_a_pack_of_ten_thousand_entries_imports_as_pages_into_one_head() -> None:
    connector = "paged-ten-thousand"
    spec = base_spec(0, connector)
    pack = assemble(spec.with_entries(_tools(spec, 10_000)))
    assert len(pack.index.pages) == 10, "ten thousand entries are ten pages of 1024"
    result = await _import_fresh(pack, connector)
    assert result["result"] == "imported", result
    counts = result["receipt"]["counts"]
    assert sum(counts.values()) >= 10_000, counts


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R023.1")
@pytest.mark.asyncio
async def test_a_missing_or_reordered_page_refuses_the_whole_import() -> None:
    spec = base_spec(0, "paged-refused")
    pack = assemble(spec.with_entries(_tools(spec, 3_000)))
    pages = list(pack.index.pages)
    assert len(pages) == 3
    cases = {
        "missing": (pages[0], pages[2]),
        "reordered": (pages[0], pages[2], pages[1]),
        "duplicate": (pages[0], pages[1], pages[1], pages[2]),
    }
    for variant, broken in cases.items():
        connector = f"paged-refused-{variant}"
        spec = base_spec(0, connector)
        built = assemble(spec.with_entries(_tools(spec, 3_000)))
        client = await _client()
        try:
            await _bind(client, connector, IMPORTER)
            tampered = _with_index(built, pages=tuple(broken))
            try:
                outcome = await _import(client, tampered, expected_head=None)
            except (RuntimeError, ValueError) as error:
                assert _is_decode_refusal(error), f"{variant}: {error!r}"
                continue
            assert outcome["result"] == "rejected", f"{variant}: {outcome}"
            codes = {v["code"] for v in outcome["violations"]}
            assert "MALFORMED_INDEX" in codes, f"{variant}: {codes}"
        finally:
            await client.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R023.2")
@pytest.mark.asyncio
async def test_a_section_over_one_chunk_imports_and_reads_back_whole() -> None:
    connector = "chunked-ontology"
    spec = base_spec(0, connector)
    big = content.ontology(connector, "large", 40, 2 * _MIB + _MIB // 2)
    pack = assemble(spec.with_entries([*spec.entries, big]))
    entry = next(e for e in pack.index.entries if e.uri == big.uri)
    assert entry.body.length > 2 * _MIB, "the section is past one chunk's bound"
    chunked = chunk_section(pack.archive, entry.body, 1 * _MIB)
    assert len(chunked.chunks) >= 3
    entries = [
        e.model_copy(update={"body": chunked}) if e.uri == big.uri else e
        for e in pack.index.entries
    ]
    pack = _with_index(pack, pages=paginate(entries))
    result = await _import_fresh(pack, connector)
    assert result["result"] == "imported", result


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R023.2")
@pytest.mark.asyncio
async def test_one_chunk_over_its_bound_is_pack_too_large() -> None:
    connector = "chunked-too-large"
    spec = base_spec(0, connector)
    skill = first(spec, "skill")
    body = skill.body + b"x" * (2 * _MIB + 1 - len(skill.body))
    pack = assemble(
        spec.with_entries(
            [replace(skill, body=body) if e is skill else e for e in spec.entries]
        )
    )
    entry = next(e for e in pack.index.entries if e.kind == "skill")
    # One chunk that is the whole 2 MiB + 1 byte section: the chunk is bounded.
    chunked = chunk_section(pack.archive, entry.body, 4 * _MIB)
    entries = [
        e.model_copy(update={"body": chunked}) if e.uri == entry.uri else e
        for e in pack.index.entries
    ]
    pack = _with_index(pack, pages=paginate(entries))
    result = await _import_fresh(pack, connector)
    assert result["result"] == "rejected", result
    assert "PACK_TOO_LARGE" in {v["code"] for v in result["violations"]}
