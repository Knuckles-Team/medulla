"""MEDULLA-LEAN-JUSTIFICATION-R002/R003/R007 served justification journey.

A decidable claim is justified through the served ``JustifyClaim`` method
against a stubbed connector door: the engine's one prover backend is the
lean-mcp CLIENT adapter — the engine never spawns the Lean toolchain — so
the stub is the connector's ``lean_check`` endpoint, answered out-of-band
with the connector's seven-field receipt JSON. The journey is deterministic
WITHOUT the Lean toolchain (the production registry still installs exactly
one adapter and refuses a second), served through the dedicated-engine
pattern (the prover pin and the door endpoint are server-environment
configuration), so the session server is untouched.

The journey: the claim is proposed, justified — the connector's receipt
rides the result and the checked proof comes back bound as the R006 proof
contract (premises = theorem-statement digest + toolchain-version string,
record-normative; the serving generation; no user rule digests) — and the
justification is recorded through the existing epistemic claim-state
surface (``Method::Claims``' proof receipt) and read back as ``proven``
standing with its premises (the epistemic layer's claim justification
state; the served ``EpistemicStatus`` method is the graph-row belief
surface and carries no evidence class, so the claim-state surface is the
one that reports the standing). A sorry-marked check travels as its failing
receipt: the receipt rides the result, is recorded as-is, and the claim's
standing stays ``unproven`` — no surface reports it proven (R007 rule 5).
A testimony claim refuses ``CLAIM_NOT_DECIDABLE`` without a backend
invocation and keeps its class. A stale-generation read — the serving
generation has moved past the checked one (one committed write) — refuses
``PROOF_GENERATION_STALE`` and never silently drops the claim to unproven.
"""

from __future__ import annotations

import asyncio
import json
import os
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

from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

#: The stub toolchain version string the connector's receipts carry
#: (record-normative: the toolchain-version string, not its digest — R007).
TOOLCHAIN_VERSION = "Lean 4.0.0-test"
#: The SHA-256 of the stub toolchain version string — the deployment pin
#: (the SHA-256 of the ``lean --version`` output is the pin, an operational
#: control and not a stored field).
STUB_VERSION_PIN = "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46"
#: The SHA-256 of the decidable statement ``2 + 2 = 4``.
STATEMENT_DIGEST = "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
#: The connector's real audit set for the decidable statement (the three
#: standard axioms ``#print axioms`` reports — the connector is the sole
#: axiom source, R007 rule 4).
STANDARD_AXIOMS = ["Classical.choice", "Quot.sound", "propext"]
THEOREM = "2 + 2 = 4"
#: The connector workspace's check target: the ``lean_check`` arguments the
#: engine holds as references only (R001).
CHECK_TARGET = {
    "project_dir": "/connector-workspace/lean",
    "file": "Arith.lean",
    "declaration": "arith_two_plus_two",
}
#: The sorry-marked declaration the stub door answers with its failing,
#: ``sorry``-bearing receipt (R007 rule 5's journey leg).
SORRY_DECLARATION = "sorry_thm"

# A shape targeting a class this test never uses: it validates the RDF write
# guard without constraining anything the journey writes (the same
# X5-enforce no-op pattern the cross-modal seam test uses).
NOOP_SHAPES = (
    "@prefix sh: <http://www.w3.org/ns/shacl#> .\n"
    "@prefix ex: <http://ex/> .\n"
    "ex:NoOpShape a sh:NodeShape ; sh:targetClass ex:UnusedByThisTest .\n"
)


