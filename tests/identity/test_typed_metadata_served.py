"""Served typed principal metadata (MEDULLA-IDENTITY-R023.8 to R023.12).

Each case runs against its own authenticated engine on a durable store, because
the proofs restart that engine. A principal writes `Preference`, `ClientMetadata`
and `InteractionNetwork` records through the served node write; the engine
validates them, stamps the owner from the verified principal and the version and
provenance keys, and keeps them across a restart.
"""

from __future__ import annotations

import hashlib
import os
import shutil
import tempfile
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from functools import partial
from pathlib import Path

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    bootstrap_context,
    find_server_binary,
    register_commons_agents,
    request_context,
    spawn_server,
    stop_server,
    strict_server_env,
    wait_for_server,
)

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated.models import (
    AuthMode,
    CreateUserRequest,
    IdentityOpConfigInitialize,
    IdentityOpUserCreate,
    InitializeRequest,
    MethodIdentityParams,
    UserKind,
)
from medulla.generated.security import send_identity

_SERVER_BIN = find_server_binary()
SECRET = "metadata-test-secret"  # sanitizer:ignore - test-only value

OWNER = "usr:alice"
PEER = "usr-peer"
OTHER_MEMBER = "usr:bob"
OTHER_TENANT_MEMBER = "usr:carol"
OTHER_TENANT = "tenant:elsewhere"
DIGEST = "ab" * 32
# Durable rows hold the verified principal's hashed identity, never the raw id.
OWNER_ID = "principal:sha256:" + hashlib.sha256(OWNER.encode()).hexdigest()

pytestmark = [
    pytest.mark.no_engine,  # each case owns its real engine and restarts it
    pytest.mark.skipif(_SERVER_BIN is None, reason="medulla-server not built"),
]


class Engine:
    """One durable engine that can be stopped and started again on its store."""

    def __init__(self, root: str) -> None:
        self.root = root
        self.socket_path = os.path.join(root, "engine.sock")
        self.persist = os.path.join(root, "persist")
        os.makedirs(self.persist, exist_ok=True)
        self.process = None
        self.log = Path(root) / "engine.log"
        self.bootstrapped = False

    def start(self) -> None:
        assert _SERVER_BIN is not None
        env = {
            **os.environ,
            **strict_server_env(
                os.path.join(self.root, "security"),
                auth_secret=SECRET,
                persist_dir=self.persist,
            ),
        }
        env.setdefault("MEDULLA_ENCRYPTION_KEY", "test-medulla-encryption-key")
        if os.path.exists(self.socket_path):
            os.remove(self.socket_path)
        self.process = spawn_server(
            [_SERVER_BIN, "--socket-path", self.socket_path],
            env=env,
            log_path=self.log,
        )
        wait_for_server(
            self.process, self.socket_path, name="metadata", log_path=self.log
        )
        if not self.bootstrapped:
            boot = SyncMedullaClient.connect(
                socket_path=self.socket_path,
                auth_secret=SECRET,
                verified_context=bootstrap_context(),
            )
            try:
                boot.consensus.bootstrap_system_identity(
                    agent_id=TEST_AGENT_ID,
                    signer_id=TEST_AGENT_ID,
                    signer_key=TEST_SIGNER_KEY,
                )
            finally:
                boot.close()
            self.bootstrapped = True

    def stop(self) -> None:
        if self.process is not None:
            stop_server(self.process, name="metadata", log_path=self.log)
            self.process = None

    def restart(self) -> None:
        self.stop()
        self.start()

    def connect(
        self, principal: str, tenant: str = TEST_TENANT, scopes: list[str] | None = None
    ) -> SyncMedullaClient:
        context = request_context(principal=principal, scopes=scopes)
        context["tenant"] = tenant
        return SyncMedullaClient.connect(
            socket_path=self.socket_path, auth_secret=SECRET, verified_context=context
        )


@contextmanager
def engine() -> Iterator[Engine]:
    root = tempfile.mkdtemp(prefix="medulla-meta-")
    served = Engine(root)
    served.start()
    try:
        yield served
    finally:
        served.stop()
        shutil.rmtree(root, ignore_errors=True)


