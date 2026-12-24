"""MEDULLA-DECISION-ENGINE-R617.9 served participant writes: a participant is
put, joins a session that a served ingest created, and is scoped and observed,
all over the wire through the ``participant`` client method.

An equal replay changes nothing, an update changes the name and ``acts_as``
only, the kind never changes, a session with no thread is unknown, and another
graph never sees the participant.
"""

from __future__ import annotations

import hashlib
import os
import sys
import uuid
from pathlib import Path

import msgpack
import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from conftest import (
    TEST_AGENT_ID,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)
from ingest.test_source_batch_kind_served import _transcript_batch
from ingest.test_source_stream_versions_served import (
    _close,
    _connector,
    _declaration,
    _ingest_client,
    _submit,
    connect,
    import_entries,
)
from packs.test_domain_pack_run_served import _input, _integrity, _manifest

from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient

SESSION = "session-1"


async def _refusal(call) -> str:
    try:
        await call
    except Exception as error:  # the typed refusal carries the code
        return str(error)
    raise AssertionError("the call was expected to be refused")


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R617.9")
@pytest.mark.asyncio
async def test_participant_put_and_member_round_trip() -> None:
    connector = _connector()
    concept = f"concept-{uuid.uuid4().hex[:8]}"
    client, graph = await _ingest_client(connector)
    other_connector = _connector()
    other, other_graph = await _ingest_client(other_connector)
    participants = dc.DecisionClient(client=client, graph=graph)
    foreign = dc.DecisionClient(client=other, graph=other_graph)
    try:
        wire = dc.participant_wire(
            participant_id="ada-1",
            workspace=connector,
            kind="person",
            display_name="Ada",
            represents="urn:person:ada",
            acts_as=[TEST_AGENT_ID],
        )
        created = await participants.participant(dc.put_participant_op(wire))
        replay = await participants.participant(dc.put_participant_op(wire))
        assert replay == created

        renamed = await participants.participant(
            dc.put_participant_op({**wire, "display_name": "Ada L."})
        )
        assert renamed["display_name"] == "Ada L."
        assert renamed["kind"] == "person"

        kind_change = await _refusal(
            participants.participant(dc.put_participant_op({**wire, "kind": "agent"}))
        )
        assert "PARTICIPANT_KIND_INVALID" in kind_change

        # No thread has that session yet.
        unknown = await _refusal(
            participants.participant(dc.add_member_op(SESSION, "ada-1"))
        )
        assert "MEMBERSHIP_SESSION_UNKNOWN" in unknown

        await client.nodes.add(concept, {"type": "Concept"})
        receipt = await _submit(
            client, _transcript_batch(connector, 1, None, concept, "claude"), "members"
        )
        assert receipt.committed_graph_version > 0
        member = await participants.participant(dc.add_member_op(SESSION, "ada-1"))
        again = await participants.participant(dc.add_member_op(SESSION, "ada-1"))
        assert member["session_id"] == SESSION and member["participant_id"] == "ada-1"
        assert again["participant_id"] == member["participant_id"]

        scope = await participants.participant(
            dc.put_scope_op(
                scope_id="scope-1",
                name="work",
                owner_principal=TEST_AGENT_ID,
                session_ids=[SESSION],
            )
        )
        assert scope["session_ids"] == [SESSION]
        observed = await participants.participant(
            dc.set_observation_op(SESSION, "ada-1", observe_others=True)
        )
        assert observed["observe_others"] is True

        # Another graph sees neither the participant nor the session.
        hidden = await _refusal(foreign.participant(dc.add_member_op(SESSION, "ada-1")))
        assert "MEMBERSHIP_SESSION_UNKNOWN" in hidden
    finally:
        await _close(other, other_graph)
        await _close(client, graph)