def _receipt(declaration: str, verdict: str, has_sorry: bool) -> dict[str, Any]:
    """The checker receipt JSON, binding fields included."""
    return {
        "checker_id": "lean4",
        "toolchain_version": TOOLCHAIN_VERSION,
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
            # A failing, sorry-bearing receipt: it rides the result as-is
            # (R007 rule 5); it never launders into a proof.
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
        socket_path = str(tmp_path / "lean-justification.sock")
        log_path = tmp_path / "lean-justification.log"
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
                process,
                socket_path,
                name="lean justification engine",
                log_path=log_path,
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
            stop_server(process, name="lean justification engine", log_path=log_path)
    finally:
        door.shutdown()
        thread.join(timeout=5)


async def _journey(socket_path: str) -> dict[str, Any]:
    context = request_context()
    graph = f"lean-justification-{uuid.uuid4().hex[:8]}"
    admin = await MedullaClient.connect(
        socket_path=socket_path, verified_context=context
    )
    try:
        await admin.tenants.create(graph)
    finally:
        await admin.close()

    client = await MedullaClient.connect(
        socket_path=socket_path, verified_context=context, graph_name=graph
    )
    try:
        # The RDF write guard needs a registered integrity policy before any
        # RDF write (X5-enforce); the no-op shape satisfies it.
        await client.rdf.icv_configure(NOOP_SHAPES)

        decision = dc.DecisionClient(client=client)
        claim_id = f"claim:lean:{uuid.uuid4().hex[:12]}"
        proposed = await decision.claims(dc.claim_propose_op(claim_id))

        # The decidable claim: justified through the served method. The
        # connector's receipt rides the result and the checked proof binds
        # as the R006 proof contract under the serving generation.
        justified = await client.query.justify_claim(
            claim_id,
            {
                "kind": "theorem",
                "theorem_statement": THEOREM,
                "check_target": CHECK_TARGET,
            },
        )

        # The justification is recorded through the existing epistemic
        # claim-state surface: the connector's receipt, recorded as-is (the
        # receipt is the canonical record — R007 rule 1).
        recorded = await decision.claims(
            dc.claim_evidence_op(
                f"{claim_id}:proof",
                claim_id,
                "process",
                supports=True,
                weight_ppm=900_000,
                source_digest=f"sha256:{STATEMENT_DIGEST}",
                proof=justified["receipt"],
            )
        )

        # The claim's epistemic status reads back as PROVEN with its premises.
        read = await decision.claims(dc.claim_get_op(claim_id=claim_id))
        listed = await decision.claims(dc.claim_proven_op(limit=1000))

        # The sorry-marked leg (R007 rule 5): the connector's check answers
        # with its failing, sorry-bearing receipt. The receipt rides the
        # result (no proof binds), is recorded as-is, and the claim's
        # standing stays unproven.
        sorry_claim_id = f"claim:lean:{uuid.uuid4().hex[:12]}"
        sorry_proposed = await decision.claims(dc.claim_propose_op(sorry_claim_id))
        sorry_target = {**CHECK_TARGET, "declaration": SORRY_DECLARATION}
        sorry_justified = await client.query.justify_claim(
            sorry_claim_id,
            {
                "kind": "theorem",
                "theorem_statement": THEOREM,
                "check_target": sorry_target,
            },
        )
        sorry_recorded = await decision.claims(
            dc.claim_evidence_op(
                f"{sorry_claim_id}:proof",
                sorry_claim_id,
                "process",
                supports=True,
                weight_ppm=900_000,
                source_digest=f"sha256:{STATEMENT_DIGEST}",
                proof=sorry_justified["receipt"],
            )
        )
        sorry_read = await decision.claims(dc.claim_get_op(claim_id=sorry_claim_id))

        # A testimony claim never reaches the backend: CLAIM_NOT_DECIDABLE,
        # the claim's evidence class unchanged.
        testimony_refused: str | None = None
        try:
            await client.query.justify_claim(claim_id, {"kind": "testimony"})
        except EngineResponseError as error:
            testimony_refused = error.code

        # The stale-generation leg: the serving generation moves past the
        # checked one (one committed write moves the engine's OCC
        # write-version), and a read asserting the checked generation refuses
        # PROOF_GENERATION_STALE — the claim is never silently dropped.
        await client.rdf.add_triples(
            ntriples=(
                f"<urn:lean:{uuid.uuid4().hex[:8]}> <urn:justified> <urn:true> .\n"
            )
        )
        stale_refused: str | None = None
        try:
            await client.query.justify_claim(
                claim_id,
                {
                    "kind": "theorem",
                    "theorem_statement": THEOREM,
                    "check_target": CHECK_TARGET,
                },
                generation=justified["proof"]["generation"],
            )
        except EngineResponseError as error:
            stale_refused = error.code

        # The claims keep their standings after every refusal: the proven
        # claim stays proven, the sorry-marked claim stays unproven.
        after = await decision.claims(dc.claim_get_op(claim_id=claim_id))
        after_sorry = await decision.claims(dc.claim_get_op(claim_id=sorry_claim_id))

        return {
            "claim_id": claim_id,
            "proposed": proposed,
            "justified": justified,
            "recorded": recorded,
            "read": read,
            "listed": listed,
            "sorry_claim_id": sorry_claim_id,
            "sorry_proposed": sorry_proposed,
            "sorry_justified": sorry_justified,
            "sorry_recorded": sorry_recorded,
            "sorry_read": sorry_read,
            "testimony_refused": testimony_refused,
            "stale_refused": stale_refused,
            "after": after,
            "after_sorry": after_sorry,
        }
    finally:
        await client.close()


# proves T-002 (the R002/R003 served journey), T-009 (the stale-generation
# refusal leg) and the R007 rule 5 sorry leg: a sorry-marked check travels
# as its failing receipt, recorded as-is with the standing unproven.
# spec: MEDULLA-LEAN-JUSTIFICATION-R002
# spec: MEDULLA-LEAN-JUSTIFICATION-R003
@pytest.mark.spec("MEDULLA-LEAN-JUSTIFICATION-R002")
@pytest.mark.spec("MEDULLA-LEAN-JUSTIFICATION-R003")
def test_proven_claim_round_trips_through_with_proof_and_epistemic_status(
    tmp_path: Path,
) -> None:
    with _lean_engine(tmp_path) as socket_path:
        outcome = asyncio.run(_journey(socket_path))

    assert outcome["proposed"]["state"] == "proposed"

    # The checked proof comes back bound as the R006 proof contract: each
    # premise is the theorem-statement digest plus the toolchain-version
    # string (record-normative — the deployment pin is the SHA-256 of that
    # string, an operational control and not a stored field), the generation
    # names the serving generation, and no user rule digests ride.
    justified = outcome["justified"]
    assert justified["claim_id"] == outcome["claim_id"]
    proof = justified["proof"]
    assert proof["premises"] == [STATEMENT_DIGEST, TOOLCHAIN_VERSION]
    assert proof["generation"]
    assert proof["rule_digests"] == []

    # The connector's receipt rides the served result verbatim (the receipt
    # is the canonical record — R007 rule 1).
    receipt = justified["receipt"]
    assert receipt["checker_id"] == "lean4"
    assert receipt["toolchain_version"] == TOOLCHAIN_VERSION
    assert receipt["declaration"] == CHECK_TARGET["declaration"]
    assert receipt["has_sorry"] is False
    assert receipt["verdict"] == "pass"

    # The recorded justification reads back as PROVEN with its premises: the
    # claim-state surface derives the standing from the receipt (never
    # stored), and the ProvenClaims rows name it proven on the standard
    # axioms.
    claim = outcome["read"]["claim"]
    assert claim["proof_standing"] == "proven"
    receipts = [item["proof"] for item in claim["evidence"] if item.get("proof")]
    assert [receipt["declaration"] for receipt in receipts] == [
        CHECK_TARGET["declaration"]
    ]
    assert [receipt["toolchain_version"] for receipt in receipts] == [TOOLCHAIN_VERSION]
    mine = [
        row
        for row in outcome["listed"]["claims"]
        if row["claim_id"] == outcome["claim_id"]
    ]
    assert [(row["claim_id"], row["standing"]) for row in mine] == [
        (outcome["claim_id"], "proven")
    ]
    assert mine[0]["axioms"] == STANDARD_AXIOMS

    # The sorry-marked leg: the check answered with the connector's failing,
    # sorry-bearing receipt — it rides the result with NO proof bound, is
    # recorded as-is, and the claim's standing stays unproven: no surface
    # reports it proven (R007 rule 5).
    assert outcome["sorry_proposed"]["state"] == "proposed"
    sorry_justified = outcome["sorry_justified"]
    assert sorry_justified["claim_id"] == outcome["sorry_claim_id"]
    assert sorry_justified.get("proof") is None
    sorry_receipt = sorry_justified["receipt"]
    assert sorry_receipt["verdict"] == "fail"
    assert sorry_receipt["has_sorry"] is True
    assert outcome["sorry_read"]["claim"]["proof_standing"] == "unproven"
    assert not [
        row
        for row in outcome["listed"]["claims"]
        if row["claim_id"] == outcome["sorry_claim_id"]
    ]

    # A testimony claim refuses CLAIM_NOT_DECIDABLE without a backend
    # invocation; its evidence class is unchanged (the refusal is never a
    # result).
    assert outcome["testimony_refused"] == "CLAIM_NOT_DECIDABLE"

    # A stale-generation read refuses PROOF_GENERATION_STALE, and the claim
    # is never silently dropped to unproven: after both refusals the recorded
    # justification still reads back proven.
    assert outcome["stale_refused"] == "PROOF_GENERATION_STALE"
    assert outcome["after"]["claim"]["proof_standing"] == "proven"
    assert outcome["after_sorry"]["claim"]["proof_standing"] == "unproven"
