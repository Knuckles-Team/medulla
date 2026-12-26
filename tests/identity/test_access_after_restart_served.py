"""Access to a tenant graph across an engine restart (MEDULLA-IDENTITY-R765.8).

People sign in through an identity provider whose rule gives the tenant role, as a
gateway sets it up. The engine stops, cleanly or by a kill, and starts on the same data
directory: every stored fact the access decision reads and every answer it gives are the
same as before.
"""

import asyncio
import base64
import contextlib
import hmac
import json
import os
import re
import secrets
import struct
import subprocess
import time
import uuid
from collections.abc import Iterator
from pathlib import Path

import pytest

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient
from medulla.tenancy import tenant_graph_name

try:
    from conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        TEST_TENANT,
        bootstrap_context,
        find_server_binary,
        spawn_server,
        stop_server,
        strict_server_env,
        tenant_request_context,
        wait_for_server,
    )
    from test_native_no_auth_served import clean_env, server
except ModuleNotFoundError:  # package-root import
    from tests.conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        TEST_TENANT,
        bootstrap_context,
        find_server_binary,
        spawn_server,
        stop_server,
        strict_server_env,
        tenant_request_context,
        wait_for_server,
    )
    from tests.test_native_no_auth_served import clean_env, server

AUTH_SECRET = "test-medulla-secret"
ENCRYPTION_KEY = "test-medulla-encryption-key"
ADMIN_PASSWORD = "restart-warden-passphrase-01"
GRAPH = tenant_graph_name(TEST_TENANT, "__commons__")
LOCAL_GRAPH = "tenant__local"
IDP = "people"
BROKER = "svc:restart-broker"
ISSUER = "https://people.example"
TENANT_ROLE = f"tenant:{TEST_TENANT}"
SETUP_SCOPES = ["identity:admin", "identity:authenticate", "identity:read"]

pytestmark = pytest.mark.no_engine


@contextlib.contextmanager
def _engine(
    root: Path, stop: str = "terminate", tenant: str = TEST_TENANT
) -> Iterator[str]:
    """One engine on `root`; leaving the block stops it with SIGTERM or with SIGKILL."""
    binary = find_server_binary()
    assert binary, "supply a prebuilt full MEDULLA_TEST_BINARY"
    socket_path = str(root / "engine.sock")
    log_path = root / "engine.log"
    persist_dir = root / "persist"
    persist_dir.mkdir(parents=True, exist_ok=True)
    env = strict_server_env(
        str(root / "security"), auth_secret=AUTH_SECRET, persist_dir=str(persist_dir)
    )
    env["MEDULLA_ENCRYPTION_KEY"] = ENCRYPTION_KEY
    env["MEDULLA_TENANT"] = tenant
    env["MEDULLA_BACKUP_ROOT"] = str(root / "backups")
    with contextlib.suppress(FileNotFoundError):
        os.remove(socket_path)
    process = spawn_server(
        [binary, "--socket-path", socket_path],
        env={**os.environ, **env},
        log_path=log_path,
    )
    try:
        wait_for_server(process, socket_path, name="access engine", log_path=log_path)
        yield socket_path
        if stop == "kill":
            process.kill()
            process.wait()
    finally:
        stop_server(process, name="access engine", log_path=log_path)


@contextlib.contextmanager
def _client(
    socket_path: str,
    principal: str = TEST_AGENT_ID,
    *,
    tenant: str = TEST_TENANT,
    graph: str = GRAPH,
    **context: object,
) -> Iterator[SyncMedullaClient]:
    client = SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=AUTH_SECRET,
        verified_context=tenant_request_context(tenant, agent_id=principal, **context),
        graph_name=graph,
    )
    try:
        yield client
    finally:
        client.close()


def _wait_for_a_sealed_window(socket_path: str) -> None:
    """After a kill the engine names the second from which it takes a signed request."""
    while True:
        try:
            with _client(socket_path) as system:
                system.consensus.get_identity(TEST_AGENT_ID)
            return
        except EngineResponseError as error:
            named = re.search(r"at or after second (\d+)", str(error))
            if named is None:
                raise
            time.sleep(max(0.0, int(named[1]) - time.time()) + 0.05)