def _register_peer(served: Engine) -> None:
    """Create the peer and the other member in the identity store so both resolve.

    A subject that resolves but is not the writer is refused `ACCESS_DENIED`;
    one that does not resolve is `METADATA_PRINCIPAL_UNKNOWN`.
    """
    # Creating a user is a direct-only identity administration: the System identity
    # acts as itself (no delegation chain).
    context = request_context(agent_id=TEST_AGENT_ID, scopes=["identity:admin"])
    admin = SyncMedullaClient.connect(
        socket_path=served.socket_path, auth_secret=SECRET, verified_context=context
    )
    try:
        import asyncio

        # An uninitialized directory refuses every user write with
        # IDENTITY_NOT_INITIALIZED; `none` mode seeds it without a password.
        init = IdentityOpConfigInitialize(
            family="config",
            op="initialize",
            request=InitializeRequest(mode=AuthMode.NONE),
        )
        init_params = MethodIdentityParams(op=init).model_dump(
            mode="json", exclude_none=True
        )
        asyncio.run_coroutine_threadsafe(
            send_identity(admin._client, init_params), admin._loop
        ).result(timeout=30)
        for username, principal_id in (("peer", PEER), ("bob", OTHER_MEMBER)):
            op = IdentityOpUserCreate(
                family="user",
                op="create",
                request=CreateUserRequest(
                    kind=UserKind.SERVICE, username=username, principal_id=principal_id
                ),
            )
            params = MethodIdentityParams(op=op).model_dump(
                mode="json", exclude_none=True
            )
            asyncio.run_coroutine_threadsafe(
                send_identity(admin._client, params), admin._loop
            ).result(timeout=30)
    finally:
        admin.close()


def _preference(key: str, share: str, **extra) -> dict[str, object]:
    return {
        "type": "Preference",
        "key": key,
        "value": "dark",
        "share": share,
        **extra,
    }


def _client_metadata(**extra) -> dict[str, object]:
    return {
        "type": "ClientMetadata",
        "client_id": "cli:0001",
        "kind": "cli",
        "version": "1.0.0",
        "capabilities": ["read", "write"],
        **extra,
    }


def _network(**extra) -> dict[str, object]:
    return {
        "type": "InteractionNetwork",
        "subject": OWNER,
        "peer": PEER,
        "relation": "collaborates",
        "weight_milli": 750,
        **extra,
    }


def _ids(client: SyncMedullaClient, label: str) -> set[str]:
    return {row["id"] for row in client.query.uql(f"MATCH (:{label})").get("rows", [])}


def _all_ids(client: SyncMedullaClient) -> dict[str, set[str]]:
    labels = ("Preference", "ClientMetadata", "InteractionNetwork")
    return {label: _ids(client, label) for label in labels}


def _refused(call, code: str) -> None:
    with pytest.raises((EngineResponseError, RuntimeError)) as refused:
        call()
    assert code in str(refused.value)


@pytest.mark.spec("MEDULLA-IDENTITY-R023.8")
# spec: MEDULLA-IDENTITY-R023.8
def test_typed_metadata_persists_without_file_authority():
    """A restart keeps all three variants and their revision chain."""
    with engine() as served:
        _register_peer(served)
        owner = served.connect(OWNER)
        try:
            owner.nodes.add("pref-1", _preference("theme", "private"))
            owner.nodes.add(
                "pref-2",
                _preference("theme", "private", supersedes="pref-1", parent_revision=1),
            )
            owner.nodes.add("client-1", _client_metadata())
            owner.nodes.add("net-1", _network())
        finally:
            owner.close()

        served.restart()

        owner = served.connect(OWNER)
        try:
            seen = _all_ids(owner)
            assert seen["Preference"] == {"pref-1", "pref-2"}
            assert seen["ClientMetadata"] == {"client-1"}
            assert seen["InteractionNetwork"] == {"net-1"}
            second = owner.nodes.properties("pref-2")
            assert second["owner"] == OWNER_ID
            assert second["revision"] == 2
            assert second["supersedes"] == "pref-1"
        finally:
            owner.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.9")
