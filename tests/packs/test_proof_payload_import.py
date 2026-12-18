"""MEDULLA-LEAN-JUSTIFICATION-R005 served proof-payload import.

A pack carries machine-checked justifications as typed individuals in its
ontology entries: each ``prover#ProofPayload`` individual names its claim
IRI, the formalized theorem statement, the claimed theorem-statement digest,
the claimed toolchain digest and the connector workspace's check target (the
project directory, the file and the declaration of the ``lean_check`` call).
At import the engine verifies each payload through the engine's ONE prover
backend — the lean-mcp CLIENT adapter: the check is the connector's
``lean_check`` through the configured door, and the connector's receipt is
the only thing the engine sees. The stubbed door (an out-of-band HTTP server
answering with the connector's seven-field receipt JSON) is the accepted
adapter-test pattern, served through the dedicated-engine pattern so the
journey is deterministic WITHOUT the Lean toolchain and the session server
is untouched.

The journey: a pack with one valid, one mismatched and one sorry-marked
proof payload imports — the valid justification is recorded on the receipt
(the digests the backend bound, which are exactly the ones the payload
claimed), the mismatched payload is refused by its typed code
``PROOF_DIGEST_MISMATCH`` and the sorry-marked payload's check answered with
a non-passing receipt, which rides as its own ``PROOF_NOT_PROVEN`` warning
(R007 rule 5 — never the digest code); the pack imports without those
justifications. A pack with zero proof payloads imports with an empty
justification set, not an error.
"""

from __future__ import annotations

import asyncio
import json
import os
import sys
import threading
import uuid
from collections.abc import Iterator
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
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

#: The SHA-256 of the stub door's reported ``lean --version`` output
#: (``Lean 4.0.0-test``) — the same stub digest the bound adapter tests pin.
STUB_VERSION_PIN = "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46"
#: The SHA-256 of the decidable statement ``2 + 2 = 4``.
STATEMENT_DIGEST = "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
THEOREM = "2 + 2 = 4"
#: The connector's real audit set for the decidable statement (the three
#: standard axioms ``#print axioms`` reports — the connector is the sole
#: axiom source, R007 rule 4).
STANDARD_AXIOMS = ["Classical.choice", "Quot.sound", "propext"]
#: The connector workspace's check target the payloads reference.
PROJECT_DIR = "/connector-workspace/lean"
CHECK_FILE = "Arith.lean"
DECLARATION = "arith_two_plus_two"
#: The sorry-marked declaration the stub door answers with its failing,
#: ``sorry``-bearing receipt.
SORRY_DECLARATION = "sorry_thm"
VALID_CLAIM = "urn:claim:proof-payload:valid"
MISMATCHED_CLAIM = "urn:claim:proof-payload:mismatched"
SORRY_CLAIM = "urn:claim:proof-payload:sorry"

PROOF_WARNING_CODES = frozenset(
    {
        "PROOF_DIGEST_MISMATCH",
        "PROOF_NOT_PROVEN",
        "PROVER_UNAVAILABLE",
        "PROVER_BUDGET_EXCEEDED",
    }
)


def _receipt(declaration: str, verdict: str, has_sorry: bool) -> dict[str, Any]:
    """The checker receipt JSON, binding fields included."""
    return {
        "checker_id": "lean4",
        "toolchain_version": "Lean 4.0.0-test",
        "declaration": declaration,
        "artifact_digest": "ab" * 32,
        "axioms": STANDARD_AXIOMS,
        "has_sorry": has_sorry,
        "verdict": verdict,
        "statement_digest": "cd" * 32,
        "type_digest": "cd" * 32,
        "toolchain_digest": "ef" * 32,
        "checker_run_id": "run-1",
    }


class _DoorHandler(BaseHTTPRequestHandler):
    """The stubbed connector door: one ``lean_check`` answer per POST."""

    protocol_version = "HTTP/1.1"

    def do_POST(self) -> None:
        length = int(self.headers.get("content-length") or 0)
        call = json.loads(self.rfile.read(length) or b"{}")
        declaration = call.get("declaration", "")
        if declaration == SORRY_DECLARATION:
            # A failing, sorry-bearing receipt: it rides as-is (R007 rule 5),
            # it never launders into a proof.
            receipt = _receipt(declaration, "fail", True)
        else:
            receipt = _receipt(declaration, "pass", False)
        body = json.dumps(receipt).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args: Any) -> None:
        pass