def _identity(client: SyncMedullaClient, family: str, op: str, request=None) -> dict:
    body = {"family": family, "op": op}
    if request is not None:
        body["request"] = request
    reply = client._send(
        "Identity", {"op": body}, None, idempotency_key=uuid.uuid4().hex
    )
    assert isinstance(reply, dict), reply
    return reply


def _bootstrap(socket_path: str) -> None:
    with SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=AUTH_SECRET,
        verified_context=bootstrap_context(),
    ) as client:
        client.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )


def _rule(claim: str, value: str, role: str) -> dict:
    return {
        "rule_id": f"rule-{claim}",
        "claim_path": claim,
        "match_kind": "equals",
        "value": value,
        "target": f"role:{role}",
        "privileged": False,
    }


def _install(admin: SyncMedullaClient) -> None:
    """The identity store of a gateway: a provider whose rules give the roles."""
    _identity(
        admin,
        "config",
        "initialize",
        {
            "mode": "local",
            "admin_username": "admin",
            "admin_password": ADMIN_PASSWORD,
        },
    )
    for role, request in (
        ("person", {"scopes": []}),
        ("restart-broker", {"scopes": ["identity:authenticate"]}),
        (
            "graph-reader",
            {
                "graph_grants": [
                    {"resource": {"Graph": GRAPH}, "action": "Read", "effect": "Allow"}
                ]
            },
        ),
    ):
        _identity(
            admin, "access", "upsert_role", {"role_id": role, "name": role, **request}
        )
    _identity(
        admin,
        "user",
        "create",
        {
            "principal_id": BROKER,
            "username": "restart-broker",
            "kind": "service",
            "roles": ["restart-broker"],
        },
    )
    _identity(
        admin,
        "access",
        "upsert_group",
        {"group_id": "readers", "name": "readers", "roles": ["graph-reader"]},
    )
    # The engine makes the role of a tenant when it binds the first member.
    _identity(
        admin,
        "access",
        "change_user_role",
        {"principal_id": "usr:bootstrap", "role_id": TENANT_ROLE, "change": "add"},
    )
    _identity(
        admin,
        "idp",
        "upsert",
        {
            "idp_id": IDP,
            "kind": "oidc",
            "display_name": IDP,
            "enabled": True,
            "config_json": json.dumps({"issuer": ISSUER}),
            "jit_policy": "create",
            "rules": [
                _rule("iss", ISSUER, "person"),
                _rule("tenant", TEST_TENANT, TENANT_ROLE),
            ],
        },
    )
    _identity(
        admin,
        "idp",
        "link",
        {"idp_id": IDP, "subject": "root", "principal_id": "usr:bootstrap"},
    )
    _identity(
        admin,
        "config",
        "transition",
        {"expected_epoch": 1, "to": "external", "issuer_kid": "restart-kid"},
    )


def _link(admin: SyncMedullaClient, subject: str) -> dict:
    return _identity(
        admin,
        "idp",
        "resolve_link",
        {"idp_id": IDP, "subject": subject, "principal_id": ""},
    )


def _sign_in(admin: SyncMedullaClient, subject: str, *, member: bool) -> str:
    """Sign `subject` in, with or without the claim of the tenant; the token."""
    token = secrets.token_hex(32)
    claims = {"iss": [ISSUER]}
    if member:
        claims["tenant"] = [TEST_TENANT]
    reply = _identity(
        admin,
        "credential",
        "external_login",
        {
            "idp_id": IDP,
            "subject": subject,
            "claims": claims,
            "username_hint": subject,
            "session_token": token,
        },
    )
    assert "ok" in json.dumps(reply), reply
    return token