# spec: MEDULLA-IDENTITY-R023.9
def test_all_metadata_write_routes_reach_admission():
    """Node writes and statement routes are each admitted or refused by `admit`."""
    with engine() as served:
        owner = served.connect(OWNER)
        try:
            # AddNode: an untyped body is refused by admission.
            _refused(
                lambda: owner.nodes.add("bad-1", {"type": "Preference"}),
                "METADATA_UNTYPED",
            )
            # Statement routes cannot write the label either.
            _refused(
                lambda: owner.query.sql(
                    "INSERT INTO nodes (id, type) VALUES ('bad-2', 'Preference')"
                ),
                "METADATA_UNTYPED",
            )
            # A typed AddNode is admitted and stamped with the verified owner.
            owner.nodes.add(
                "ok-1", _preference("theme", "private", owner="usr:mallory")
            )
            assert owner.nodes.properties("ok-1")["owner"] == OWNER_ID
        finally:
            owner.close()


TYPE = "<http://www.w3.org/1999/02/22-rdf-syntax-ns#type>"
LABELS = ("Preference", "ClientMetadata", "InteractionNetwork")


@pytest.mark.spec("MEDULLA-IDENTITY-R023.17")
# spec: MEDULLA-IDENTITY-R023.17
def test_a_metadata_word_in_a_text_is_content_and_as_a_label_is_refused():
    """A description may use the word; a document can not give a row the label."""
    with engine() as served:
        owner = served.connect(OWNER)
        try:
            owner.nodes.add("row-1", {"type": "Doc"})
            before = _all_ids(owner)
            for label in LABELS:
                iri = f"<https://x.example/o#{label}>"
                escaped = f"<https://x.example/o#\\u{ord(label[0]):04x}{label[1:]}>"
                for syntax, document in (
                    ("turtle", f"<urn:r:1> a {iri} ."),
                    ("turtle", f"<urn:r:1> a {escaped} ."),
                    ("turtle", f'<urn:r:1> <urn:f:node_type> "{label}" .'),
                    ("turtle", f'<urn:r:1> <urn:f:labels> "x", "{label}" .'),
                    ("ntriples", f"<urn:r:1> {TYPE} {iri} .\n"),
                    ("trig", f"{{ <urn:r:1> a {iri} . }}"),
                    ("nquads", f"<urn:r:1> {TYPE} {iri} .\n"),
                ):
                    _refused(
                        partial(owner.rdf.add_triples, **{syntax: document}),
                        "METADATA_UNTYPED",
                    )
            assert _all_ids(owner) == before
            owner.rdf.add_triples(
                turtle="".join(
                    f"<urn:tool:{label}-reader> a <https://x.example/o#Tool> ; "
                    f'<urn:p:description> "Get {label} Data", "{label}" .\n'
                    for label in LABELS
                )
            )
            assert _all_ids(owner) == before
            for label in LABELS:
                stored = owner.nodes.properties(f"<urn:tool:{label}-reader>")
                assert f"Get {label} Data" in str(stored["urn:p:description"])
        finally:
            owner.close()


def _statement(client: SyncMedullaClient, node: str, keys: dict[str, str]) -> object:
    fields = ", ".join(f"n.{key} = '{value}'" for key, value in keys.items())
    return client.query.cypher_write(
        f"MATCH (n:Doc) WHERE n.name = '{node}' SET {fields}"
    )


ESCAPED = {
    "Preference": "Pref\\erence",
    "ClientMetadata": "Client\\Metadata",
    "InteractionNetwork": "Interaction\\Network",
}


def _escaped(create: bool) -> Callable[..., object]:
    """A statement whose text does not show the label, because an escape splits it."""

    def write(client: SyncMedullaClient, node: str, keys: dict[str, str]) -> object:
        label = ESCAPED[keys["type"]]
        spelled = {**keys, "type": label, "node_type": label}
        spelled["owner_tenant"] = TEST_TENANT
        if create:
            body = ", ".join(f"{key}: '{value}'" for key, value in spelled.items())
            return client.query.cypher_write(f"CREATE (n {{id: '{node}-new', {body}}})")
        return _statement(client, node, spelled)

    return write


