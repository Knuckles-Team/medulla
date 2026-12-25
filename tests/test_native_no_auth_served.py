"""Real native isolated-store proof for MEDULLA-IDENTITY-R003.1, no mock engine."""

import contextlib
import json
import os
import shutil
import socket
import subprocess
import time

import msgpack
import pytest

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its real isolated process.
    pytest.mark.spec("MEDULLA-IDENTITY-R003.1"),
]


def binary(features=()):
    """The native server artifact for a served case.

    A case that needs the `test-support` feature resolves the dedicated
    `MEDULLA_TEST_SUPPORT_BINARY` artifact (a server built with that feature) and
    never falls back to the production-featured one, which lacks its fixtures.
    """
    if "test-support" in features:
        explicit = os.environ.get("MEDULLA_TEST_SUPPORT_BINARY", "").strip()
        if not explicit:
            pytest.skip("build the test-support native server before this served case")
        path = os.path.abspath(explicit)
        if not (os.path.isfile(path) and os.access(path, os.X_OK)):
            pytest.fail("explicit test-support native server artifact did not validate")
        return path
    from conftest import find_server_binary

    path = find_server_binary()
    explicit = os.environ.get("MEDULLA_TEST_BINARY", "").strip()
    if explicit and path != os.path.abspath(explicit):
        pytest.fail("explicit current native server artifact did not validate")
    if path is None:
        pytest.skip("build the scoped native server before this served suite")
    return path


def test_binary_uses_explicit_current_artifact(tmp_path, monkeypatch):
    import hashlib

    artifact = tmp_path / "current-server"
    artifact.write_bytes(b"current source fixture")
    artifact.chmod(0o700)
    monkeypatch.setenv("MEDULLA_TEST_BINARY", str(artifact))
    monkeypatch.setenv(
        "MEDULLA_TEST_BINARY_SHA256",
        hashlib.sha256(artifact.read_bytes()).hexdigest(),
    )
    monkeypatch.setenv("CARGO_TARGET_DIR", str(tmp_path / "unrelated-target"))
    assert binary() == str(artifact)


@pytest.mark.parametrize("resolved", [None, "/historical/native-server"])
def test_binary_rejects_invalid_explicit_artifact(monkeypatch, resolved):
    import conftest

    monkeypatch.setenv("MEDULLA_TEST_BINARY", "/current/native-server")
    monkeypatch.setattr(conftest, "find_server_binary", lambda: resolved)
    with pytest.raises(pytest.fail.Exception, match="did not validate"):
        binary()


def test_binary_delegates_to_shared_resolver(monkeypatch):
    import conftest

    monkeypatch.delenv("MEDULLA_TEST_BINARY", raising=False)

    monkeypatch.setattr(
        conftest, "find_server_binary", lambda: "/current/native-server"
    )
    assert binary() == "/current/native-server"


def test_binary_test_support_resolves_dedicated_artifact(tmp_path, monkeypatch):
    artifact = tmp_path / "test-support-server"
    artifact.write_bytes(b"test support fixture")
    artifact.chmod(0o700)
    monkeypatch.setenv("MEDULLA_TEST_SUPPORT_BINARY", str(artifact))
    monkeypatch.setenv("MEDULLA_TEST_BINARY", "/production/native-server")
    assert binary(features=("test-support",)) == str(artifact)


def test_binary_test_support_without_artifact_skips(monkeypatch):
    monkeypatch.delenv("MEDULLA_TEST_SUPPORT_BINARY", raising=False)
    with pytest.raises(pytest.skip.Exception, match="test-support"):
        binary(features=("test-support",))


def test_binary_without_available_artifact_skips(monkeypatch):
    import conftest

    monkeypatch.delenv("MEDULLA_TEST_BINARY", raising=False)
    monkeypatch.setattr(conftest, "find_server_binary", lambda: None)
    with pytest.raises(pytest.skip.Exception, match="scoped native server"):
        binary()


def clean_env():
    return {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("GRAPH_SERVICE_", "MEDULLA_", "OIDC_"))
    }