def _enroll_second_factor(admin: SyncMedullaClient, token: str) -> None:
    """Confirm a time-based code (RFC 6238, SHA-1, six digits) of the person."""
    person = {"tenant": TEST_TENANT, "session": token}
    reply = json.dumps(_identity(admin, "mfa", "enroll", person))
    secret = re.search(r"[?&]secret=([A-Z2-7]+)", reply)
    assert secret, "the enrolment names its secret once"
    key = base64.b32decode(secret[1] + "=" * (-len(secret[1]) % 8))
    digest = hmac.digest(key, struct.pack(">Q", int(time.time()) // 30), "sha1")
    number = struct.unpack(">I", digest[digest[-1] & 15 :][:4])[0] & 0x7FFFFFFF
    code = f"{number % 1_000_000:06d}"
    _identity(admin, "mfa", "confirm", {**person, "code": code})


def _facts(socket_path: str, people: dict[str, str], tokens: dict[str, str]) -> dict:
    """Every stored fact the access decision reads, by name."""
    facts: dict[str, object] = {}
    with _client(socket_path) as system:
        policy = system.rbac.list()
        facts["grants"] = policy["grants"]
        facts["roles"] = sorted(policy["roles"], key=lambda role: str(role["name"]))
        facts["graphs"] = sorted(
            (str(row["name"]), str(row["type"]))
            for row in system.tenants.list()
            if row["name"] == GRAPH
        )
        for name, principal in people.items():
            facts[f"identity of {name}"] = system.consensus.get_identity(principal)
    with _client(socket_path, TEST_AGENT_ID, scopes=SETUP_SCOPES) as admin:
        for family, op in (
            ("config", "get"),
            ("access", "list_roles"),
            ("access", "list_groups"),
            ("idp", "list"),
        ):
            facts[f"{family} {op}"] = _identity(admin, family, op)
        for name, principal in people.items():
            facts[f"link of {name}"] = _link(admin, name)
            facts[f"user {name}"] = _identity(admin, "user", "get", {"id": principal})
    with _client(socket_path, BROKER, scopes=["identity:authenticate"]) as broker:
        for name, token in tokens.items():
            facts[f"session of {name}"] = _identity(
                broker, "session", "resolve", {"session_token": token, "refresh": False}
            )
    return json.loads(json.dumps(facts, default=str, sort_keys=True))


def _answer(call) -> object:
    try:
        return call()
    except EngineResponseError as error:
        assert "ACCESS_DENIED" in str(error), error
        return "refused"


def _sight(socket_path: str, people: dict[str, str]) -> dict[str, object]:
    """The notes each person reads, or that the graph refuses the person."""
    sight = {}
    for name, principal in people.items():
        with _client(socket_path, principal) as person:
            sight[name] = _answer(
                lambda person=person: sorted(
                    row["id"]
                    for row in person.query.uql("MATCH (:Note)").get("rows", [])
                )
            )
    return sight


def _may_write(socket_path: str, principal: str, node: str) -> bool:
    with _client(socket_path, principal) as person:
        note = {"node_type": "Note", "_owner_id": principal}
        return _answer(lambda: person.nodes.add(node, note)) != "refused"


def _writes_as_before(socket_path: str, people: dict[str, str]) -> None:
    writes = {name: _may_write(socket_path, people[name], name) for name in people}
    assert writes == {
        "ann": True,
        "ben": True,
        "cat": False,
        "dan": False,
        "eve": False,
    }


def _settle(socket_path: str) -> tuple[dict, dict, dict, dict]:
    """People with every kind of right: ids, tokens, the facts and what each reads."""
    _bootstrap(socket_path)
    with _client(socket_path, TEST_AGENT_ID, scopes=SETUP_SCOPES) as admin:
        _install(admin)
        tokens = {
            name: _sign_in(admin, name, member=name in ("ann", "ben", "eve"))
            for name in ("ann", "ben", "cat", "dan", "eve")
        }
        people = {}
        for name in tokens:
            reply = json.dumps(_link(admin, name))
            people[name] = "usr:" + reply.split('"usr:', 1)[1].split('"', 1)[0]
        _identity(
            admin,
            "access",
            "change_membership",
            {"group_id": "readers", "principal_id": people["cat"], "change": "add"},
        )
        _enroll_second_factor(admin, tokens["ben"])
    with _client(socket_path) as system:
        system.tenants.create(GRAPH, graph_type="Tenant")
    with _client(socket_path, people["ann"]) as ann:
        for node in ("own", "shared", "withdrawn"):
            note = {"node_type": "Note", "_owner_id": people["ann"]}
            ann.nodes.add(node, {**note, "_shared_scope": "private"})
        ann.rbac.share_grant("shared", "tenant")
        ann.rbac.share_grant("withdrawn", "tenant")
        ann.rbac.share_revoke("withdrawn")
    assert _sight(socket_path, {"eve": people["eve"]}) == {"eve": ["shared"]}
    with _client(socket_path, TEST_AGENT_ID, scopes=SETUP_SCOPES) as admin:
        tokens["eve"] = _sign_in(admin, "eve", member=False)
    before = _facts(socket_path, people, tokens)
    assert '"totp_enrolled": true' in json.dumps(before["user ben"])
    sight = _sight(socket_path, people)
    assert sight == {
        "ann": ["own", "shared", "withdrawn"],
        "ben": ["shared"],
        "cat": ["shared"],
        "dan": "refused",
        "eve": "refused",
    }
    return people, tokens, before, sight


@pytest.mark.spec("MEDULLA-IDENTITY-R765.8")
@pytest.mark.parametrize("stop", ["terminate", "kill"])
def test_access_to_a_tenant_graph_is_the_same_after_a_restart(tmp_path, stop):
    with _engine(tmp_path, stop) as socket_path:
        people, tokens, before, sight = _settle(socket_path)

    # The second start stops the same way: what the first one wrote is read again.
    for _ in range(2):
        with _engine(tmp_path, stop) as socket_path:
            _wait_for_a_sealed_window(socket_path)
            after = _facts(socket_path, people, tokens)
            assert {k for k in before if after[k] != before[k]} == set()
            assert _sight(socket_path, people) == sight

    with _engine(tmp_path, stop) as socket_path:
        _wait_for_a_sealed_window(socket_path)
        _writes_as_before(socket_path, people)


@pytest.mark.spec("MEDULLA-IDENTITY-R765.9")
def test_access_to_a_tenant_graph_is_the_same_after_a_restore(tmp_path):
    """The bundle of a running engine, restored into the empty directory of another."""
    source, target = tmp_path / "source", tmp_path / "target"
    (source / "backups").mkdir(parents=True, mode=0o700)
    with _engine(source) as socket_path:
        people, tokens, before, sight = _settle(socket_path)
        with _client(socket_path) as system:
            system.admin.backup("people", label="people")
    bundle = source / "backups" / "people"
    (target / "persist").mkdir(parents=True)
    shards = json.loads((bundle / "MANIFEST.json").read_text())["shard_count"]
    places = ["--bundle", str(bundle), "--persist-dir", str(target / "persist")]
    restored = subprocess.run(
        [find_server_binary(), "restore", *places, "--shards", str(shards)],
        env={**os.environ, "MEDULLA_ENCRYPTION_KEY": ENCRYPTION_KEY},
        capture_output=True,
        text=True,
    )
    assert restored.returncode == 0, restored.stdout + restored.stderr

    with _engine(target) as socket_path:
        _wait_for_a_sealed_window(socket_path)
        after = _facts(socket_path, people, tokens)
        assert {k for k in before if after[k] != before[k]} == set()
        assert _sight(socket_path, people) == sight
        _writes_as_before(socket_path, people)


@pytest.mark.spec("MEDULLA-IDENTITY-R765.13")
def test_a_new_graph_takes_the_name_of_no_other_tenant(tmp_path):
    """A name kept for a tenant's graph, or for a branch, is refused by its form."""
    refused = [
        ("tenant__acme____commons__", "Tenant"),
        ("tenant__acme____commons__", "Global"),
        ("tenant__acme__default", "Team"),
        ("tenant__acme", "Agent"),
        # The name of the own tenant, with a type that records no owner.
        (GRAPH, "Global"),
        (GRAPH, "Team"),
        ("tenant__tenant_test____commons__", "Tenant"),
        (f"{GRAPH}~branch~0123456789abcdef", "Agent"),
        ("notes~branch~0123456789abcdef", "Global"),
    ]
    own = [GRAPH, tenant_graph_name(TEST_TENANT), tenant_graph_name(TEST_TENANT, "x")]
    with _engine(tmp_path) as socket_path:
        _bootstrap(socket_path)
        with _client(socket_path) as system:
            before = {row["name"] for row in system.tenants.list()}
            for name, graph_type in refused:
                with pytest.raises(EngineResponseError, match="RESERVED_GRAPH_NAME"):
                    system.tenants.create(name, graph_type=graph_type)
            assert {row["name"] for row in system.tenants.list()} == before
            for name in own:
                system.tenants.create(name, graph_type="Tenant")
            after = {row["name"]: str(row["type"]) for row in system.tenants.list()}
            assert after.keys() - before == set(own)
            assert {after[name] for name in own} == {"Tenant"}
            # An update that would make such a graph writes none of its graphs.
            rows = "{ <http://ex/a> <http://ex/p> <http://ex/b> }"
            branch = "http://ex/b~branch~0123456789abcdef"
            update = (
                f"INSERT DATA {{ GRAPH <http://ex/a> {rows} GRAPH <{branch}> {rows} }}"
            )
            with pytest.raises(EngineResponseError, match="RESERVED_GRAPH_NAME"):
                system.apply_mutation("sparql_http_update_v1", update)
            assert {row["name"] for row in system.tenants.list()} == after.keys()

            # The control graph takes the one type that names no tenant.
            for graph_type in ("Agent", "Team", "Tenant"):
                with pytest.raises(EngineResponseError, match="RESERVED_GRAPH_NAME"):
                    system.tenants.create("__control__", graph_type=graph_type)
            system.nodes.add("still:served", {"type": "Note"})

    with _engine(tmp_path) as socket_path:
        with _client(socket_path) as system:
            again = {row["name"]: str(row["type"]) for row in system.tenants.list()}
    assert again == after


async def _fill_without_sign_in(address: str) -> None:
    client = await MedullaClient.connect(
        auth_mode="none", tcp_addr=address, graph_name=LOCAL_GRAPH
    )
    try:
        # What a host creates at its first start.
        await client.tenants.create(LOCAL_GRAPH, "Tenant")
        await client.tenants.create("__control__", "Global")
        for name in (tenant_graph_name("acme"), tenant_graph_name(TEST_TENANT)):
            with pytest.raises(EngineResponseError, match="RESERVED_GRAPH_NAME"):
                await client.tenants.create(name, "Tenant")
        await client.nodes.add("first", {"node_type": "Note"})
    finally:
        await client.close()


def _names(client: SyncMedullaClient) -> set[str]:
    return {str(row["name"]) for row in client.tenants.list()}


def _make_the_host_system(socket_path: str) -> None:
    """The one call after a conversion: the administrator names the host's process."""
    call = ("config", "repair_system_identity")
    refused = [
        # A person without the role, and an administrator without the scope.
        ("usr:nina", "identity:admin", TEST_AGENT_ID, "IDENTITY_NOT_AUTHORIZED"),
        ("usr:bootstrap", "*", TEST_AGENT_ID, "IDENTITY_NOT_AUTHORIZED"),
        # A person is never the System identity.
        ("usr:bootstrap", "identity:admin", "usr:nina", "IDENTITY_KIND_MISMATCH"),
    ]
    for principal, scope, target, code in refused:
        with _client(socket_path, principal, scopes=[scope]) as client:
            with pytest.raises(EngineResponseError, match=code):
                _identity(client, *call, {"id": target})
    with _client(socket_path, "usr:bootstrap", scopes=["identity:admin"]) as admin:
        _identity(admin, *call, {"id": TEST_AGENT_ID})
        trail = _identity(admin, "config", "audit", {"limit": 100})["value"]
    repaired = [
        entry for entry in trail if entry["event"] == "system_identity_repaired"
    ]
    assert [(entry["actor"], entry["target"]) for entry in repaired] == [
        ("usr:bootstrap", TEST_AGENT_ID)
    ]


@pytest.mark.spec("MEDULLA-IDENTITY-R765.13", "MEDULLA-IDENTITY-R003.7")
def test_the_graph_of_the_local_person_stays_its_own_once_people_sign_in(tmp_path):
    """The first start needs no sign-in; the same data is then opened with sign-in."""
    key = {"MEDULLA_ENCRYPTION_KEY": ENCRYPTION_KEY}
    with server(tmp_path, extra_env=key) as address:
        asyncio.run(_fill_without_sign_in(f"{address[0]}:{address[1]}"))
    (tmp_path / "data").rename(tmp_path / "persist")
    binary = find_server_binary()
    assert binary
    store = str(tmp_path / "persist")
    command = [binary, "identity-mode", "set", store, "--to", "local"]
    command += ["--admin-username", "admin"]
    environment = {**clean_env(), **key}
    # Without --confirm the command says what will happen and does nothing.
    for _ in range(2):
        preview = subprocess.run(
            command, capture_output=True, text=True, check=False, env=environment
        )
        said = preview.stdout + preview.stderr
        assert preview.returncode == 1
        assert "IDENTITY_MODE_NOT_CONFIRMED" in said
        assert '"steps":[]' in said
        assert f"{LOCAL_GRAPH}: 1\n" in said
        assert '"op": "repair_system_identity"' in said
    subprocess.run(
        [*command, "--confirm"],
        input=f"{ADMIN_PASSWORD}\n",
        text=True,
        check=True,
        env=environment,
    )

    own = tenant_graph_name(TEST_TENANT)
    with _engine(tmp_path) as socket_path:
        with _client(socket_path, "usr:bootstrap", graph=LOCAL_GRAPH) as admin:
            # The administrator reaches the graph; a private row stays the writer's.
            assert not admin.nodes.has("first")
            admin.nodes.add("notice", {"node_type": "Note"})
            assert admin.nodes.has("notice")
            types = {row["name"]: row["type"] for row in admin.tenants.list()}
            assert types[LOCAL_GRAPH] == "Tenant"
            admin.tenants.create(own, graph_type="Tenant")
        _member(socket_path, TEST_TENANT, "nina")
        with _client(socket_path, "usr:nina", graph=own) as nina:
            nina.nodes.add("hers", {"node_type": "Note"})
            assert _names(nina) & {own, LOCAL_GRAPH} == {own}
        for principal in ("usr:nina", "usr:stranger"):
            with _client(socket_path, principal, graph=LOCAL_GRAPH) as person:
                assert _answer(lambda p=person: p.nodes.has("first")) == "refused"
                write = _answer(
                    lambda p=person: p.nodes.add("second", {"node_type": "Note"})
                )
                assert write == "refused"
        _make_the_host_system(socket_path)
        with _client(socket_path, graph=LOCAL_GRAPH) as system:
            identity = system.consensus.get_identity(TEST_AGENT_ID)
            assert identity is not None and "System" in str(identity)
            assert system.nodes.has("first")

    # The recorded owner is the tenant `local`: its member reaches the graph.
    with _engine(tmp_path, tenant="local") as socket_path:
        _member(socket_path, "local", "lea")
        with _client(socket_path, "usr:lea", tenant="local", graph=LOCAL_GRAPH) as lea:
            assert _names(lea) & {own, LOCAL_GRAPH} == {LOCAL_GRAPH}
            lea.nodes.add("second", {"node_type": "Note"})
            assert lea.nodes.has("second")


def _member(socket_path: str, tenant: str, name: str) -> None:
    """Make `usr:<name>` a person of `tenant`."""
    with _client(
        socket_path, "usr:bootstrap", tenant=tenant, scopes=SETUP_SCOPES
    ) as admin:
        principal = f"usr:{name}"
        _identity(
            admin,
            "user",
            "create",
            {"principal_id": principal, "username": name, "kind": "human"},
        )
        _identity(
            admin,
            "access",
            "change_user_role",
            {
                "principal_id": principal,
                "role_id": f"tenant:{tenant}",
                "change": "add",
            },
        )