def _turn(name: str, session: str, speaker: str | None = None) -> dict:
    record: dict = {
        "memory_id": name,
        "tenant": TEST_TENANT,
        "kind": "fact",
        "tier": "episodic",
        "text": f"note of {name}",
        "session_id": session,
        "timestamp_ms": 1_000,
        "importance": 1.0,
        "token_estimate": 10,
    }
    if speaker is not None:
        record["speaker"] = speaker
    return record


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R651.9")
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R155.7")
@pytest.mark.asyncio
async def test_memory_scope_narrows_recall() -> None:
    """A recall that names a memory scope only returns records of the scope's sessions,
    never a session the caller cannot see, and reports the scope and its session
    count."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    decision = dc.DecisionClient(client=client, graph=graph)
    prefix = uuid.uuid4().hex[:8]
    try:
        sessions = {"a": f"s-{prefix}-a", "b": f"s-{prefix}-b", "c": f"s-{prefix}-c"}
        for key, session in sessions.items():
            await decision.memory_remember(
                _turn(f"{prefix}-{key}", session), [1.0, 0.0]
            )
        request = {
            "query_embedding": [1.0, 0.0],
            "budget": 10_000,
            "keywords": ["note"],
        }

        everything = await decision.memory_recall(request)
        assert {hit["record"]["memory_id"] for hit in everything["hits"]} >= {
            f"{prefix}-a",
            f"{prefix}-b",
            f"{prefix}-c",
        }

        # The scope names two visible sessions and one the caller has no record in.
        await decision.participant(
            dc.put_scope_op(
                scope_id=f"scope-{prefix}",
                name="work",
                owner_principal=TEST_AGENT_ID,
                session_ids=[sessions["a"], sessions["c"], f"s-{prefix}-missing"],
            )
        )
        narrowed = await decision.memory_recall(
            {**request, "memory_scope": {"scope_id": f"scope-{prefix}"}}
        )
        held = {hit["record"]["memory_id"] for hit in narrowed["hits"]}
        assert held == {f"{prefix}-a", f"{prefix}-c"}
        assert narrowed["memory_scope"] == f"scope-{prefix}"
        assert narrowed["scope_session_count"] == 2

        # A scope that does not exist is refused, and refuses before anything is read.
        missing = await _refusal(
            decision.memory_recall({**request, "memory_scope": {"scope_id": "absent"}})
        )
        assert "SCOPE_NOT_FOUND" in missing
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R617.8")
@pytest.mark.asyncio
async def test_membership_batch_replays_under_the_thread_key() -> None:
    """The ingest writes a thread's memberships and the thread under one key; a
    replay of the same batch under that key is accepted by the replay ledger and commits
    nothing new."""
    connector = _connector()
    concept = f"concept-{uuid.uuid4().hex[:8]}"
    client, graph = await _ingest_client(connector)
    participants = dc.DecisionClient(client=client, graph=graph)
    try:
        wire = dc.participant_wire(
            participant_id="ada-1",
            workspace=connector,
            kind="person",
            display_name="Ada",
            represents="urn:person:ada",
            acts_as=[TEST_AGENT_ID],
        )
        await participants.participant(dc.put_participant_op(wire))
        await client.nodes.add(concept, {"type": "Concept"})
        batch = _transcript_batch(connector, 1, None, concept, "claude")
        for item in batch["extension"]["transcripts"]:
            if "message" in item:
                item["message"]["speaker"] = "ada-1"

        key = f"membership-replay:{uuid.uuid4().hex}"
        first = await client._send(
            "SourceIngest", {"request": batch}, idempotency_key=key
        )
        second = await client._send(
            "SourceIngest", {"request": batch}, idempotency_key=key
        )
        assert first["outcome"] == "accepted" and second["outcome"] == "accepted"
        assert (
            second["receipt"]["committed_graph_version"]
            == first["receipt"]["committed_graph_version"]
        )
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R655.6")
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R655.4")
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R655.3")
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R655.2")
@pytest.mark.asyncio
async def test_ask_card_and_status_journey() -> None:
    """Two participants in one session; turns queue a derive job; a worker
    proposes a claim with turn evidence; the claim moves, so the card is stored;
    then the participant is asked
    about, the card read back and the backlog read."""
    connector = _connector()
    concept = f"concept-{uuid.uuid4().hex[:8]}"
    client, graph = await _ingest_client(connector)
    participants = dc.DecisionClient(client=client, graph=graph)
    ada = {"participant": "ada-1"}
    try:
        for slug in ("ada-1", "bo-2"):
            await participants.participant(
                dc.put_participant_op(
                    dc.participant_wire(
                        participant_id=slug,
                        workspace=connector,
                        kind="person",
                        display_name=slug,
                        represents=f"urn:person:{slug}",
                        acts_as=[TEST_AGENT_ID],
                    )
                )
            )
        await client.nodes.add(concept, {"type": "Concept"})
        await _submit(
            client, _transcript_batch(connector, 1, None, concept, "claude"), "journey"
        )
        for slug in ("ada-1", "bo-2"):
            await participants.participant(dc.add_member_op(SESSION, slug))

        # Turns of the session queue derive jobs the status reports. The
        # transcript ingest above already wrote the thread's message vectors
        # through the server embedder (R617.3 remember_thread), which fixes
        # the graph's vector index at the embedder's width; a turn recalled by
        # keyword only (empty embedding) stores beside them without mixing a
        # second space into the one index, and no assertion in this journey
        # reads a vector.
        for n, speaker in enumerate(("ada-1", "bo-2", "ada-1")):
            await participants.memory_remember(
                _turn(f"journey-turn-{n}", SESSION, speaker)
            )
        status = await participants.participant_read(dc.status_op())
        waiting = [row for row in status if row["subject"] == "ada-1"]
        assert waiting and all(row["session_id"] == SESSION for row in waiting)
        assert sum(row["pending"] for row in waiting) >= 1

        # The worker proposes a conclusion with its turn evidence; the claim then moves.
        claim_id = f"claim-{uuid.uuid4().hex[:8]}"
        await participants.claims(
            dc.claim_propose_op(
                claim_id, subject="ada-1", observer=ada, statement="Prefers green tea"
            )
        )
        for index, channel in enumerate(
            ("outcome", "optimization", "health", "process", "mined")
        ):
            await participants.claims(
                dc.claim_evidence_op(
                    f"{claim_id}:e{index}",
                    claim_id,
                    channel,
                    supports=True,
                    weight_ppm=1_000_000,
                    source_digest="turn:journey-turn-0"
                    if channel == "mined"
                    else f"sha256:{index:064x}",
                    session_id=SESSION,
                )
            )
        await participants.claims(dc.claim_advance_op(claim_id, "supported"))

        answer = await participants.participant_read(
            dc.ask_op("ada-1", "what tea does she prefer", observer=ada)
        )
        assert answer["text"] == "Prefers green tea."
        assert answer["citations"][0]["claim_id"] == claim_id
        assert answer["citations"][0]["turn_ids"] == ["journey-turn-0"]
        unrelated = await participants.participant_read(
            dc.ask_op("ada-1", "where was she born", observer=ada)
        )
        assert unrelated["abstained"] is not None and unrelated["text"] == ""

        card = await participants.participant_read(dc.card_op("ada-1", observer=ada))
        assert [claim["text"] for claim in card["claims"]] == ["Prefers green tea"]
        assert card["digest"].startswith("sha256:")

        # No claim, no card; the refusal is the same non-disclosing envelope.
        absent = await _refusal(
            participants.participant_read(
                dc.card_op("bo-2", observer={"participant": "bo-2"})
            )
        )
        assert "CARD_ABSENT" in absent
    finally:
        await _close(client, graph)


def _payload_ref(
    tenant: str, session: str, subject: str, observer: str = "system"
) -> str:
    """The graph node id of a derive key's payload: the length-framed SHA-256
    of the key (scope, session, subject, observer, empty first turn), keyed by the
    carrier scope of the verified tenant, as the engine builds it
    (MEDULLA-DECISION-ENGINE-R154.1)."""
    scope = hashlib.sha256(b"carrier-tenant\0verified\0" + tenant.encode()).hexdigest()
    digest = hashlib.sha256()
    for part in ("", session, subject, observer, ""):
        raw = part.encode()
        digest.update(len(raw).to_bytes(8, "big"))
        digest.update(raw)
    return f"derive_payload:carrier-tenant:{scope}:{digest.hexdigest()}"


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R651.12")
@pytest.mark.asyncio
async def test_turns_become_perspective_claims() -> None:
    """An external worker reads a queued derive task's input, proposes claims
    with turn evidence over the wire and completes the range: the checkpoint
    advances once, a repeat changes nothing and a count above the knob is
    refused."""
    connector = _connector()
    concept = f"concept-{uuid.uuid4().hex[:8]}"
    client, graph = await _ingest_client(connector)
    participants = dc.DecisionClient(client=client, graph=graph)
    session = f"s-{uuid.uuid4().hex[:8]}"
    try:
        for slug in ("ada-1", "bo-2"):
            await participants.participant(
                dc.put_participant_op(
                    dc.participant_wire(
                        participant_id=slug,
                        workspace=connector,
                        kind="person",
                        display_name=slug,
                        represents=f"urn:person:{slug}",
                        acts_as=[TEST_AGENT_ID],
                    )
                )
            )
        await client.nodes.add(concept, {"type": "Concept"})
        await _submit(
            client, _transcript_batch(connector, 1, None, concept, "claude"), "derive"
        )
        # Keyword-only turns: the transcript ingest's remembered messages
        # fixed the graph's vector index at the server embedder's width
        # (R617.3), so these records store without a vector of their own.
        for n, speaker in enumerate(("ada-1", "bo-2", "ada-1")):
            record = _turn(f"{session}-t{n}", session, speaker)
            record["timestamp_ms"] = 1_000 + n
            await participants.memory_remember(record)

        ref = _payload_ref(TEST_TENANT, session, "ada-1")
        task = await participants.participant_read(dc.derive_input_op(ref))
        assert task["subject"] == "ada-1" and task["observer"] == "system"
        assert [turn["turn_id"] for turn in task["turns"]] == [
            f"{session}-t0",
            f"{session}-t2",
        ]
        assert 1 <= task["max_conclusions"]

        claim_id = dc.conclusion_claim_id(task["claim_prefix"], "Prefers green tea")
        # No claim exists yet, so a worker that reports one is refused: the
        # claim store is the authority on the count.
        early = await _refusal(
            participants.participant(dc.complete_derivation_op(ref, 1))
        )
        assert "DERIVATION_COUNT_MISMATCH" in early
        await participants.claims(
            dc.claim_propose_op(
                claim_id,
                subject="ada-1",
                observer="system",
                statement="Prefers green tea",
            )
        )
        for turn in task["turns"]:
            await participants.claims(
                dc.claim_evidence_op(
                    f"{claim_id}:{turn['turn_id']}",
                    claim_id,
                    "mined",
                    supports=True,
                    weight_ppm=200_000,
                    source_digest=f"turn:{turn['turn_id']}",
                    session_id=session,
                )
            )

        done = await participants.participant(dc.complete_derivation_op(ref, 1))
        assert done["claims_written"] == 1
        assert done["last_turn_id"] == f"{session}-t2"
        again = await participants.participant(dc.complete_derivation_op(ref, 1))
        assert again == done
        # A report that differs from the stored count is refused.
        wrong = await _refusal(
            participants.participant(dc.complete_derivation_op(ref, 2))
        )
        assert "DERIVATION_COUNT_MISMATCH" in wrong
        too_many = await _refusal(
            participants.participant(dc.complete_derivation_op(ref, 10_000))
        )
        assert "DERIVE_CONCLUSION_LIMIT" in too_many
        unknown = await _refusal(
            participants.participant_read(dc.derive_input_op("derive_payload:x:y"))
        )
        assert "DERIVE_PAYLOAD_NOT_FOUND" in unknown
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R073.7")
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R073.6")
@pytest.mark.asyncio
async def test_events_pull_and_ack() -> None:
    """A claim transition writes one `memory.claim.changed` event to the graph
    outbox after it commits; a service consumer leases it with `Pull` and
    advances its cursor with `Ack`; another consumer name sees its own cursor,
    and a topic outside the three is refused."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    participants = dc.DecisionClient(client=client, graph=graph)
    target = {"target": "graph", "graph": graph}
    topic = "memory.claim.changed"
    # A claim without a session is shared by the tenant, so no other test may ask for
    # it.
    subject = f"ada-{uuid.uuid4().hex[:8]}"
    try:
        await participants.participant(
            dc.put_participant_op(
                dc.participant_wire(
                    participant_id=subject,
                    workspace=connector,
                    kind="person",
                    display_name="Ada",
                    represents="urn:person:ada",
                    acts_as=[TEST_AGENT_ID],
                )
            )
        )

        async def pull(consumer: str, topics: list[str]) -> dict:
            result = await client._send(
                "MutationOutbox",
                {
                    "op": {
                        "op": "pull",
                        "target": target,
                        "consumer": consumer,
                        "topics": topics,
                        "limit": 10,
                    }
                },
                graph,
            )
            return dict(result)

        # The first pull subscribes the consumer; nothing has happened yet.
        assert (await pull("memory-webhooks", [topic]))["leases"] == []

        claim_id = f"claim-{uuid.uuid4().hex[:8]}"
        await participants.claims(
            dc.claim_propose_op(
                claim_id, subject=subject, observer="system", statement="Prefers tea"
            )
        )
        for index, channel in enumerate(
            ("outcome", "optimization", "health", "process", "mined")
        ):
            await participants.claims(
                dc.claim_evidence_op(
                    f"{claim_id}:e{index}",
                    claim_id,
                    channel,
                    supports=True,
                    weight_ppm=1_000_000,
                    source_digest=f"sha256:{index:064x}",
                )
            )
        await participants.claims(dc.claim_advance_op(claim_id, "supported"))

        pulled = await pull("memory-webhooks", [topic])
        assert len(pulled["leases"]) == 1
        lease = pulled["leases"][0]
        assert lease["record"]["intent"]["topic"] == topic
        assert lease["record"]["intent"]["key"] == subject
        acked = await client._send(
            "MutationOutbox",
            {
                "op": {
                    "op": "ack",
                    "target": target,
                    "consumer": "memory-webhooks",
                    "lease": lease,
                }
            },
            graph,
        )
        assert dict(acked)["consumer"] == "memory-webhooks"
        assert (await pull("memory-webhooks", [topic]))["leases"] == []

        # Another consumer name keeps its own cursor, untouched by the ack above.
        other = await pull("other-hooks", [topic])
        assert "leases" in other

        refused = await _refusal(pull("memory-webhooks", ["engine.projection.rebuild"]))
        assert "ACCESS_DENIED" in refused
    finally:
        await _close(client, graph)


