"""MEDULLA-IDENTITY-R779.2 served proof: no method hides a refusal behind INTERNAL.

The walk sends each method of the contract its smallest requests: the required fields
alone, with empty and with plain values. Hardly any can succeed. The refusal has to
carry a code of the method's own contract, so the caller learns what is wrong.
"""

from __future__ import annotations

import asyncio
import itertools
import uuid
from collections.abc import Iterator
from typing import Any

import pytest
from conftest import request_context

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated import models

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R779.2")

WAIT_S = 20.0
#: The walk in parts, each within the time limit of one test.
PARTS = 8


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    """The walk writes and drops whatever a method allows, so it has its own engine."""
    return {}


def _methods() -> dict[str, type[Any] | None]:
    """Every method of the contract with the model of its parameters."""
    found: dict[str, type[Any] | None] = {}
    for name in dir(models):
        model = getattr(models, name)
        if name.startswith("Method") and "method" in getattr(model, "model_fields", {}):
            found[name.removeprefix("Method")] = getattr(models, f"{name}Params", None)
    return found


def _example(
    schema: dict[str, Any], defs: dict[str, Any], text: bool, entries: bool
) -> Any:
    """The smallest value of `schema`, with or without `text` and `entries`."""
    if "$ref" in schema:
        return _example(defs[schema["$ref"].rsplit("/", 1)[1]], defs, text, entries)
    if "const" in schema:
        return schema["const"]
    if "enum" in schema:
        return schema["enum"][0]
    for key in ("anyOf", "oneOf", "allOf"):
        if key in schema:
            return _example(schema[key][0], defs, text, entries)
    kind = schema.get("type")
    if kind == "object":
        fields = schema.get("properties", {})
        required = schema.get("required", [])
        return {name: _example(fields[name], defs, text, entries) for name in required}
    if kind == "array":
        items = schema.get("items", {})
        count = max(schema.get("minItems", 0), int(entries))
        return [_example(items, defs, text, entries) for _ in range(count)]
    if kind == "string":
        if schema.get("format") == "binary":
            return b"\x00" if entries else b""
        digits = "0" * max(schema.get("minLength", 0), 64 if "pattern" in schema else 0)
        return digits or ("example" if text else "")
    if kind in ("integer", "number"):
        return max(schema.get("minimum", 0), int(entries))
    if kind == "boolean":
        return entries
    return {}


def _requests(model: type[Any] | None) -> list[dict[str, Any]]:
    if model is None:
        return [{}]
    schema = model.model_json_schema()
    defs = schema.get("$defs", {})
    found: list[dict[str, Any]] = []
    for text, entries in itertools.product((False, True), repeat=2):
        params = _example(schema, defs, text, entries)
        if params not in found:
            found.append(params)
    return found


@pytest.fixture
def client(dedicated_engine: Any) -> Iterator[SyncMedullaClient]:
    opened = SyncMedullaClient.connect(verified_context=request_context())
    yield opened
    opened.close()


def _refusal(
    client: SyncMedullaClient, method: str, params: dict[str, Any], graph: str
) -> str:
    """The refusal of one request; empty when the engine served it or sent none."""

    async def send() -> None:
        call = client._client._send(method, params, graph)
        await asyncio.wait_for(call, WAIT_S)

    try:
        asyncio.run_coroutine_threadsafe(send(), client._loop).result()
    except EngineResponseError as refused:
        return str(refused)
    except TimeoutError:
        return "INTERNAL: no answer"
    except (ValueError, TypeError):
        # The client did not send the request, or could not read a good answer.
        return ""
    return ""


@pytest.mark.parametrize("part", range(PARTS))
def test_no_malformed_request_answers_internal(
    client: SyncMedullaClient, part: int
) -> None:
    graph = f"refusal-walk-{uuid.uuid4().hex[:8]}"
    client.tenants.create(graph)
    methods = sorted(_methods().items())
    assert len(methods) > 700
    hidden, refused = [], 0
    for method, model in methods[part::PARTS]:
        for params in _requests(model):
            answer = _refusal(client, method, params, graph)
            refused += bool(answer)
            if answer.startswith("INTERNAL"):
                hidden.append(f"{answer} | {method} {params}"[:300])
    assert refused > len(methods) // PARTS
    assert not hidden, "\n".join(hidden)