@contextlib.contextmanager
def server(tmp_path, *, mode="none", extra_env=None, features=(), extra_args=()):
    with socket.socket(socket.AF_INET) as probe:
        probe.bind(("127.0.0.1", 0))
        sock = probe.getsockname()
    address = f"{sock[0]}:{sock[1]}"
    store = str(tmp_path / "data")
    with (tmp_path / "server.log").open("ab") as log:
        proc = subprocess.Popen(
            [
                binary(features),
                "--auth-mode",
                mode,
                "--persist-dir",
                store,
                "--tcp-only",
                "--tcp-addr",
                address,
                *extra_args,
            ],
            env=clean_env() | (extra_env or {}),
            stdout=log,
            stderr=log,
        )
        try:
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    pytest.fail((tmp_path / "server.log").read_text())
                with socket.socket(socket.AF_INET) as probe:
                    try:
                        probe.connect(sock)
                        break
                    except OSError:
                        pass
                time.sleep(0.05)
            else:
                pytest.fail("native engine did not become ready")
            yield sock
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def rpc(sock, method, params=None, *, key=None, token=None, actor=None, request_id=1):
    carrier = (
        token
        if token is not None
        else (
            ""
            if key is None
            else "anon1." + json.dumps({"idempotency_key": key}, separators=(",", ":"))
        )
    )
    request = {
        "id": request_id,
        "graph": "__commons__",
        "auth_token": carrier,
        "method": method,
        "agent_id": None,
    }
    if params is not None:
        request["params"] = params
    if actor is not None:
        request["agent_id"] = actor
    payload = msgpack.packb(request, use_bin_type=True)
    with socket.socket(socket.AF_INET) as connection:
        connection.settimeout(20)
        connection.connect(sock)
        connection.sendall(len(payload).to_bytes(4, "big") + payload)

        def exact(n):
            data = b""
            while len(data) < n:
                chunk = connection.recv(n - len(data))
                assert chunk, "native engine closed connection"
                data += chunk
            return data

        return msgpack.unpackb(exact(int.from_bytes(exact(4), "big")), raw=False)


def node_params(value=1):
    return {
        "node_id": "anonymous-proof",
        "properties_msgpack": msgpack.packb({"value": value}),
    }


def ok(result):
    assert not result.get("error"), result
    return result.get("result")


def test_anonymous_real_write_read_restart_and_key_replay(tmp_path):
    with server(tmp_path) as sock:
        ok(rpc(sock, "AddNode", node_params(), key="durable-write"))
        assert ok(rpc(sock, "HasNode", {"node_id": "anonymous-proof"})) is True
        ok(rpc(sock, "AddNode", node_params(), key="durable-write"))
        conflict = rpc(sock, "AddNode", node_params(2), key="durable-write")
        assert conflict.get("error"), conflict
    with server(tmp_path) as sock:
        assert ok(rpc(sock, "HasNode", {"node_id": "anonymous-proof"})) is True
        ok(rpc(sock, "AddNode", node_params(), key="durable-write"))
        conflict = rpc(sock, "AddNode", node_params(2), key="durable-write")
        assert conflict.get("error"), conflict


def test_multiple_anonymous_clients_reusing_numeric_ids_clear_current_state(tmp_path):
    with server(tmp_path) as sock:
        ok(rpc(sock, "AddNode", node_params()))
        ok(rpc(sock, "ClearGraph"))
        ok(rpc(sock, "AddNode", node_params()))
        ok(rpc(sock, "ClearGraph"))
        assert ok(rpc(sock, "HasNode", {"node_id": "anonymous-proof"})) is False


@pytest.mark.parametrize(
    "token,actor",
    [
        ("eg2.not-a-credential", None),
        ("", "claimed-admin"),
        ('anon1.{"idempotency_key":"x","principal":"admin"}', None),
        ('anon1.{"idempotency_key":"x","mac":"fake"}', None),
        ('anon1.{"idempotency_key":"x","idempotency_key":"y"}', None),
        ("anon1." + json.dumps({"idempotency_key": " "}), None),
        ("anon1." + json.dumps({"idempotency_key": "a" * 257}), None),
        ("anon1." + json.dumps({"idempotency_key": "x\n"}), None),
        ("anon1." + " " * 2049, None),
    ],
)
def test_anonymous_rejects_signed_or_claimed_identity(tmp_path, token, actor):
    with server(tmp_path) as sock:
        response = rpc(sock, "Ping", token=token, actor=actor)
        assert response.get("error"), response
        assert response.get("error_detail") != "invalid request encoding", response


@pytest.mark.parametrize(
    "extra,env",
    [
        (["--auth-secret", "synthetic-conflict"], {}),
        (["--tcp-addr", "0.0.0.0:9100"], {}),
        (["--tcp-addr", "localhost:9100"], {}),
        (["--metrics-addr", "127.0.0.1:9101"], {}),
        (["--socket-mode", "0660"], {}),
        ([], {"MEDULLA_RAFT_NODE_ID": "1"}),
        ([], {"MEDULLA_PGWIRE_ADDR": "127.0.0.1:5432"}),
    ],
)
def test_anonymous_refuses_unsafe_startup(tmp_path, extra, env):
    result = subprocess.run(
        [
            binary(),
            "--auth-mode",
            "none",
            "--persist-dir",
            str(tmp_path / "data"),
            *extra,
        ],
        env=clean_env() | env,
        capture_output=True,
        timeout=20,
    )
    assert result.returncode != 0
    assert not (tmp_path / "data" / "anonymous-store-v1").exists()


