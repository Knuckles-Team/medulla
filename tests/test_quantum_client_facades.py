"""MEDULLA-QUANTUM-WISDOM-R011: the QuantumClient facades send the wire shape
the engine reads.

The `QuantumOp` wire enum is internally tagged (`{"operation": "rank", ...}`);
the facades used to send an externally tagged shape (`{"op": {"Rank": {...}}}`)
that the generated `MethodQuantumParams` model — and with it the engine's own
decoder — never read. This test pins every facade's params to the internally
tagged shape and validates each against the generated model (`send_quantum`
validates before sending, so a broken shape fails here instead of surfacing as
an engine-side decode error).

# spec: MEDULLA-QUANTUM-WISDOM-R011
"""

from __future__ import annotations

import asyncio
from typing import cast

import pytest
from _client_send_stub import CapturingEngine

from medulla import MedullaClient
from medulla.client import QuantumClient
from medulla.generated import models

pytestmark = pytest.mark.no_engine

_LISTING_ANSWER = {"operation": "list_backends", "backends": []}


# spec: MEDULLA-QUANTUM-WISDOM-R011
def test_the_quantum_facades_send_the_wire_shape_the_engine_reads() -> None:
    engine = CapturingEngine(_LISTING_ANSWER)
    client = QuantumClient(cast(MedullaClient, engine))

    asyncio.run(
        client.rank(
            candidates=[{"id": "alpha", "weight": 0.5}],
            shots=8,
            seed=1,
        )
    )
    asyncio.run(
        client.optimize_qaoa(
            nodes=["a", "b"],
            edges=[{"source": "a", "target": "b"}],
        )
    )
    asyncio.run(client.expectation(program={"ir": 1}, observable_qubits=[0]))
    asyncio.run(client.list_backends())

    assert len(engine.sent) == 4, "every facade must have sent exactly once"
    expected = {
        "rank": {"operation", "candidates", "shots", "seed", "backend_id"},
        "optimize_qaoa": {"operation", "nodes", "edges", "shots", "seed", "backend_id"},
        "expectation": {
            "operation",
            "program",
            "observable_qubits",
            "shots",
            "seed",
            "backend_id",
        },
        "list_backends": {"operation"},
    }
    seen: list[str] = []
    for method, params in engine.sent:
        assert method == "Quantum"
        # The engine's own gate: the generated params model must accept the shape.
        models.MethodQuantumParams.model_validate(params)
        op = params["op"]
        operation = op["operation"]
        seen.append(operation)
        assert set(op) == expected[operation], f"{operation}: {sorted(op)}"
        # The old externally tagged variant names must be gone for good.
        assert not {"Rank", "OptimizeQaoa", "Expectation"} & set(op)
    assert seen == ["rank", "optimize_qaoa", "expectation", "list_backends"]

    # The fieldless variant carries NO fields beyond the tag: a stray
    # "candidates"/"backend_id" key would be a deny_unknown_fields refusal.
    list_op = engine.sent[-1][1]["op"]
    assert list_op == {"operation": "list_backends"}