def _with_a_vector(client: SyncMedullaClient, node: str, keys: dict[str, str]) -> bool:
    """A transaction that also writes a vector is admitted as every other one."""
    txn = client.txn.begin()
    row = {**keys, "owner_tenant": TEST_TENANT, "actor": "somebody"}
    client.txn.add_node(txn, f"{node}-new", row)
    client.txn.add_embedding(txn, f"{node}-new", [1.0, 0.0])
    return client.txn.commit(txn)


def _staged(client: SyncMedullaClient, node: str, keys: dict[str, str]) -> object:
    txn = client.txn.begin()
    client.txn.cas(txn, node, {}, keys)
    return client.txn.commit(txn)


FORMS = {
    "fields": lambda c, node, keys: c.nodes.compare_and_set(node, {}, keys),
    "batch": lambda c, node, keys: c.lifecycle.batch_update(
        [{"op": "upsert_node", "id": node, "properties": keys}]
    ),
    "transaction": _staged,
    "transaction-with-a-vector": _with_a_vector,
    "statement": _statement,
    "escaped-set": _escaped(create=False),
    "escaped-create": _escaped(create=True),
}


@pytest.mark.spec("MEDULLA-IDENTITY-R023.18")
# spec: MEDULLA-IDENTITY-R023.18
def test_no_other_write_makes_a_record_of_somebody_else():
    """A row that names another person as its owner never becomes a record of it."""
    agent = "svc:ordinary"
    with engine() as served:
        register_commons_agents(
            agent, socket_path=served.socket_path, auth_secret=SECRET
        )
        victim = served.connect(OWNER)
        context = request_context(agent_id=agent, roles=["commons-access"])
        writer = SyncMedullaClient.connect(
            socket_path=served.socket_path, auth_secret=SECRET, verified_context=context
        )
        try:
            before = _all_ids(victim)
            for form, write in FORMS.items():
                for label in LABELS:
                    node = f"doc-{form}-{label}"
                    writer.nodes.add(
                        node, {"type": "Doc", "node_type": "Doc", "name": node}
                    )
                    taken = {
                        "type": label,
                        "node_type": label,
                        "owner": OWNER_ID,
                        "actor": OWNER_ID,
                    }
                    with pytest.raises((EngineResponseError, RuntimeError)) as refused:
                        write(writer, node, taken)
                    # A new record without a typed body is refused by the admission, a
                    # stored row that would become one by the rule of its row.
                    untyped = form == "transaction-with-a-vector"
                    code = "METADATA_UNTYPED" if untyped else "ACCESS_DENIED"
                    assert code in str(refused.value), (form, label)
                    assert victim.nodes.properties(f"{node}-new") is None
            assert _all_ids(victim) == before
            # Its own typed record is stored, and its other fields still change.
            writer.nodes.add("own", _preference("theme", "tenant"))
            writer.nodes.compare_and_set("own", {}, {"remark": "seen"})
            assert writer.nodes.properties("own")["remark"] == "seen"
        finally:
            writer.close()
            victim.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.18")
# spec: MEDULLA-IDENTITY-R023.18
def test_a_transaction_writes_only_a_record_of_its_writer():
    """The owner a body names is replaced, before and after a restart."""
    agent = "svc:ordinary"
    names = ("plain", "with-a-vector")
    with engine() as served:
        register_commons_agents(
            agent, socket_path=served.socket_path, auth_secret=SECRET
        )
        context = request_context(agent_id=agent, roles=["commons-access"])
        connect = partial(
            SyncMedullaClient.connect,
            socket_path=served.socket_path,
            auth_secret=SECRET,
            verified_context=context,
        )
        writer = connect()
        try:
            writer.nodes.add("direct", _preference("theme", "private"))
            own = writer.nodes.properties("direct")["owner"]
            assert own != OWNER_ID
            for name in names:
                txn = writer.txn.begin()
                body = _preference("theme", "private", owner=OWNER_ID, actor=OWNER_ID)
                writer.txn.add_node(txn, name, body)
                if name != "plain":
                    writer.txn.add_embedding(txn, name, [1.0, 0.0])
                assert writer.txn.commit(txn)
                assert writer.nodes.properties(name)["owner"] == own, name
        finally:
            writer.close()
        served.restart()
        writer = connect()
        try:
            for name in names:
                stored = writer.nodes.properties(name)
                assert (stored["owner"], stored["actor"]) == (own, own), name
        finally:
            writer.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.10")