@pytest.mark.spec("MEDULLA-IDENTITY-R003.1")
@pytest.mark.parametrize(
    "folder",
    ["absent", "empty", "first-start-died", "record-cut-off", "marker-cut-off"],
)
def test_anonymous_starts_on_a_new_folder_and_starts_again(tmp_path, folder):
    store = tmp_path / "data"
    if folder == "empty":
        store.mkdir()
    if folder == "first-start-died":
        # The engine writes its record before it marks the store as anonymous.
        _leave_only_the_record(tmp_path, {})
    if folder == "record-cut-off":
        store.mkdir()
        (store / "engine.lock").touch()
        (store / ".ENGINE_STATE.json.tmp").write_text('{"state":')
    if folder == "marker-cut-off":
        _leave_only_the_record(tmp_path, {})
        (store / ".anonymous-store-v1.tmp").write_bytes(b"epis")
    with server(tmp_path) as sock:
        ok(rpc(sock, "AddNode", node_params(), key="first-write"))
    with server(tmp_path) as sock:
        assert ok(rpc(sock, "HasNode", {"node_id": "anonymous-proof"})) is True


def _leave_only_the_record(tmp_path, changes):
    """A folder as a first start leaves it that ended before the first store."""
    store = tmp_path / "data"
    with server(tmp_path):
        record = json.loads((store / "ENGINE_STATE.json").read_text())
    shutil.rmtree(store)
    store.mkdir()
    (store / "engine.lock").touch()
    left = json.dumps(record | changes)
    (store / "ENGINE_STATE.json").write_text(left)
    return store, left


@pytest.mark.spec("MEDULLA-IDENTITY-R003.1")
def test_anonymous_refuses_a_store_that_is_held(tmp_path):
    held = {"state": "held", "origin": "copy", "reason": "copied"}
    store, left = _leave_only_the_record(tmp_path, held)
    result = subprocess.run(
        [binary(), "--auth-mode", "none", "--persist-dir", str(store)],
        env=clean_env(),
        capture_output=True,
        text=True,
        timeout=20,
    )
    assert result.returncode != 0
    assert "refuses an existing unmarked store" in result.stderr + result.stdout
    assert (store / "ENGINE_STATE.json").read_text() == left
    assert not (store / "anonymous-store-v1").exists()


def test_anonymous_refuses_preexisting_unmarked_data(tmp_path):
    store = tmp_path / "data"
    store.mkdir()
    (store / "protected-state").write_text("unchanged")
    result = subprocess.run(
        [binary(), "--auth-mode", "none", "--persist-dir", str(store)],
        env=clean_env(),
        capture_output=True,
        timeout=20,
    )
    assert result.returncode != 0
    assert (store / "protected-state").read_text() == "unchanged"
    assert not (store / "anonymous-store-v1").exists()


@pytest.mark.parametrize("kind", ["symlink", "directory", "invalid-content"])
def test_anonymous_refuses_invalid_mode_marker(tmp_path, kind):
    store = tmp_path / "data"
    store.mkdir()
    marker = store / "anonymous-store-v1"
    if kind == "symlink":
        target = tmp_path / "marker-target"
        target.write_text("epistemic-graph anonymous local store v1\n")
        marker.symlink_to(target)
    elif kind == "directory":
        marker.mkdir()
    else:
        marker.write_text("not-an-anonymous-store")
    result = subprocess.run(
        [binary(), "--auth-mode", "none", "--persist-dir", str(store)],
        env=clean_env(),
        capture_output=True,
        timeout=20,
    )
    assert result.returncode != 0
    assert b"invalid anonymous marker" in result.stderr


def test_real_python_anonymous_client_reads_and_writes(tmp_path):
    import asyncio

    from medulla.client import MedullaClient

    async def exercise(sock):
        client = await MedullaClient.connect(
            auth_mode="none", tcp_addr=f"{sock[0]}:{sock[1]}"
        )
        try:
            assert not client.authenticated
            assert client._verified_context is None
            await client.nodes.add("python-anonymous-proof", {"value": 17})
            assert await client.nodes.has("python-anonymous-proof")
            await client.nodes.remove("python-anonymous-proof")
            assert not await client.nodes.has("python-anonymous-proof")
        finally:
            await client.close()

    with server(tmp_path) as sock:
        asyncio.run(exercise(sock))


