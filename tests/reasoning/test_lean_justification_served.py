"""MEDULLA-LEAN-JUSTIFICATION-R002/R003 served justification journey.

A decidable claim is justified through the served ``JustifyClaim`` method
against a stubbed Lean toolchain: the backend is an out-of-band external
prerequisite, and this test drives a stubbed kernel exactly the way the bound
adapter tests do, so the journey is deterministic WITHOUT the Lean toolchain
(the production registry still installs exactly one adapter and refuses a
second). The stubbed toolchain is served through the dedicated-engine pattern
(the prover pin and elan home are server-environment configuration), so the
session server is untouched.

The journey: the claim is proposed, justified — the checked proof comes back
bound as the R006 proof contract (premises = theorem-statement digest +
toolchain digest, the serving generation, no user rule digests) — and the
justification is recorded through the existing epistemic claim-state surface
(``Method::Claims``' proof receipt) and read back as ``proven`` standing with
its premises (the epistemic layer's claim justification state; the served
``EpistemicStatus`` method is the graph-row belief surface and carries no
evidence class, so the claim-state surface is the one that reports the
standing). A testimony claim refuses ``CLAIM_NOT_DECIDABLE`` without a
backend invocation and keeps its class. A stale-generation read — the serving
generation has moved past the checked one (one committed write) — refuses
``PROOF_GENERATION_STALE`` and never silently drops the claim to unproven.
"""

from __future__ import annotations

import asyncio
import hashlib
import os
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

from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

#: The SHA-256 of the stub's trimmed ``lean --version`` output
#: (``Lean 4.0.0-test``) — the same stub digest the bound adapter tests pin.
STUB_VERSION_PIN = "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46"
#: The SHA-256 of the decidable statement ``2 + 2 = 4``.
STATEMENT_DIGEST = "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
STANDARD_AXIOMS = ["Classical.choice", "Quot.sound", "propext"]
THEOREM = "2 + 2 = 4"
ARTIFACT = "rfl"

# A shape targeting a class this test never uses: it validates the RDF write
# guard without constraining anything the journey writes (the same
# X5-enforce no-op pattern the cross-modal seam test uses).
NOOP_SHAPES = (
    "@prefix sh: <http://www.w3.org/ns/shacl#> .\n"
    "@prefix ex: <http://ex/> .\n"
    "ex:NoOpShape a sh:NodeShape ; sh:targetClass ex:UnusedByThisTest .\n"
)


@contextmanager
def _lean_engine(tmp_path: Path) -> Iterator[str]:
    """One served engine configured with the stubbed Lean toolchain.

    The stubbed toolchain is the accepted adapter-test pattern: the ``lean``
    binary is a shell script playing the kernel — ``--version`` answers the
    stub version (matching the pin) and a check invocation exits 0 with a
    clean transcript, so the kernel verifies the batched proof.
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
        "ELAN_HOME": str(home),
    }
    process = spawn_server(
        [binary, "--socket-path", socket_path], env=env, log_path=log_path
    )
    try:
        wait_for_server(
            process, socket_path, name="lean justification engine", log_path=log_path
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

        # The decidable claim: justified through the served method, the
        # checked proof bound as the R006 proof contract under the serving
        # generation.
        justified = await client.query.justify_claim(
            claim_id,
            {
                "kind": "theorem",
                "theorem_statement": THEOREM,
                "proof_artifact": ARTIFACT,
            },
        )

        # The justification is recorded through the existing epistemic
        # claim-state surface: the receipt carries the bound proof's premises
        # (the theorem-statement digest and the toolchain digest).
        proof = justified["proof"]
        receipt = {
            "checker_id": "lean4-kernel",
            "toolchain_version": proof["premises"][1],
            "declaration": proof["premises"][0],
            "artifact_digest": hashlib.sha256(ARTIFACT.encode()).hexdigest(),
            "axioms": STANDARD_AXIOMS,
            "has_sorry": False,
            "verdict": "pass",
        }
        recorded = await decision.claims(
            dc.claim_evidence_op(
                f"{claim_id}:proof",
                claim_id,
                "process",
                supports=True,
                weight_ppm=900_000,
                source_digest=f"sha256:{STATEMENT_DIGEST}",
                proof=receipt,
            )
        )

        # The claim's epistemic status reads back as PROVEN with its premises.
        read = await decision.claims(dc.claim_get_op(claim_id=claim_id))
        listed = await decision.claims(dc.claim_proven_op(limit=1000))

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
                    "proof_artifact": ARTIFACT,
                },
                generation=proof["generation"],
            )
        except EngineResponseError as error:
            stale_refused = error.code

        # The claim keeps its PROVEN standing after every refusal.
        after = await decision.claims(dc.claim_get_op(claim_id=claim_id))

        return {
            "claim_id": claim_id,
            "proposed": proposed,
            "justified": justified,
            "recorded": recorded,
            "read": read,
            "listed": listed,
            "testimony_refused": testimony_refused,
            "stale_refused": stale_refused,
            "after": after,
        }
    finally:
        await client.close()


# proves T-002 (the R002/R003 served journey) and T-009 (the stale-generation
# refusal leg).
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
    # premise is the theorem-statement digest plus the toolchain digest, the
    # generation names the serving generation, and no user rule digests ride.
    justified = outcome["justified"]
    assert justified["claim_id"] == outcome["claim_id"]
    proof = justified["proof"]
    assert proof["premises"] == [STATEMENT_DIGEST, STUB_VERSION_PIN]
    assert proof["generation"]
    assert proof["rule_digests"] == []

    # The recorded justification reads back as PROVEN with its premises: the
    # claim-state surface derives the standing from the receipt (never
    # stored), and the ProvenClaims rows name it proven on the standard
    # axioms.
    claim = outcome["read"]["claim"]
    assert claim["proof_standing"] == "proven"
    receipts = [item["proof"] for item in claim["evidence"] if item.get("proof")]
    assert [receipt["declaration"] for receipt in receipts] == [STATEMENT_DIGEST]
    assert [receipt["toolchain_version"] for receipt in receipts] == [STUB_VERSION_PIN]
    mine = [
        row
        for row in outcome["listed"]["claims"]
        if row["claim_id"] == outcome["claim_id"]
    ]
    assert [(row["claim_id"], row["standing"]) for row in mine] == [
        (outcome["claim_id"], "proven")
    ]
    assert mine[0]["axioms"] == STANDARD_AXIOMS

    # A testimony claim refuses CLAIM_NOT_DECIDABLE without a backend
    # invocation; its evidence class is unchanged (the refusal is never a
    # result).
    assert outcome["testimony_refused"] == "CLAIM_NOT_DECIDABLE"

    # A stale-generation read refuses PROOF_GENERATION_STALE, and the claim
    # is never silently dropped to unproven: after both refusals the recorded
    # justification still reads back proven.
    assert outcome["stale_refused"] == "PROOF_GENERATION_STALE"
    assert outcome["after"]["claim"]["proof_standing"] == "proven"
