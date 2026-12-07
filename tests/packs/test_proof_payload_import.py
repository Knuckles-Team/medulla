"""MEDULLA-LEAN-JUSTIFICATION-R005 served proof-payload import.

A pack carries machine-checked justifications as typed individuals in its
ontology entries: each ``prover#ProofPayload`` individual names its claim
IRI, the formalized theorem statement, the claimed theorem-statement digest,
the claimed toolchain digest and the checked-proof artifact reference. At
import the engine verifies each payload's digests against the registered
prover backend (the stubbed Lean toolchain — the accepted adapter-test
pattern, served through the dedicated-engine pattern so the journey is
deterministic WITHOUT the Lean toolchain and the session server is
untouched).

The journey: a pack with one valid and one mismatched proof payload imports
— the valid justification is recorded on the receipt (the digests the
backend bound, which are exactly the ones the payload claimed) and the
mismatched payload is refused by its typed code ``PROOF_DIGEST_MISMATCH``;
the pack imports without that justification. A pack with zero proof
payloads imports with an empty justification set, not an error.
"""

from __future__ import annotations

import asyncio
import json
import os
import sys
import uuid
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    bootstrap_context,
    find_server_binary,
    request_context,
    spawn_server,
    stop_server,
    strict_server_env,
    wait_for_server,
)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
from ontology_pack_support import import_entries, ontology_entry

from medulla import ConnectorPackEntryContent
from medulla.client import MedullaClient, SyncMedullaClient
from medulla.generated.connector_pack import PackAnnotations, PackEntryKind

#: The SHA-256 of the stub's trimmed ``lean --version`` output
#: (``Lean 4.0.0-test``) — the same stub digest the bound adapter tests pin.
STUB_VERSION_PIN = "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46"
#: The SHA-256 of the decidable statement ``2 + 2 = 4``.
STATEMENT_DIGEST = "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
THEOREM = "2 + 2 = 4"
ARTIFACT = "rfl"
VALID_CLAIM = "urn:claim:proof-payload:valid"
MISMATCHED_CLAIM = "urn:claim:proof-payload:mismatched"

PROOF_WARNING_CODES = frozenset(
    {"PROOF_DIGEST_MISMATCH", "PROVER_UNAVAILABLE", "PROVER_BUDGET_EXCEEDED"}
)


def _payload_turtle(subject: str, claim: str, toolchain_digest: str) -> str:
    """One proof payload individual; the theorem digest is the real one."""
    return (
        "@prefix prover: <https://knuckles-team.github.io/ontology/prover#> .\n"
        "@prefix payload: <urn:proof-payload:> .\n"
        f"payload:{subject} a prover:ProofPayload ;\n"
        f"    prover:claim <{claim}> ;\n"
        f'    prover:theoremStatement "{THEOREM}" ;\n'
        f'    prover:theoremDigest "{STATEMENT_DIGEST}" ;\n'
        f'    prover:toolchainDigest "{toolchain_digest}" ;\n'
        f'    prover:proofArtifact "{ARTIFACT}" .\n'
    )


def _mixed_turtle() -> str:
    valid = _payload_turtle("valid", VALID_CLAIM, STUB_VERSION_PIN)
    # The mismatched payload claims a toolchain digest the registered backend
    # never verified: its digests do not verify against the recorded
    # toolchain, so the payload refuses PROOF_DIGEST_MISMATCH.
    mismatched = _payload_turtle("mismatched", MISMATCHED_CLAIM, "0" * 64)
    return valid + "\n" + mismatched