@pytest.mark.spec("MEDULLA-CONTRACT-R014.3")
def test_a_single_engine_without_sign_in_answers_its_topology(tmp_path):
    import asyncio

    from medulla.client import MedullaClient

    async def members(sock):
        client = await MedullaClient.connect(
            auth_mode="none", tcp_addr=f"{sock[0]}:{sock[1]}"
        )
        try:
            return await client.cluster_topology.members()
        finally:
            await client.close()

    with server(tmp_path) as sock:
        answer = asyncio.run(members(sock))
    assert answer["groups"] == [] and answer["leader"] is None


def test_real_anonymous_blob_store_fetch_and_restart(tmp_path):
    import asyncio

    from medulla.client import MedullaClient

    payload = b"actual anonymous durable tool content"

    async def write(sock):
        client = await MedullaClient.connect(
            auth_mode="none", tcp_addr=f"{sock[0]}:{sock[1]}"
        )
        try:
            digest = await client.blob.store(payload)
            assert await client.blob.incref(digest) > 0
            assert await client.blob.fetch(digest) == payload
            return digest
        finally:
            await client.close()

    async def read(sock, digest):
        client = await MedullaClient.connect(
            auth_mode="none", tcp_addr=f"{sock[0]}:{sock[1]}"
        )
        try:
            assert await client.blob.fetch(digest) == payload
        finally:
            await client.close()

    with server(tmp_path) as sock:
        digest = asyncio.run(write(sock))
    with server(tmp_path) as sock:
        asyncio.run(read(sock, digest))


def test_anonymous_connector_sweep_needs_no_authenticated_policy(tmp_path):
    with server(tmp_path) as sock:
        ok(rpc(sock, "Ping"))
        # Observe more than one 500 ms idle sweep, not just listener readiness.
        time.sleep(1.1)
    log = (tmp_path / "server.log").read_text()
    assert "CONNECTOR_PACK_PROJECTION_SWEEP_FAILED" not in log
    assert "secure request context requires" not in log


def test_anonymous_connector_sweep_projects_committed_pack(tmp_path):
    import asyncio

    from test_connector_pack_planted import _context, _upload

    from medulla.client import MedullaClient
    from medulla.testing.synthetic.packs.malformed import base_spec
    from medulla.testing.synthetic.packs.spec import assemble

    async def exercise(sock):
        client = await MedullaClient.connect(
            tcp_addr=f"{sock[0]}:{sock[1]}", auth_mode="none"
        )
        try:
            connector = "anonymous-sweep"

            async def mutate(op, fields):
                key = (
                    f"connector-pack:{connector}:import:{fields['index']['pack_digest']}:0"
                    if op == "import"
                    else f"anonymous-sweep:{op}"
                )
                context = _context(key)
                context["tenant_id"] = "local"
                return await client._send(
                    "ConnectorPack",
                    {"op": {"op": op, "request": {"context": context, **fields}}},
                    idempotency_key=key,
                )

            await mutate(
                "bind",
                {
                    "connector": connector,
                    # The no-auth principal is the verified agent id "anonymous"; a
                    # principal persistence id is no importer (R074.2).
                    "importer": "anonymous",
                },
            )
            pack = assemble(base_spec(0, connector))
            index = pack.index.model_dump(mode="json")
            index["archive"]["blob_digest"] = await _upload(client, pack, connector)
            imported = await mutate(
                "import",
                {"index": index, "expected_head": None, "allow_mass_withdrawal": False},
            )
            assert imported["result"] == "imported", imported
            # Scoped opt0 builds prove behavior, not projection latency.
            deadline = time.monotonic() + 60
            while True:
                status = await client._send(
                    "ConnectorPack",
                    {
                        "op": {
                            "op": "status",
                            "request": {"tenant_id": "local", "connector": connector},
                        }
                    },
                )
                if status["projection"]["projection"] == "applied":
                    break
                assert status["projection"]["projection"] != "failed", status[
                    "projection"
                ]
                assert time.monotonic() < deadline, status["projection"]
                await asyncio.sleep(0.1)
            assert status["tenant_id"] == "local"
            assert (
                status["head"]["visible_record_id"] == imported["receipt"]["record_id"]
            )
            graph = status["projection"]["graph"]
            assert graph
            sources = await client._send("GraphSchemaList", {}, graph)
            assert sources["graph"] == graph
            source = next(
                item
                for item in sources["dynamic_sources"]
                if item["source_id"] == f"pack:{connector}"
            )
            assert source["origin"]["record_id"] == imported["receipt"]["record_id"]
            assert source["shapes_bytes"] > 0 and source["shapes_sha256"]
            assert source["ontology_bytes"] > 0 and source["ontology_sha256"]
        finally:
            await client.close()

    with server(tmp_path) as sock:
        asyncio.run(exercise(sock))


