"""Helpers of the composed execution-answer proof (MEDULLA-CQ-ORCH-R008.5).

The inputs are the files of ``fixtures/composed/``. ``ConnectorPack.Import``
(R008.4) lands the seed in the connector's pack graph; the answer reads the
request graph, so the test loads the same seed there explicitly.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Any

from _decision_resident_fixture import publication

from medulla.generated.index_repository import IndexRepositoryScope

COMPOSED = Path(__file__).parent / "fixtures" / "composed"
SEED_PARTS = ("identity", "catalog", "references")
REPO_ID = "repo-composed"
REVISION = "b" * 40


def load_seed_into_request_graph(client: Any) -> dict[str, int]:
    """Load the three seed parts into the connection's graph, the request graph
    the answer reads; returns the summed ``LoadReport``."""
    total = {"triples": 0, "multivalue": 0, "dropped_multivalue": 0}
    for part in SEED_PARTS:
        text = (COMPOSED / f"seed_{part}.ttl").read_text(encoding="utf-8")
        report = client.rdf.add_triples(turtle=text)
        for key in total:
            total[key] += int(report.get(key, 0))
    return total


#: The facts the assembly solver turns on for the two kinds it validates
#: specifically: a tool needs a model profile in its slot whose facts say
#: ``supports_tools``, and a prompt needs a token estimate to fit the model's
#: context window. A static prompt declares no variables; skill and ontology
#: carry no typed facts (``Opaque``), which publishes accept for any kind.
MODEL_FACTS: dict[str, Any] = {
    "facts": "model_profile",
    "provider": "provider:fixture",
    "model_identity": "fixture-model",
    "context_window_tokens": 128_000,
    "max_output_tokens": 4_096,
    "supports_tools": True,
    "supports_structured_output": True,
    "supports_vision": False,
}
PROMPT_FACTS: dict[str, Any] = {
    "facts": "system_prompt",
    "prompt_mode": "static",
    "token_estimate": 64,
    "variables": [],
}


def _publish_component(
    client: Any,
    component_id: str,
    kind: str,
    summary: str,
    capabilities: list[str],
    facts: dict[str, Any] | None = None,
) -> dict[str, str]:
    payload = publication(component_id, kind, {}, summary=summary)
    component = payload["op"]["request"]["component"]
    if facts is not None:
        component["facts"] = facts
    component["declared_capabilities"] = capabilities
    entry = client._send("AgentComponent", payload)["component"]
    return {
        "component_id": component_id,
        "kind": kind,
        "definition_digest": entry["definition_digest"],
    }


def _publish_tool(
    client: Any, component_id: str, summary: str, capabilities: list[str]
) -> dict[str, str]:
    return _publish_component(client, component_id, "tool", summary, capabilities)


def publish_composed_library(client: Any, suffix: str = "") -> list[dict[str, str]]:
    """One runnable agent's worth of components per entry of ``templates.json``.

    The ``tool`` component carries the capability the entry provides; the
    model profile, system prompt, skill and ontology are what make the entry
    staffable: the solver marks the programme infeasible when any kind the
    agent slots name is absent from the candidates (exactly one model profile
    and system prompt, at least one tool, skill and ontology), staffs no
    agent, and a request assigning an ``agent_slot`` then refuses
    ``ASSEMBLY_INPUTS_INVALID``. ``suffix`` keeps ids unique across runs.
    """
    templates = json.loads((COMPOSED / "templates.json").read_text(encoding="utf-8"))
    published: list[dict[str, str]] = []
    for entry in templates["templates"]:
        agent_id = entry["agent_id"]
        role = entry["role"]
        published.append(
            _publish_tool(client, f"{agent_id}{suffix}", role, [entry["provides"]])
        )
        published.append(
            _publish_component(
                client,
                f"{agent_id}-model{suffix}",
                "model_profile",
                role,
                [],
                MODEL_FACTS,
            )
        )
        published.append(
            _publish_component(
                client,
                f"{agent_id}-prompt{suffix}",
                "system_prompt",
                role,
                [],
                PROMPT_FACTS,
            )
        )
        published.append(
            _publish_component(client, f"{agent_id}-skill{suffix}", "skill", role, [])
        )
        published.append(
            _publish_component(
                client, f"{agent_id}-ontology{suffix}", "ontology", role, []
            )
        )
    return published


def publish_tool_components(
    client: Any, count: int, prefix: str = "tool"
) -> list[dict[str, str]]:
    """``count`` ``tool`` components named ``<prefix>-<n>`` with no capability."""
    return [
        _publish_tool(client, f"{prefix}-{n}", f"{prefix}-{n}", [])
        for n in range(count)
    ]


def index_composed_repo(client: Any, graph: str) -> Any:
    """Index the three files of ``fixtures/composed/repo/`` into ``graph``."""
    root = COMPOSED / "repo"
    files = [
        (path.relative_to(root).as_posix(), path.read_bytes())
        for path in sorted(root.rglob("*"))
        if path.is_file()
    ]
    scope = IndexRepositoryScope.model_validate(
        {
            "repository_id": REPO_ID,
            "commits": [],
            "refs": [
                {
                    "ref_name": "refs/heads/main",
                    "revision_id": REVISION,
                    "status": "live",
                }
            ],
            "file_versions": [
                {
                    "ref_name": "refs/heads/main",
                    "path": path,
                    "blob_digest": "sha256:" + hashlib.sha256(body).hexdigest(),
                }
                for path, body in files
            ],
        }
    )
    try:
        client.tenants.create(graph, "Agent")
    except Exception:  # the graph may already exist
        pass
    return client.graph.index_repository(files, scope=scope, graph=graph)