@contextmanager
def _lean_engine(tmp_path: Path) -> Iterator[str]:
    """One served engine configured with the stubbed Lean toolchain.

    The stubbed toolchain is the accepted adapter-test pattern: the ``lean``
    binary is a shell script playing the kernel — ``--version`` answers the
    stub version (matching the pin) and a check invocation exits 0 with a
    clean transcript, so the kernel verifies the batched proof. The pin and
    the elan home are server-environment configuration, served through the
    dedicated-engine pattern so the session server is untouched.
    """
    home = tmp_path / "elan"
    bin_dir = home / "toolchains" / "leanprover--lean4---2026-12-07" / "bin"
    bin_dir.mkdir(parents=True)
    lean = bin_dir / "lean"
    lean.write_text('#!/bin/sh\necho "Lean 4.0.0-test"\n')
    lean.chmod(0o755)

    binary = find_server_binary()
    if binary is None:
        pytest.fail("no full-featured medulla-server binary is built")
    socket_path = str(tmp_path / "proof-payload.sock")
    log_path = tmp_path / "proof-payload.log"
    env = {
        **os.environ,
        **strict_server_env(
            str(tmp_path / "security"),
            auth_secret=os.environ["GRAPH_SERVICE_AUTH_SECRET"],
            persist_dir=str(tmp_path / "persist"),
        ),
        "MEDULLA_TENANT": TEST_TENANT,
        "MEDULLA_LEAN_TOOLCHAIN_PIN": STUB_VERSION_PIN,
        "ELAN_HOME": str(home),
    }
    process = spawn_server(
        [binary, "--socket-path", socket_path], env=env, log_path=log_path
    )
    try:
        wait_for_server(
            process, socket_path, name="proof payload engine", log_path=log_path
        )
        system = SyncMedullaClient.connect(
            socket_path=socket_path,
            verified_context={**bootstrap_context(), "tenant": TEST_TENANT},
        )
        try:
            system.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            system.close()
        yield socket_path
    finally:
        stop_server(process, name="proof payload engine", log_path=log_path)


async def _journey(socket_path: str) -> dict[str, Any]:
    client = await MedullaClient.connect(
        socket_path=socket_path, verified_context=request_context()
    )
    try:
        mixed_connector = f"proof-payload-{uuid.uuid4().hex[:8]}"
        empty_connector = f"proof-empty-{uuid.uuid4().hex[:8]}"
        mixed = await import_entries(
            client,
            mixed_connector,
            [ontology_entry(mixed_connector, "proof-payload", _mixed_turtle())],
        )
        # The zero-payload leg: a pack with one tool entry and no proof
        # payload individuals — the empty justification set is not an error.
        tool = ConnectorPackEntryContent(
            kind=PackEntryKind.TOOL,
            uri=f"tool://{empty_connector}/probe",
            name="probe",
            media_type="application/json",
            body=json.dumps({"name": "probe", "description": "A tool."}).encode(),
            input_schema=b'{"type":"object"}',
            annotations=PackAnnotations(),
        )
        empty = await import_entries(client, empty_connector, [tool])
        return {
            "mixed": mixed,
            "empty": empty,
            "mixed_uri": f"ontology://{mixed_connector}/proof-payload.ttl",
        }
    finally:
        await client.close()


# proves T-003's import half and the import refusal half of T-008: the valid
# justification records, the mismatched payload refuses by its typed code,
# and a pack with zero proof payloads imports with an empty justification
# set — never an error.
# spec: MEDULLA-LEAN-JUSTIFICATION-R005
@pytest.mark.spec("MEDULLA-LEAN-JUSTIFICATION-R005")
def test_digest_mismatch_refuses_payload(tmp_path: Path) -> None:
    with _lean_engine(tmp_path) as socket_path:
        outcome = asyncio.run(_journey(socket_path))

    # The pack with one valid and one mismatched proof payload imports.
    mixed = outcome["mixed"]
    assert mixed["result"] == "imported", mixed
    receipt = mixed["receipt"]

    # The valid justification is recorded: the digests the backend bound,
    # exactly the ones the payload claimed.
    assert receipt["proof_justifications"] == [
        {
            "claim_iri": VALID_CLAIM,
            "theorem_digest": STATEMENT_DIGEST,
            "toolchain_digest": STUB_VERSION_PIN,
        }
    ]

    # The mismatched payload is refused by its typed code, attributed to its
    # ontology entry; the mismatched claim is never recorded.
    warnings = [
        warning
        for warning in receipt["warnings"]
        if warning["code"] in PROOF_WARNING_CODES
    ]
    assert len(warnings) == 1, receipt["warnings"]
    assert warnings[0]["code"] == "PROOF_DIGEST_MISMATCH"
    assert warnings[0]["uri"] == outcome["mixed_uri"]
    assert MISMATCHED_CLAIM in warnings[0]["detail"]
    assert VALID_CLAIM not in warnings[0]["detail"]

    # A pack with zero proof payloads imports with an empty justification
    # set, not an error.
    empty = outcome["empty"]
    assert empty["result"] == "imported", empty
    assert empty["receipt"]["proof_justifications"] == []
    assert not [
        warning
        for warning in empty["receipt"]["warnings"]
        if warning["code"] in PROOF_WARNING_CODES
    ]