@pytest.mark.spec("MEDULLA-IDENTITY-R003.2")
def test_oversize_authority_metadata_refuses(tmp_path):
    body = json.dumps({"idempotency_key": "bounded-key"}, separators=(",", ":"))
    at_bound = body + " " * (2048 - len(body))
    assert len(at_bound.encode()) == 2048
    with server(tmp_path) as sock:
        ok(rpc(sock, "Ping", token="anon1." + at_bound))
        refused = rpc(sock, "Ping", token="anon1." + at_bound + " ")
        assert refused.get("error"), refused
        assert "ACCESS_DENIED" in str(refused.get("error")), refused


def sandbox_token(principal, tenant, key="sandbox-op"):
    return "anon1." + json.dumps(
        {"idempotency_key": key, "sandbox": {"principal": principal, "tenant": tenant}},
        separators=(",", ":"),
    )


@pytest.mark.spec("MEDULLA-IDENTITY-R003.9")
def test_sandbox_principal_is_admitted_into_its_named_tenant_in_none_mode(tmp_path):
    with server(tmp_path) as sock:
        admitted = rpc(sock, "Ping", token=sandbox_token("sandbox:p1", "sandbox:t1"))
        assert not admitted.get("error"), admitted
        # A sandbox cannot be admitted as the engine's own identities or tenants.
        for principal, tenant in [
            ("anonymous", "sandbox:t1"),
            ("sandbox:p1", "local"),
            ("sandbox:p1", "__commons__"),
            ("", "sandbox:t1"),
        ]:
            refused = rpc(sock, "Ping", token=sandbox_token(principal, tenant))
            assert "ACCESS_DENIED" in str(refused.get("error")), refused
        # An identity claim beside the envelope is still refused.
        claimed = rpc(
            sock,
            "Ping",
            token=sandbox_token("sandbox:p1", "sandbox:t1"),
            actor="claimed-admin",
        )
        assert claimed.get("error"), claimed


@pytest.mark.spec("MEDULLA-IDENTITY-R003.9")
def test_sandbox_admission_is_refused_when_the_auth_mode_is_not_none(tmp_path):
    from conftest import strict_server_env

    secret = "synthetic-sandbox-refusal-secret"  # nosec B105
    with server(
        tmp_path,
        mode="authenticated",
        # An authenticated engine starts only with a verified request-context
        # configuration (audience, tenant, policy version, security state).
        extra_env=strict_server_env(str(tmp_path / "security"), auth_secret=secret),
        extra_args=["--auth-secret", secret],
    ) as sock:
        refused = rpc(sock, "Ping", token=sandbox_token("sandbox:p1", "sandbox:t1"))
        assert "AUTH_MODE_NOT_NONE" in str(refused.get("error")), refused
        other = rpc(sock, "Ping", token=sandbox_token("sandbox:p2", "another-tenant"))
        # The refusal is the same text for any tenant: no existence oracle.
        assert other.get("error") == refused.get("error"), (refused, other)


@pytest.mark.spec("MEDULLA-IDENTITY-R003.9")
def test_python_client_sends_a_sandbox_admission_only_in_none_mode(tmp_path):
    import asyncio

    from medulla.client import MedullaClient

    async def exercise(sock):
        client = await MedullaClient.connect(
            auth_mode="none",
            tcp_addr=f"{sock[0]}:{sock[1]}",
            sandbox={"principal": "sandbox:p1", "tenant": "sandbox:t1"},
        )
        try:
            request = client._build_send_request(
                "Ping", None, req_id=1, target_graph="__commons__", idempotency_key=None
            )
            carrier = json.loads(request["auth_token"].removeprefix("anon1."))
            assert carrier["sandbox"] == {
                "principal": "sandbox:p1",
                "tenant": "sandbox:t1",
            }
        finally:
            await client.close()

    with server(tmp_path) as sock:
        asyncio.run(exercise(sock))
    with pytest.raises(ValueError, match="requires auth_mode='none'"):
        asyncio.run(
            MedullaClient.connect(
                socket_path="/nonexistent",
                auth_secret="synthetic",  # nosec B106
                sandbox={"principal": "p", "tenant": "t"},
            )
        )
    for bad in ({"principal": "p"}, {"principal": "", "tenant": "t"}):
        with pytest.raises(ValueError, match="sandbox"):
            asyncio.run(
                MedullaClient.connect(
                    tcp_addr="127.0.0.1:1", auth_mode="none", sandbox=bad
                )
            )