class _Account:
    """One ordinary account of the tenant on one graph."""

    def __init__(self, client: MedullaClient, graph: str, name: str) -> None:
        self.client = client
        self.name = name
        self.api = dc.DecisionClient(client=client, graph=graph)

    @classmethod
    async def connect(cls, graph: str, name: str) -> _Account:
        client = await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(
                agent_id=name, roles=[f"graph-access:{graph}"]
            ),
            graph_name=graph,
        )
        return cls(client, graph, name)

    async def put(
        self, slug: str, workspace: str, name: str = "", also: tuple[str, ...] = ()
    ) -> dict:
        wire = dc.participant_wire(
            participant_id=slug,
            workspace=workspace,
            kind="person",
            display_name=name or slug,
            represents=f"urn:person:{slug}",
            acts_as=[self.name, *also],
        )
        return await self.api.participant(dc.put_participant_op(wire))

    async def join(self, session: str, slug: str) -> dict:
        return await self.api.participant(dc.add_member_op(session, slug))

    async def reads(self, claim_id: str, slug: str) -> str:
        op = dc.claim_get_op(claim_id=claim_id, as_observer={"participant": slug})
        try:
            return (await self.api.claims(op))["claim"]["perspective"]["statement"]
        except EngineResponseError:
            return ""


@pytest.mark.spec("MEDULLA-IDENTITY-R760.18")
@pytest.mark.asyncio
async def test_a_restored_graph_keeps_its_members() -> None:
    """A member of a conversation is one in the restored graph, and nobody else is."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    other, restored = await _ingest_client(_connector())
    member, stranger = f"svc:member-{restored}", f"svc:stranger-{restored}"
    register_commons_agents(member, stranger, graph=restored)
    accounts = [await _Account.connect(restored, who) for who in (member, stranger)]
    try:
        api = dc.DecisionClient(client=client, graph=graph)
        wire = dc.participant_wire(
            participant_id="ada-1",
            workspace=connector,
            kind="person",
            display_name="Ada",
            represents="urn:person:ada",
            acts_as=[member],
        )
        await api.participant(dc.put_participant_op(wire))
        concept = f"concept-{uuid.uuid4().hex[:8]}"
        await client.nodes.add(concept, {"type": "Concept"})
        batch = _transcript_batch(connector, 1, None, concept, "claude")
        await _submit(client, batch, "restored")
        await api.participant(dc.add_member_op(SESSION, "ada-1"))

        await other.lifecycle.from_msgpack(await client.lifecycle.to_msgpack())
        for account, slug in zip(accounts, ("bo-1", "bo-2"), strict=True):
            await account.put(slug, connector)
        joined = await accounts[0].join(SESSION, "bo-1")
        assert joined["participant_id"] == "bo-1"
        refused = await _refusal(accounts[1].join(SESSION, "bo-2"))
        assert "MEMBERSHIP_SESSION_UNKNOWN" in refused
    finally:
        for account in accounts:
            await account.client.close()
        await _close(other, restored)
        await _close(client, graph)


def _thread_pack(connector: str) -> dict:
    """The run of a domain pack whose one row would be a thread of the session."""
    names = ("session_id", "connector")
    manifest = {
        **_manifest("transcript-thread"),
        "classes": [{"name": "Transcript", "properties": [*names], "relations": []}],
        "mappings": [
            {
                "source_kind": "column",
                "selector": name,
                "target_class": "Transcript",
                "target_property_or_relation": name,
            }
            for name in names
        ],
    }
    manifest["integrity_sha256"] = _integrity({**manifest, "integrity_sha256": ""})
    pack = _input(manifest)
    pack["rows"][0]["fields"] = {"session_id": SESSION, "connector": connector}
    return {"op": "run", "input": pack}


@pytest.mark.spec("MEDULLA-IDENTITY-R760.18")
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R617.10")
@pytest.mark.asyncio
async def test_a_stranger_who_knows_the_session_id_becomes_no_member() -> None:
    """The importer joins its conversation and reads its conclusions; a stranger
    with the session id joins neither by the operation nor by rows it writes."""
    connector, elsewhere = _connector(), _connector()
    client, graph = await _ingest_client(connector)
    admin = await connect()
    try:
        await import_entries(admin, elsewhere, [_declaration(elsewhere)])
    finally:
        await admin.close()
    importer, stranger = f"svc:in-{graph}", f"svc:out-{graph}"
    register_commons_agents(importer, stranger, graph=graph)
    first = await _Account.connect(graph, importer)
    second = await _Account.connect(graph, stranger)
    claim_id = f"claim-{uuid.uuid4().hex[:8]}"
    statement = "Prefers green tea"
    try:
        concept = f"concept-{uuid.uuid4().hex[:8]}"
        await first.client.nodes.add(concept, {"type": "Concept"})
        # The stranger registers two speakers of the connector before an import names
        # them, one also for the importer and the administrator, and updates it.
        await second.put("early-1", connector)
        both = (importer, TEST_AGENT_ID)
        await second.put("early-2", connector, also=both)
        await second.put("early-2", connector, "Early", also=both)
        await first.put("ada-1", connector)

        def speaking(page: int, *speakers: str) -> dict:
            previous = None if page == 1 else page - 1
            batch = _transcript_batch(connector, page, previous, concept, "claude")
            thread, *entries = batch["extension"]["transcripts"]
            for entry, speaker in zip(entries, speakers, strict=True):
                message = entry["message"]
                message["speaker"] = speaker
                # A message that is remembered keeps its speaker, so each page has its
                # own.
                if page > 1:
                    later = page * 100_000
                    message["message_id"] += f"-{page}"
                    message["event_time_ms"] += later
                    message["storage_time_ms"] += later
            thread["thread"]["thread"]["message_ids"] = [
                entry["message"]["message_id"] for entry in entries
            ]
            return batch

        async def joined() -> set[str]:
            prefix = f"urn:medulla:participant:{connector}:"
            targets = {target for _, target, _ in await client.edges.list()}
            return {t.removeprefix(prefix) for t in targets if t.startswith(prefix)}

        # Neither the import of the account nor one of the administrator adds them.
        await _submit(first.client, speaking(1, "early-1", "ada-1"), "membership")
        assert await joined() == {"ada-1"}
        await _submit(first.client, speaking(2, "early-2", "ada-1"), "membership")
        assert await joined() == {"ada-1"}
        for page, speaker in ((3, "early-1"), (4, "early-2")):
            await _submit(client, speaking(page, speaker, "ada-1"), "administrator")
            assert await joined() == {"ada-1"}
        await first.put("ada-2", connector)
        assert (await first.join(SESSION, "ada-2"))["participant_id"] == "ada-2"
        renamed = await first.put("ada-1", connector, "Ada")
        assert renamed["display_name"] == "Ada"

        await first.api.claims(
            dc.claim_propose_op(
                claim_id, subject="ada-1", observer="system", statement=statement
            )
        )
        await first.api.claims(
            dc.claim_evidence_op(
                f"{claim_id}:e0",
                claim_id,
                "mined",
                supports=True,
                weight_ppm=1_000_000,
                source_digest="turn:m1",
                session_id=SESSION,
            )
        )
        assert await first.reads(claim_id, "ada-1") == statement

        # The operation answers like for a session that does not exist.
        await second.put("bo-1", connector)
        refused = await _refusal(second.join(SESSION, "bo-1"))
        unknown = await _refusal(second.join("no-such", "bo-1"))
        assert "MEMBERSHIP_SESSION_UNKNOWN" in unknown
        assert refused == unknown.replace("no-such", SESSION)

        # Nor do a thread, a participant and an edge the stranger writes itself.
        stored = dict(await client.nodes.list())
        own = next(row for name, row in stored.items() if name.endswith(":bo-1"))
        planted = {
            "type": "Participant",
            "tenant_scope": own["tenant_scope"],
            "json": own["json"].replace("bo-1", "bo-2").replace(connector, elsewhere),
        }
        thread = f"transcript-thread:{uuid.uuid4().hex}"
        iri = f"urn:medulla:participant:{elsewhere}:bo-2"
        opened = {
            "type": "Transcript",
            "connector": elsewhere,
            "session_id": SESSION,
            "tenant": own["tenant"],
        }
        await second.put("bo-3", elsewhere)
        mine = f"urn:medulla:participant:{elsewhere}:bo-3"
        values = ", ".join(f"{key}: '{value}'" for key, value in opened.items())
        for way in (
            second.client.nodes.add(thread, opened),
            second.client.nodes.add(iri, {**planted, "_engine_record": True}),
            second.client.nodes.create_if_absent(thread, opened),
            second.client.nodes.batch(
                [{"op": "CreateNodeIfAbsent", "node_id": thread, "properties": opened}]
            ),
            second.client._send(
                "StartTrajectory",
                {"props_msgpack": msgpack.packb({**opened, "id": thread})},
                graph,
            ),
            second.client.query.cypher_write(
                f"CREATE (n:Transcript {{id: '{thread}', {values}}})"
            ),
            second.client._send(
                "DomainPack", {"op": _thread_pack(connector=elsewhere)}, graph
            ),
        ):
            await _refusal(way)
        for member in (iri, mine):
            await _refusal(
                second.client.edges.add(
                    thread, member, {"relationship": "hasParticipant"}
                )
            )
        rows = dict(await client.nodes.list())
        assert not [
            name
            for name, row in rows.items()
            if row.get("type") == "Transcript" and row.get("connector") == elsewhere
        ]
        assert "MEMBERSHIP" in await _refusal(second.join(SESSION, "bo-3"))

        # Nor does an import of its own with the same session id. It keeps its own
        # thread, the speaker is no member, and the first conversation is unchanged.
        theirs = _transcript_batch(elsewhere, 1, None, concept, "claude")
        theirs["extension"]["transcripts"][0]["thread"]["thread"]["message_ids"] = [
            "o1",
            "o2",
        ]
        for entry, message in zip(
            theirs["extension"]["transcripts"][1:], ("o1", "o2"), strict=True
        ):
            entry["message"]["message_id"] = message
            entry["message"]["speaker"] = "bo-3"
        await _submit(second.client, theirs, "same-session")
        threads = [
            row
            for _, row in await client.nodes.list()
            if row.get("type") == "Transcript" and "_owner_id" not in row
        ]
        assert sorted(row["connector"] for row in threads) == sorted(
            (connector, elsewhere)
        )
        for slug in ("early-1", "early-2", "bo-1", "bo-2", "bo-3"):
            assert await second.reads(claim_id, slug) == "", slug
        answer = await second.api.participant_read(
            dc.ask_op("ada-1", "what tea does she prefer")
        )
        assert answer["text"] == ""
        assert await first.reads(claim_id, "ada-1") == statement
    finally:
        await first.client.close()
        await second.client.close()
        await _close(client, graph)