def _payload_turtle(
    subject: str, claim: str, toolchain_digest: str, declaration: str = DECLARATION
) -> str:
    """One proof payload individual; the theorem digest is the real one."""
    return (
        "@prefix prover: <https://knuckles-team.github.io/ontology/prover#> .\n"
        "@prefix payload: <urn:proof-payload:> .\n"
        f"payload:{subject} a prover:ProofPayload ;\n"
        f"    prover:claim <{claim}> ;\n"
        f'    prover:theoremStatement "{THEOREM}" ;\n'
        f'    prover:theoremDigest "{STATEMENT_DIGEST}" ;\n'
        f'    prover:toolchainDigest "{toolchain_digest}" ;\n'
        f'    prover:projectDir "{PROJECT_DIR}" ;\n'
        f'    prover:file "{CHECK_FILE}" ;\n'
        f'    prover:declaration "{declaration}" .\n'
    )


def _mixed_turtle() -> str:
    valid = _payload_turtle("valid", VALID_CLAIM, STUB_VERSION_PIN)
    # The mismatched payload claims a toolchain digest the connector's
    # receipt never carries: its digests do not verify, so the payload
    # refuses PROOF_DIGEST_MISMATCH.
    mismatched = _payload_turtle("mismatched", MISMATCHED_CLAIM, "0" * 64)
    # The sorry-marked payload's check answers with a failing,
    # sorry-bearing receipt: the digests verify but the receipt is not
    # passing, so the payload refuses PROOF_NOT_PROVEN — never the digest
    # code (R007 rule 5).
    sorry = _payload_turtle(
        "sorry", SORRY_CLAIM, STUB_VERSION_PIN, declaration=SORRY_DECLARATION
    )
    return valid + "\n" + mismatched + "\n" + sorry


@contextmanager
def _lean_engine(tmp_path: Path) -> Iterator[str]:
    """One served engine wired to the stubbed connector door.

    The stubbed door is the accepted adapter-test pattern: the connector's
    ``lean_check`` endpoint, answered out-of-band with the connector's
    seven-field receipt JSON (a passing receipt — or the sorry-bearing
    failing receipt for the sorry-marked declaration). The engine is the
    lean-mcp CLIENT adapter and never spawns the toolchain; the pin and the
    door endpoint are server-environment configuration, served through the
    dedicated-engine pattern so the session server is untouched.
    """
    door = ThreadingHTTPServer(("127.0.0.1", 0), _DoorHandler)
    thread = threading.Thread(target=door.serve_forever, daemon=True)
    thread.start()
    try:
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
            "MEDULLA_LEAN_DOOR_URL": (
                f"http://127.0.0.1:{door.server_address[1]}/lean-check"
            ),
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
    finally:
        door.shutdown()
        thread.join(timeout=5)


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
# the sorry-marked payload's non-passing receipt refuses PROOF_NOT_PROVEN
# (R007 rule 5), and a pack with zero proof payloads imports with an empty
# justification set — never an error.
# spec: MEDULLA-LEAN-JUSTIFICATION-R005
@pytest.mark.spec("MEDULLA-LEAN-JUSTIFICATION-R005")
def test_digest_mismatch_refuses_payload(tmp_path: Path) -> None:
    with _lean_engine(tmp_path) as socket_path:
        outcome = asyncio.run(_journey(socket_path))

    # The pack with one valid, one mismatched and one sorry-marked proof
    # payload imports.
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

    warnings = [
        warning
        for warning in receipt["warnings"]
        if warning["code"] in PROOF_WARNING_CODES
    ]

    # The mismatched payload is refused by its typed code, attributed to its
    # ontology entry; the mismatched claim is never recorded.
    mismatched_warnings = [
        warning for warning in warnings if warning["code"] == "PROOF_DIGEST_MISMATCH"
    ]
    assert len(mismatched_warnings) == 1, receipt["warnings"]
    assert mismatched_warnings[0]["uri"] == outcome["mixed_uri"]
    assert MISMATCHED_CLAIM in mismatched_warnings[0]["detail"]
    assert VALID_CLAIM not in mismatched_warnings[0]["detail"]

    # The sorry-marked payload's check answered with a non-passing receipt:
    # it refuses PROOF_NOT_PROVEN — never the digest code (R007 rule 5) —
    # and its claim is never recorded.
    sorry_warnings = [
        warning for warning in warnings if warning["code"] == "PROOF_NOT_PROVEN"
    ]
    assert len(sorry_warnings) == 1, receipt["warnings"]
    assert sorry_warnings[0]["uri"] == outcome["mixed_uri"]
    assert SORRY_CLAIM in sorry_warnings[0]["detail"]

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