# spec: MEDULLA-IDENTITY-R023.10
def test_invalid_metadata_has_no_durable_effect():
    """An independent read shows unchanged state after each refusal."""
    with engine() as served:
        _register_peer(served)
        owner = served.connect(OWNER)
        reader = served.connect(OWNER)
        try:
            owner.nodes.add("seed", _preference("seed", "private"))
            before = _all_ids(reader)
            cases = [
                (
                    lambda: owner.nodes.add("r1", {"type": "Preference"}),
                    "METADATA_UNTYPED",
                ),
                (
                    lambda: owner.nodes.add("r2", _preference("k" * 65, "private")),
                    "METADATA_SCHEMA_INVALID",
                ),
                (
                    lambda: owner.nodes.add("r3", _network(peer="usr:nobody")),
                    "METADATA_PRINCIPAL_UNKNOWN",
                ),
                (
                    lambda: owner.nodes.add("r4", _network(subject=OTHER_MEMBER)),
                    "ACCESS_DENIED",
                ),
            ]
            for call, code in cases:
                _refused(call, code)
                assert _all_ids(reader) == before
        finally:
            owner.close()
            reader.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.11")
# spec: MEDULLA-IDENTITY-R023.11
def test_metadata_import_provenance_survives_restart():
    """A replay after restart creates no second node and keeps the provenance keys."""
    with engine() as served:
        owner = served.connect(OWNER)
        try:
            props = _client_metadata(source_digest=DIGEST, mapping_version="m1")
            owner.nodes.add("imp-1", props)
            stored = owner.nodes.properties("imp-1")
            assert stored["source_digest"] == DIGEST
            assert stored["mapping_version"] == "m1"
            assert stored["actor"] == OWNER_ID
            assert stored["schema_digest"]
            assert stored["parent_revision"] == 0
            # A digest that is not 64 lowercase hex is refused.
            _refused(
                lambda: owner.nodes.add(
                    "imp-2", _client_metadata(source_digest="XYZ", mapping_version="m1")
                ),
                "METADATA_SCHEMA_INVALID",
            )
        finally:
            owner.close()

        served.restart()

        owner = served.connect(OWNER)
        try:
            owner.nodes.add(
                "imp-1", _client_metadata(source_digest=DIGEST, mapping_version="m1")
            )
            assert _ids(owner, "ClientMetadata") == {"imp-1"}
            assert owner.nodes.properties("imp-1")["source_digest"] == DIGEST
        finally:
            owner.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.12")
# spec: MEDULLA-IDENTITY-R023.12
def test_typed_metadata_served_journey():
    """Write three variants, restart, read as the owner and as other principals."""
    with engine() as served:
        _register_peer(served)
        owner = served.connect(OWNER)
        try:
            owner.nodes.add("pref-private", _preference("a", "private"))
            owner.nodes.add("pref-shared", _preference("b", "tenant"))
            owner.nodes.add("client-1", _client_metadata())
            owner.nodes.add("net-1", _network())
            # A denied write and a malformed write leave an independent read unchanged.
            baseline = _all_ids(owner)
            _refused(
                lambda: owner.nodes.add("deny", _network(subject=OTHER_MEMBER)),
                "ACCESS_DENIED",
            )
            _refused(
                lambda: owner.nodes.add("bad", {"type": "ClientMetadata"}),
                "METADATA_UNTYPED",
            )
            assert _all_ids(owner) == baseline
        finally:
            owner.close()

        served.restart()

        owner = served.connect(OWNER)
        member = served.connect(OTHER_MEMBER)
        outsider = served.connect(OTHER_TENANT_MEMBER, tenant=OTHER_TENANT)
        try:
            # The owner sees all three variants.
            seen = _all_ids(owner)
            assert seen["Preference"] == {"pref-private", "pref-shared"}
            assert seen["ClientMetadata"] == {"client-1"}
            assert seen["InteractionNetwork"] == {"net-1"}
            # Another principal of the tenant sees only the tenant-shared preference.
            assert _all_ids(member) == {
                "Preference": {"pref-shared"},
                "ClientMetadata": set(),
                "InteractionNetwork": set(),
            }
            # A principal of another tenant sees none of it: the graph refuses its
            # read outright, or answers with nothing.
            try:
                foreign = _all_ids(outsider)
            except EngineResponseError as refused:
                assert "AUTH_TENANT_MISMATCH" in str(refused)
            else:
                assert all(not ids for ids in foreign.values())
        finally:
            owner.close()
            member.close()
            outsider.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.9")
def test_an_interaction_leaves_a_stored_person_as_it_is():
    """The record names its two people. A stored one keeps every property, also after a restart."""
    node, named = f"principal:{PEER}", f"principal:{OWNER}"
    person = {"type": "Person", "principal_id": PEER, "name": "kept"}
    with engine() as served:
        _register_peer(served)
        owner = served.connect(OWNER)
        try:
            owner.nodes.add(node, {**person, "_shared_scope": "org"})
            before = owner.nodes.properties(node)
            for record in ("net-1", "net-2"):
                owner.nodes.add(record, _network())
            assert owner.nodes.properties(node) == before
        finally:
            owner.close()
        served.restart()
        owner = served.connect(OWNER)
        try:
            assert owner.nodes.properties(node) == before
            assert owner.nodes.properties(named)["principal_id"] == OWNER
            related = owner.edges.properties(named, node)
            assert {edge["record"] for edge in related} == {"net-1", "net-2"}
        finally:
            owner.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.18")
def test_a_transaction_shows_the_edge_of_an_interaction_at_once():
    """Its own connection, one opened before the commit and one after a restart see one edge."""
    ends = f"principal:{OWNER}", f"principal:{PEER}"

    def records(client: SyncMedullaClient) -> list[str]:
        return [edge["record"] for edge in client.edges.properties(*ends) or []]

    with engine() as served:
        _register_peer(served)
        owner, second = served.connect(OWNER), served.connect(OWNER)
        try:
            assert records(second) == []
            txn = owner.txn.begin()
            owner.txn.add_node(txn, "net-1", _network())
            assert records(second) == []
            assert owner.txn.commit(txn) is True
            assert records(second) == ["net-1"]
            assert records(owner) == ["net-1"]
        finally:
            owner.close()
            second.close()
        served.restart()
        owner = served.connect(OWNER)
        try:
            assert records(owner) == ["net-1"]
        finally:
            owner.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R023.3")
def test_a_feed_keeps_the_interactions_of_another_principal():
    """The edge between the two people repeats the record, so a feed tells neither."""
    with engine() as served:
        _register_peer(served)
        owner, member = served.connect(OWNER), served.connect(OTHER_MEMBER)
        try:
            owner.nodes.add("open", {"type": "Note", "_shared_scope": "org"})
            *_, head, _epoch = owner.streaming.cdc_read_with_watermark("__commons__", 0)
            owner.nodes.add("net-1", _network())
            owner.nodes.add("open-2", {"type": "Note", "_shared_scope": "org"})
            told = str(member.streaming.cdc_read("__commons__", head))
            assert "open-2" in told, "the feed told nothing at all"
            assert "collaborates" not in told and "net-1" not in told
            seen = str(owner.streaming.cdc_read("__commons__", head))
            assert "collaborates" in seen and "weight_milli" in seen
        finally:
            owner.close()
            member.close()
