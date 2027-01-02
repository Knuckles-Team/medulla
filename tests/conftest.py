import contextlib
import hashlib
import importlib.util
import json
import os
import socket
import stat
import subprocess
import sys
import time
from collections.abc import Iterator
from pathlib import Path
from typing import NamedTuple

import pytest
import suite_results
from _postgres_server import allowed_endpoint, provisioned_postgres

from medulla.client import SyncMedullaClient

TEST_AGENT_ID = "service:test-suite"
TEST_SIGNER_KEY = "test-operation-signer-key"  # sanitizer:ignore — test-only value
TEST_AUDIENCE = "medulla-test"
TEST_TENANT = "tenant:test"
TEST_POLICY_VERSION = "policy:test"

# NE-247. NE-065 replaced the flat `{signer_id: key}` signer registry with a
# SCOPED one and made the flat shape fail closed (`allowed_roles: []`,
# `may_grant_system: false`) rather than silently unlimited -- see
# `SignerKeySpec::Legacy`'s justification in `src/server/auth.rs`. This suite's
# registry was never migrated, so `authorize_grant` denied the session
# fixture's own `bootstrap_system_identity` (an `AgentRole::System` grant) and
# 534 of 548 tests errored at setup with `signer is not authorized for this
# identity registration`. The registry is now scoped explicitly.
#
# `may_grant_system` is genuinely required here: the fixture registers the
# suite's own genesis System identity, which is exactly the one grant that flag
# exists to authorise. `authorize_grant` still holds the rest of NE-065's shape
# on this path -- a System grant must carry NO RBAC roles and must be a SELF
# registration (`agent_id == signer`), both of which the fixture satisfies.
#
# `TEST_SIGNER_ALLOWED_ROLES` is an EXPLICIT enumeration, not a wildcard: a
# bare `"*"` is rejected by `RoleAllowance::parse` by design, and a
# `"namespace:*"` prefix would not match these bare role names anyway. Any test
# that registers an identity with a new RBAC role name must add it here -- that
# is the scoping working, not friction to route around.
TEST_SIGNER_ALLOWED_ROLES = [
    "commons-access",
    "worker1-access",
    "flip-reader",
    "lease-writer",
    # Per-test roles of served tests that register a second principal.
    "suite:*",
    # MEDULLA-IDENTITY-R765.3: the membership role of a tenant, `tenant:<tenant>`.
    "tenant:*",
    # The typed_packs served fixtures (glossary R801, stewardship R802,
    # dashboard R109, classification R652) register each test agent under
    # `graph-access:<graph>` for the graph the fixture creates. The graph
    # name is per-test random, so the allowance is the namespace, enumerated
    # here explicitly: NE-065 scoping working as designed, not a wildcard
    # over every role.
    "graph-access:*",
    # MEDULLA-TYPED-PACKS-R074.1: the pack import caller and its projection
    # commit as a registered identity holding `pack-admin`; the served tests
    # register that importer through this signer, so the signer may grant it.
    "pack-admin",
    # MEDULLA-TYPED-PACKS-R652.4: the classification served test registers a
    # plain reviewer holding `classification-readers` (a role the test itself
    # creates and graph-grants) to prove the steward check, not the graph's
    # read gate, answers; the signer may grant that role too.
    "classification-readers",
    # Row authority of the restricted source reads (R003.17.1): the action name.
    "source:quarantine:read",
    "source:transcript:read",
    # MEDULLA-IDENTITY-R700.6: the graph-ownership rollback fixture's second
    # principal holds one extra role beyond commons-access; the assertion
    # tracks the prior set exactly, so the signer may grant it.
    "extra",
]


#: A node -> edge -> commit write as real, engine-decodable requests. Mock
#: transports use it where they need a named sequence: the client signs the
#: body the engine re-derives, so it refuses an undecodable request locally.
WRITE_SEQUENCE: tuple[tuple[str, dict[str, object]], ...] = (
    ("AddNode", {"node_id": "n1", "properties_msgpack": b"\x80"}),
    ("AddEdge", {"source_id": "n1", "target_id": "n2", "properties_msgpack": b"\x80"}),
    ("Commit", {"txn_id": "t1", "idempotency_key": None}),
)


#: What the token of a test person names besides ``*``. The global scope opens the
#: actions of an administrator only to an administrator (MEDULLA-IDENTITY-R945); a token
#: that names such an action holds it. A test of the administrator right states its
#: scopes.
NAMED_ACTIONS = (
    "admin:backup",
    "admin:cluster",
    "admin:cluster-read",
    "admin:connector-pack",
    "admin:decision-catalog",
    "admin:decision-eval",
    "admin:decision-fit",
    "admin:decision-head",
    "admin:decision-log",
    "admin:decision-policy",
    "admin:fleet-catalog",
    "admin:ledger",
    "admin:model-policy-register",
    "admin:outbox",
    "admin:policy-capability",
    "admin:policy-evaluation-write",
    "admin:policy-evolution-store",
    "admin:sqlite-file",
    "admin:training-run-write",
    "approvals:decide",
    "approvals:read",
    "audit:operator",
    "blob:admin",
    "broker:admin",
    "capacity:admin",
    "catalog:access-decide",
    "cdc:admin",
    "cep:admin",
    "channel:admin",
    "federation:admin",
    "finance:admin",
    "finance:approve-live-order",
    "fleet:control",
    "governance:approve-schema-repair",
    "governance:approve-source-authority",
    "graph:admin",
    "identity:admin",
    "identity:delegate",
    "identity:read",
    "knowledge:approve",
    "kv:shared:write",
    "ledger:admin",
    "loops:control",
    "matview:admin",
    "mcp:admin",
    "mcp:delegate",
    "node:admin",
    "observe:profile",
    "observe:read",
    "ops:admin",
    "query:nl:certify",
    "rbac:approve-elevation",
    "rbac:elevation",
    "record:retire",
    "retention:run",
    "runs:control",
    "scheduler:admin",
    "security:admin",
    "security:audit",
    "security:audit-write",
    "security:check",
    "security:read",
    "service:admin",
    "service:control",
    "service:read",
    "source:approve-query",
    "source:read",
    "stewardship:write",
    "stream:admin",
    "txn:control",
    "udf:admin",
    "webui:admin",
    "work:delegate",
)


def request_context(
    *,
    agent_id: str = TEST_AGENT_ID,
    principal: str | None = None,
    roles: list[str] | None = None,
    scopes: list[str] | None = None,
) -> dict[str, object]:
    """Return explicit, non-personal test authority claims."""

    subject = principal or agent_id
    return {
        "principal": subject,
        "tenant": TEST_TENANT,
        "audience": TEST_AUDIENCE,
        "agent_id": agent_id,
        "roles": list(roles if roles is not None else ["test"]),
        "scopes": list(scopes if scopes is not None else ("*", *NAMED_ACTIONS)),
        "policy_version": TEST_POLICY_VERSION,
        "delegation": [] if subject == agent_id else [subject, agent_id],
    }


def tenant_request_context(tenant: str, **kwargs: object) -> dict[str, object]:
    """Claims for a second verified tenant against the same engine (PY-TWO-TENANTS)."""

    context = request_context(**kwargs)  # type: ignore[arg-type]
    context["tenant"] = tenant
    return context


def bootstrap_context() -> dict[str, object]:
    return request_context(roles=[], scopes=["security:bootstrap"])


def register_commons_agents(
    *agent_ids: str,
    socket_path: str | None = None,
    auth_secret: str | None = None,
    graph: str = "__commons__",
) -> None:
    """Register each agent as an `Agent` identity that reads and writes the commons.

    `graph` names another graph the agents read and write instead of the commons.

    Under a provisioned identity policy an unregistered verified caller is denied
    every graph, and the commons is reached only through an RBAC grant. A served
    test that speaks as a principal other than the suite's System identity
    registers it here first, through the System identity, with the
    `commons-access` role (idempotent: the role and grants collapse duplicates).
    """

    system = SyncMedullaClient.connect(
        socket_path=socket_path or os.environ["GRAPH_SERVICE_SOCKET"],
        auth_secret=auth_secret,
        verified_context=request_context(),
    )
    try:
        role = "commons-access" if graph == "__commons__" else f"graph-access:{graph}"
        system.rbac.add_role(role)
        for action in ("Read", "Write"):
            system.rbac.add_grant(role, {"Graph": graph}, action)
        for agent_id in agent_ids:
            system.consensus.register_identity(
                agent_id,
                "Agent",
                [],
                [role],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
    finally:
        system.close()


#: The connector-pack importer identity the served tests import as
#: (MEDULLA-TYPED-PACKS-R074.1/R074.2).
PACK_ADMIN_AGENT = "service:pack-admin"
#: The ``suite:``-namespaced role carrying the RBAC Admin grant the bind op's
#: ``admin:connector-pack`` capability needs. The namespace is already an
#: allowed signer allowance, so no new signer entry is required.
PACK_ADMIN_CAP_ROLE = "suite:pack-admin-cap"
_provisioned_pack_admins: set[str] = set()


def provision_pack_admin_agent(
    socket_path: str | None = None,
    auth_secret: str | None = None,
    tenant: str | None = None,
) -> str:
    """Provision the connector-pack importer identity the served tests speak as.

    ``ConnectorPack.Import`` refuses a caller that is not a registered identity
    holding ``pack-admin`` (MEDULLA-TYPED-PACKS-R074.1), and the binding and
    the import record name that verified agent id (MEDULLA-TYPED-PACKS-R074.2).
    The bind op additionally needs the ``admin:connector-pack`` admin
    capability, which a non-System identity holds through an RBAC Admin grant.
    This helper registers ``PACK_ADMIN_AGENT`` with the ``pack-admin`` role and
    a role carrying that Admin grant, so served connector-pack tests bind and
    import as a provisioned pack administrator. Idempotent per engine: the
    session engine lives for one pytest worker, and the set is per process. ``tenant``
    names the deployment's own tenant for an engine deployed under another one.
    """
    socket_path = socket_path or os.environ["GRAPH_SERVICE_SOCKET"]
    if socket_path in _provisioned_pack_admins:
        return PACK_ADMIN_AGENT
    system = SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=auth_secret,
        verified_context=(
            tenant_request_context(tenant) if tenant else request_context()
        ),
    )
    try:
        system.rbac.add_role(PACK_ADMIN_CAP_ROLE)
        system.rbac.add_grant(PACK_ADMIN_CAP_ROLE, "All", "Admin", "Allow")
        system.consensus.register_identity(
            PACK_ADMIN_AGENT,
            "Agent",
            [],
            ["pack-admin", PACK_ADMIN_CAP_ROLE],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()
    _provisioned_pack_admins.add(socket_path)
    return PACK_ADMIN_AGENT


def register_administrators(
    *agent_ids: str,
    socket_path: str | None = None,
    auth_secret: str | None = None,
    graph: str = "__commons__",
    teams: tuple[str, ...] = (),
) -> None:
    """Register each agent with the Admin capability, the engine's half of the right to
    administer (MEDULLA-IDENTITY-R945). It reads and writes `graph` like any member."""
    with SyncMedullaClient.connect(
        socket_path=socket_path or os.environ["GRAPH_SERVICE_SOCKET"],
        auth_secret=auth_secret,
        verified_context=request_context(),
    ) as system:
        role = "commons-access" if graph == "__commons__" else f"graph-access:{graph}"
        for name in (role, PACK_ADMIN_CAP_ROLE):
            system.rbac.add_role(name)
        for action in ("Read", "Write"):
            system.rbac.add_grant(role, {"Graph": graph}, action)
        system.rbac.add_grant(PACK_ADMIN_CAP_ROLE, "All", "Admin", "Allow")
        for agent_id in agent_ids:
            system.consensus.register_identity(
                agent_id,
                "Agent",
                sorted(teams),
                [role, PACK_ADMIN_CAP_ROLE],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )


def person_session(person: str, *teams: str) -> SyncMedullaClient:
    """A client of ``person`` in a session of their own, who holds the Admin capability.
    ``teams``: the teams the administrator registers the person in.

    What a person decides (an approval, a review, a policy bind) the engine takes from
    the verified caller only (MEDULLA-IDENTITY-R760.39), so a served test
    signs in as them.
    """
    register_administrators(person, teams=teams)
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name="__commons__",
        verified_context=request_context(agent_id=person),
    )


def strict_server_env(
    state_dir: str, *, auth_secret: str, persist_dir: str | None = None
) -> dict[str, str]:
    """`persist_dir` is OPTIONAL and keyword-only, defaulting to unset, so every
    existing caller of this helper keeps its exact current behavior.

    `main.rs` refuses to start without a durable-state directory (`error: the
    served engine requires an externally configured durable-state
    directory`) — `start_medulla_server` below was written before
    that gate existed and never grew a `--persist-dir`/`GRAPH_SERVICE_
    PERSIST_DIR` of its own, so the shared session-scoped engine silently
    failed to bind its socket and every test in the session hung on a
    `FileNotFoundError` racing a server that never started, with the real
    cause sitting unread in the subprocess's captured stderr. Fixed at that
    ONE call site (which now passes `persist_dir` explicitly); every OTHER
    caller of this helper is unchanged.
    """
    env = {
        "GRAPH_SERVICE_AUTH_SECRET": auth_secret,
        # Explicit, deliberate opt-out of the MANDATORY-OIDC posture (secure
        # by default since 2026-07-22 — see auth.rs's `require_oidc()`). This
        # test suite deliberately exercises the plain `eg2.` HMAC-envelope
        # protocol (no Keycloak/OIDC provider is available in CI), which is
        # exactly the documented local/dev use case for this opt-out. A
        # dedicated end-to-end proof that the REAL default (this var unset)
        # refuses to start, and that this opt-out genuinely restores the
        # legacy behavior, lives in test_auth_enforcement.py.
        "MEDULLA_REQUIRE_OIDC": "false",
        "MEDULLA_AUDIENCE": TEST_AUDIENCE,
        "MEDULLA_TENANT": TEST_TENANT,
        "MEDULLA_POLICY_VERSION": TEST_POLICY_VERSION,
        "MEDULLA_SECURITY_STATE_DIR": state_dir,
        # NE-247: the SCOPED registry shape. See TEST_SIGNER_ALLOWED_ROLES above.
        "MEDULLA_SIGNER_KEYS_JSON": json.dumps(
            {
                TEST_AGENT_ID: {
                    "key": TEST_SIGNER_KEY,
                    "allowed_roles": TEST_SIGNER_ALLOWED_ROLES,
                    "may_grant_system": True,
                }
            }
        ),
    }
    if persist_dir is not None:
        env["GRAPH_SERVICE_PERSIST_DIR"] = persist_dir
    return env


def find_server_binary() -> str | None:
    """Locate an already-built `full`-featured `medulla-server`.

    A validated `MEDULLA_TEST_BINARY` (see `_prebuilt_test_binary`)
    wins outright. Otherwise checks, in order: `$CARGO_TARGET_DIR` (this
    worktree's own isolated build, per the repo's `.cargo/config.toml` -- never
    a target dir shared with another worktree), the repo-relative
    `target-isolated` that config file defaults to, then the legacy `target`
    layout a plain `cargo build` (with no override at all) would use. Never
    triggers a build itself -- the session fixture (or a prior manual build)
    already paid that cost for the SAME `full` feature set every caller of this
    helper needs. A module that spawns its own server subprocess directly
    (rather than going through the session fixture's own `cargo run`, which
    always lands wherever `CARGO_TARGET_DIR` points) MUST use this instead of a
    hardcoded `target/debug/...` path -- the committed `.cargo/config.toml`
    defaults every build in this repo to `target-isolated`, so a hardcoded
    `target/debug` path never resolves in an ordinary checkout, not just a
    multi-worktree host that also exports the env var.
    """
    prebuilt = _prebuilt_test_binary()
    if prebuilt is not None:
        # The binary the session engine runs is the one every dedicated server
        # runs too: a `release/` candidate below can be any other build that
        # happens to share the target dir.
        return prebuilt
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
    candidates = []
    target_dir_env = os.environ.get("CARGO_TARGET_DIR")
    if target_dir_env:
        candidates.append(os.path.join(target_dir_env, "release", "medulla-server"))
        candidates.append(os.path.join(target_dir_env, "debug", "medulla-server"))
    candidates += [
        os.path.join(root, "target-isolated", "release", "medulla-server"),
        os.path.join(root, "target-isolated", "debug", "medulla-server"),
        os.path.join(root, "target", "release", "medulla-server"),
        os.path.join(root, "target", "debug", "medulla-server"),
    ]
    for candidate in candidates:
        if os.path.isfile(candidate):
            return candidate
    from medulla.server_binary import (
        ServerBinaryNotFoundError,
        resolve_server_binary,
    )

    try:
        return resolve_server_binary()
    except ServerBinaryNotFoundError:
        return None


def _prebuilt_test_binary() -> str | None:
    """Return a validated `MEDULLA_TEST_BINARY` path, or ``None``.

    BUG-045: the pytest pre-push gate previously ALWAYS paid for a `cargo build` +
    `cargo run` of the full-featured engine here, on top of the separate ~41-minute
    PEP 517 `maturin`/`full,ast-extended`/`-C lto=thin -C codegen-units=1` release
    build `uv run --all-extras` triggers just to install this package (a build whose
    OUTPUT this fixture never even uses — it always built and ran its own copy). A
    caller that already has a matching binary (a prior `cargo build --features full`
    in this same checkout, or a CI artifact) can point `MEDULLA_TEST_BINARY`
    at it to skip the Cargo build+run entirely. Optional
    `MEDULLA_TEST_BINARY_SHA256` verifies its integrity the same way the
    exact-artifact certification tests already do
    (`release_campaigns/test_fault_restart.py`,
    `test_multimodal.py`) — unset ⇒ no digest check, just an
    executable-file check. Unset/invalid/missing ⇒ ``None`` and the caller falls
    back to today's cargo build+run, unchanged.
    """

    binary = str(os.environ.get("MEDULLA_TEST_BINARY", "") or "").strip()
    if not binary:
        return None
    path = os.path.abspath(binary)
    if not os.path.isfile(path):
        return None
    mode = os.stat(path).st_mode
    if not mode & stat.S_IXUSR:
        return None
    digest = str(os.environ.get("MEDULLA_TEST_BINARY_SHA256", "") or "").strip()
    if digest:
        hasher = hashlib.sha256()
        with open(path, "rb") as handle:
            for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                hasher.update(chunk)
        if hasher.hexdigest() != digest.lower():
            return None
    return path


#: Ceiling, in seconds, on a spawned engine reaching a state: accepting
#: connections after start, or exiting after SIGTERM. The fast path returns as
#: soon as the state is reached (tens of milliseconds on an idle host), and a
#: server that exits early fails at once with its own output, so the ceiling is
#: only ever paid by a genuinely stuck server. It is generous because the suite
#: runs a debug `full` binary under xdist on shared build hosts, where a fixed
#: 5 s budget failed healthy servers at a load average of ~40.
SERVER_TIMEOUT_ENV = "MEDULLA_TEST_SERVER_TIMEOUT"
_DEFAULT_SERVER_TIMEOUT = 120.0
_OUTPUT_TAIL_BYTES = 8192


def server_timeout() -> float:
    """The start/stop ceiling for a spawned engine (`$SERVER_TIMEOUT_ENV`)."""

    raw = os.environ.get(SERVER_TIMEOUT_ENV, "").strip()
    return float(raw) if raw else _DEFAULT_SERVER_TIMEOUT


def spawn_server(
    command: list[str], *, env: dict[str, str], log_path: Path, cwd: str | None = None
) -> subprocess.Popen:
    """Start an engine with its output in `log_path`, never an unread pipe.

    A long-lived server writing into a pipe nobody drains blocks once the pipe
    buffer fills; the file keeps the output for the failure messages below.
    """

    with open(log_path, "wb") as log:
        return subprocess.Popen(command, cwd=cwd, env=env, stdout=log, stderr=log)


def _socket_accepts(socket_path: str) -> bool:
    probe = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        probe.connect(socket_path)
    except OSError:
        return False
    finally:
        probe.close()
    return True


def _server_output(process: subprocess.Popen, log_path: Path | None) -> str:
    """What a stopped server wrote: its log tail, or its captured pipes."""

    if log_path is not None:
        data = log_path.read_bytes() if log_path.exists() else b""
        return f"output ({log_path}):\n" + data[-_OUTPUT_TAIL_BYTES:].decode(
            "utf-8", "replace"
        )
    try:
        out, err = process.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        return "output unavailable: the server did not exit after SIGKILL"
    return f"stdout={out!r}\nstderr={err!r}"


def wait_for_server(
    process: subprocess.Popen,
    socket_path: str,
    *,
    name: str,
    log_path: Path | None = None,
) -> None:
    """Block until the engine at `socket_path` accepts a connection.

    Readiness is a successful `connect()`, not the socket file existing (the
    file appears at `bind`, before `listen`). Fails the test with the server's
    own output if it exits first or the `server_timeout()` ceiling passes.
    """

    timeout = server_timeout()
    deadline = time.monotonic() + timeout
    while not _socket_accepts(socket_path):
        if process.poll() is not None:
            pytest.fail(
                f"{name} exited with code {process.returncode} before accepting "
                f"connections on {socket_path}\n{_server_output(process, log_path)}"
            )
        if time.monotonic() >= deadline:
            process.kill()
            process.wait()
            pytest.fail(
                f"{name} did not accept connections on {socket_path} within "
                f"{timeout:g}s (${SERVER_TIMEOUT_ENV} raises the ceiling)\n"
                f"{_server_output(process, log_path)}"
            )
        time.sleep(0.05)


def stop_server(
    process: subprocess.Popen, *, name: str, log_path: Path | None = None
) -> None:
    """SIGTERM, then a bounded wait; a server that ignores it is killed and
    reported rather than hanging the session until pytest-timeout fires."""

    if process.poll() is not None:
        return
    timeout = server_timeout()
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
        pytest.fail(
            f"{name} did not exit within {timeout:g}s of SIGTERM\n"
            f"{_server_output(process, log_path)}"
        )


def selection_needs_engine(items) -> bool:
    """Whether a test selection needs the shared session engine.

    Exact-artifact certification owns and restarts its supplied binary, and
    static contract tests (`no_engine`) need no engine at all.
    """

    return not items or not all(
        item.get_closest_marker("exact_artifact") is not None
        or item.get_closest_marker("no_engine") is not None
        for item in items
    )


def _is_static_item(item) -> bool:
    return (
        item.get_closest_marker("exact_artifact") is not None
        or item.get_closest_marker("no_engine") is not None
    )


def _build_features() -> frozenset[str] | None:
    """The optional features of the tested binary, or None when there is no binary."""

    binary = find_server_binary()
    if binary is None:
        return None
    told = subprocess.run(
        [binary, "--build-features"],
        capture_output=True,
        text=True,
        timeout=60,
        check=True,
    )
    return frozenset(told.stdout.split())


def _select_by_feature(config, items) -> None:
    """Leave out the tests for a build that the tested binary is not.

    A test marked `engine_feature("name")` proves what a build with the feature does,
    one marked `engine_feature("name", present=False)` how a build without it refuses.
    Each binary has exactly one of the two sides. Without a binary all of them
    stay, so that a missing binary shows.
    """

    marked = [item for item in items if item.get_closest_marker("engine_feature")]
    features = _build_features() if marked else None
    if features is None:
        return

    def fits(item) -> bool:
        return all(
            (mark.args[0] in features) == mark.kwargs.get("present", True)
            for mark in item.iter_markers("engine_feature")
        )

    left_out = [item for item in marked if not fits(item)]
    items[:] = [item for item in items if item not in left_out]
    config.hook.pytest_deselected(items=left_out)


def _select_shard(config, items) -> None:
    """Keep the tests of this shard. Taken from the environment of the collecting
    process, so that a pytest run that a test starts is no shard itself."""

    shard = os.environ.pop("MEDULLA_TEST_SHARD", None)
    if not shard:
        return
    durations: dict = {}
    durations_path = os.environ.get("MEDULLA_SHARD_DURATIONS")
    if durations_path:
        try:
            loaded = json.loads(Path(durations_path).read_text())
            if isinstance(loaded, dict):
                durations = loaded
        except (OSError, json.JSONDecodeError):
            durations = {}
    import validate

    index_text, _, total_text = shard.partition("/")
    index, total = int(index_text), int(total_text)
    nodeids = [item.nodeid for item in items]
    plan = set(validate.shard_plan(durations, index, total, fallback_nodes=nodeids))
    kept = [item for item in items if item.nodeid in plan]
    deselected = [item for item in items if item.nodeid not in plan]
    items[:] = kept
    config.hook.pytest_deselected(items=deselected)


def pytest_collection_modifyitems(config, items):
    """Pull the shared engine in per test, not for the whole session.

    The engine fixture used to be session-autouse, so one engine-needing test in
    a selection made the fixture start the engine for every selected test, and
    when the engine could not start (no build host, no prebuilt binary) every
    static `no_engine` test errored at setup with it. Now only the tests that are
    not static request it; a static test that names the fixture itself still gets
    it, exactly as before.

    MEDULLA-CONTRACT-R083.4: with `MEDULLA_TEST_SHARD=i/n` set (and optionally
    `MEDULLA_SHARD_DURATIONS` naming a recorded-durations file), the selection
    keeps only the shard's tests: the deterministic plan of
    `scripts/validate.py::shard_plan` (longest-processing-time over recorded
    durations; without them, a stable round-robin split of the collected node
    ids). Every test lands in exactly one shard across `n` hosts, and the
    plan is stable across runs.
    """

    recorder = config.pluginmanager.get_plugin(SUITE_RECORDER)
    if recorder is not None:
        recorder.collected(items)
    _select_by_feature(config, items)
    _select_shard(config, items)
    if recorder is not None:
        recorder.selected(items)
    for item in items:
        names = getattr(item, "fixturenames", None)
        if (
            names is not None
            and not _is_static_item(item)
            and "start_medulla_server" not in names
        ):
            names.insert(0, "start_medulla_server")


# ---------------------------------------------------------------------------
# MEDULLA-CONTRACT-R083.3 / R083.4 capture: the method log, the fixture
# costs. Both are inert unless `scripts/validate.py full` sets their
# directories, so a normal suite run pays nothing and changes nothing.
# ---------------------------------------------------------------------------

SUITE_RECORDER = "medulla-suite-recorder"
_METHOD_LOG_HANDLE = None
_CURRENT_NODEID: str | None = None
_FIXTURE_COSTS: dict | None = None
_SEND_PATCHER = None


@pytest.hookimpl(hookwrapper=True)
def pytest_runtest_protocol(item):
    """Name the test every captured engine method belongs to."""

    global _CURRENT_NODEID
    _CURRENT_NODEID = item.nodeid
    try:
        yield
    finally:
        _CURRENT_NODEID = None


@pytest.hookimpl(hookwrapper=True)
def pytest_fixture_setup(fixturedef, request):
    """Time every fixture setup this relay sees.

    pytest 9 resolves session-scoped fixtures at the Session node, whose
    hook relay does not carry a directory conftest's wrapper, so this hook
    sees the function-scoped setups only: the session engine fixture times
    itself (``_record_session_engine_cost``).
    """

    if _FIXTURE_COSTS is None:
        yield
        return
    started = time.monotonic()
    yield
    elapsed = time.monotonic() - started
    record = _FIXTURE_COSTS.setdefault(fixturedef.argname, {"seconds": 0.0, "count": 0})
    record["seconds"] += elapsed
    record["count"] += 1


def _record_session_engine_cost(started: float) -> None:
    """The session engine's startup cost, recorded where it is paid.

    pytest 9 resolves session-scoped fixtures at the Session node, whose
    hook relay does not carry a directory conftest's ``pytest_fixture_setup``
    wrapper, so the generic fixture-cost hook never sees this fixture: the
    fixture times itself instead (MEDULLA-CONTRACT-R083.4). The cost covers
    everything from the fixture's start to its first yield — the binary
    resolution, the spawn, the wait for the accepting socket, and the
    bootstrap identity.
    """

    if _FIXTURE_COSTS is None:
        return
    record = _FIXTURE_COSTS.setdefault(
        "start_medulla_server", {"seconds": 0.0, "count": 0}
    )
    record["seconds"] += time.monotonic() - started
    record["count"] += 1


@pytest.hookimpl(wrapper=True)
def pytest_runtest_makereport(item, call):
    """A failure keeps what its servers wrote: their files go with the run."""
    report = yield
    if report.failed:
        root = item.config._tmp_path_factory.getbasetemp()
        if told := suite_results.server_output(root, call.start):
            report.sections.append((suite_results.LOG_SECTION, told))
    return report


def _register_suite_recorder(config) -> None:
    """Record a part of the hosted suite (MEDULLA-SDLC-R033.4) when CI asks for it."""

    directory = os.environ.get(suite_results.ENVIRONMENT)
    if not directory:
        return
    shard = os.environ.get("MEDULLA_TEST_SHARD", "")
    recorder = suite_results.Recorder(config, Path(directory), shard)
    config.pluginmanager.register(recorder, SUITE_RECORDER)
    if hasattr(config, "workerinput") or not config.getoption("numprocesses", None):
        del os.environ[suite_results.ENVIRONMENT]


def pytest_configure(config):
    """Install the capture hooks this run asked for (R083.3, R083.4)."""

    global _METHOD_LOG_HANDLE, _FIXTURE_COSTS
    _register_suite_recorder(config)
    method_dir = os.environ.get("MEDULLA_METHOD_LOG_DIR")
    if method_dir:
        directory = Path(method_dir)
        directory.mkdir(parents=True, exist_ok=True)
        _METHOD_LOG_HANDLE = open(
            directory / f"methods-{os.getpid()}.jsonl", "a", buffering=1
        )
        _install_method_recorder()
    fixture_dir = os.environ.get("MEDULLA_FIXTURE_COST_DIR")
    if fixture_dir:
        directory = Path(fixture_dir)
        directory.mkdir(parents=True, exist_ok=True)
        _FIXTURE_COSTS = {}
        config.medulla_fixture_cost_dir = directory


def pytest_unconfigure(config):
    """Write this worker's fixture-cost totals (R083.4)."""

    if _SEND_PATCHER is not None:
        _SEND_PATCHER.stop()
    if _FIXTURE_COSTS is None:
        return
    directory = getattr(config, "medulla_fixture_cost_dir", None)
    if directory is not None:
        Path(directory).mkdir(parents=True, exist_ok=True)
        (directory / f"fixtures-{os.getpid()}.json").write_text(
            json.dumps(_FIXTURE_COSTS, indent=1, sort_keys=True)
        )


def _install_method_recorder():
    """Wrap the client send seam: every served method lands in the log.

    The engine serves no per-method log line, so the capture records each
    served method where every served call passes: `MedullaClient._send`.
    The sync client delegates to the async one, so one wrap covers both.
    """

    from unittest.mock import patch

    from medulla.client import MedullaClient

    original = MedullaClient._send

    async def _recording_send(self, method, *args, **kwargs):
        if _METHOD_LOG_HANDLE is not None and _CURRENT_NODEID is not None:
            _METHOD_LOG_HANDLE.write(
                json.dumps({"nodeid": _CURRENT_NODEID, "method": method}) + "\n"
            )
        return await original(self, method, *args, **kwargs)

    # mock.patch.object, not an assignment: mypy refuses a method assignment
    # on a class, and the recorder is installed once per worker at configure
    # time and stopped at unconfigure time.
    global _SEND_PATCHER
    _SEND_PATCHER = patch.object(MedullaClient, "_send", _recording_send)
    _SEND_PATCHER.start()


@pytest.fixture(scope="session")
def start_medulla_server(request, tmp_path_factory):
    started = time.monotonic()
    # When no selected test needs the shared engine (see
    # `selection_needs_engine`: exact_artifact / no_engine only), never
    # start (or implicitly Cargo-build) the shared engine.
    if not selection_needs_engine(getattr(request.session, "items", ())):
        _record_session_engine_cost(started)
        yield None
        return
    rust_dir = os.path.join(os.path.dirname(__file__), "..")
    rust_dir = os.path.abspath(rust_dir)
    runtime_dir = tmp_path_factory.mktemp("medulla-runtime")
    socket_path = str(runtime_dir / "engine.sock")
    log_path = runtime_dir / "engine.log"
    state_dir = str(runtime_dir / "security")
    persist_dir = str(runtime_dir / "persist")
    os.makedirs(persist_dir, exist_ok=True)
    # Real secret so the suite exercises the HMAC auth path end-to-end
    # (an empty secret makes the server refuse to start by design).
    auth_secret = "test-medulla-secret"
    # Both branches independently found the same defect: `main.rs` exits(2)
    # before opening the listener when no durable-state dir is configured, so the
    # shared session engine silently never started and every dependent test failed
    # at fixture setup. Taking the parameterized form: it is keyword-only and
    # defaults to unset (so every other caller is byte-identical), and unlike the
    # alternative it also CREATES the directory rather than only naming it.
    server_env = strict_server_env(
        state_dir, auth_secret=auth_secret, persist_dir=persist_dir
    )
    # Obviously-non-secret test key material (see the `ENCRYPTION_KEY_ENV` doc in
    # `crates/medulla-kernel/src/crypto.rs`: "any length; hashed to 32 bytes").
    # Configuring a `persist_dir` above turns on durable multi-op transactions, which
    # refuse to start without this key (`server/handlers/txn/receipts.rs`); this is the
    # ONLY `strict_server_env` call site that passes `persist_dir`, so no other caller
    # is affected. Respects a value a caller already exported instead of clobbering it.
    # The change feed keeps 4096 events per graph (knob `cdc.ring_events`), so the
    # served change-feed tests can push a cursor out of the window with a bounded
    # number of commits (MEDULLA-ENGINE-PARITY-R015.1).
    # The disposable PostgreSQL source is a loopback endpoint the engine may dial.
    server_env["MEDULLA_FEDERATION_ALLOW"] = ",".join(
        part
        for part in (os.environ.get("MEDULLA_FEDERATION_ALLOW", ""), allowed_endpoint())
        if part
    )
    server_env.setdefault("MEDULLA_CDC_RING_EVENTS", "4096")
    server_env.setdefault(
        "MEDULLA_ENCRYPTION_KEY",
        os.environ.get("MEDULLA_ENCRYPTION_KEY", "test-medulla-encryption-key"),
    )

    # The rerank seam binds its model from server configuration once per process:
    # the deterministic lexical-overlap model, which scores a query against each
    # candidate's text without a semantic artifact.
    server_env.setdefault("MEDULLA_RETRIEVAL_RERANKER_MODEL", "builtin:lexical-overlap")
    # Stored summaries and the query text share one deterministic embedding space.
    server_env.setdefault("MEDULLA_UQL_TEXT_EMBEDDER", "hash")
    # The pinned tiny test encoders, one per modality, loaded at startup
    # (MEDULLA-FEDERATED-QUERY-R039.1.6).
    server_env.setdefault(
        "MEDULLA_EMBEDDING_ENCODER_DIR",
        str(Path(__file__).resolve().parent / "retrieval" / "fixtures" / "encoders"),
    )

    if os.path.exists(socket_path):
        os.remove(socket_path)

    print("Starting medulla-server...")
    prebuilt = _prebuilt_test_binary()
    if prebuilt is not None:
        print(f"Using pre-built MEDULLA_TEST_BINARY: {prebuilt}")
        command = [prebuilt, "--socket-path", socket_path]
    else:
        # Build with `full` (= compute + server): the suite exercises the finance,
        # datascience, reasoning AND ast (ParseFiles/IndexRepository) domains, which
        # a `server`-only build compiles out — every such test would otherwise fail
        # with "Method not available in this server build".
        subprocess.run(
            ["cargo", "build", "--features", "full"], cwd=rust_dir, check=False
        )
        command = [
            "cargo",
            "run",
            "--features",
            "full",
            "--bin",
            "medulla-server",
            "--",
            "--socket-path",
            socket_path,
        ]

    process = spawn_server(
        command,
        cwd=rust_dir,
        env={
            **os.environ,
            **server_env,
        },
        log_path=log_path,
    )
    # A cold `cargo run` still pays a full relink of this crate's large
    # `full`-feature binary even when nothing needs recompiling (observed
    # ~40s on a loaded build host), which `server_timeout()` covers.
    wait_for_server(process, socket_path, name="session engine", log_path=log_path)

    os.environ["GRAPH_SERVICE_SOCKET"] = socket_path
    os.environ.update(server_env)

    bootstrap = SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=auth_secret,
        verified_context=bootstrap_context(),
    )
    try:
        bootstrap.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        bootstrap.close()

    _record_session_engine_cost(started)
    yield process

    stop_server(process, name="session engine", log_path=log_path)
    if os.path.exists(socket_path):
        os.remove(socket_path)


def _start_engine(shared_dir: Path, name: str, extra_env: dict[str, str] | None = None):
    """Start one engine process over `shared_dir`; return (process, socket, log path).

    Each engine has its own request socket and host identity (`MEDULLA_NODE_ID`);
    `extra_env` is added to the strict test environment.
    """

    persist_dir = shared_dir / "persist"
    persist_dir.mkdir(parents=True, exist_ok=True)
    rust_dir = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
    runtime_dir = shared_dir / f"engine-{name}"
    runtime_dir.mkdir(parents=True, exist_ok=True)
    socket_path = str(runtime_dir / "engine.sock")
    log_path = runtime_dir / "engine.log"
    env = strict_server_env(
        str(shared_dir / "security"),
        auth_secret="test-medulla-secret",
        persist_dir=str(persist_dir),
    )
    env.setdefault("MEDULLA_ENCRYPTION_KEY", "test-medulla-encryption-key")
    env["MEDULLA_NODE_ID"] = f"engine-{name}"
    env.update(extra_env or {})
    prebuilt = _prebuilt_test_binary()
    if prebuilt is not None:
        command = [prebuilt, "--socket-path", socket_path]
    else:
        command = [
            "cargo", "run", "--features", "full", "--bin",
            "medulla-server", "--", "--socket-path", socket_path,
        ]  # fmt: skip
    process = spawn_server(
        command, cwd=rust_dir, env={**os.environ, **env}, log_path=log_path
    )
    return process, socket_path, log_path


class SoloEngine(NamedTuple):
    """One engine started by `spawn_one_engine`: its client, process id and socket."""

    client: SyncMedullaClient
    pid: int
    socket_path: str


@contextlib.contextmanager
def spawn_one_engine(shared_dir, extra_env: dict[str, str] | None = None):
    """Start one engine with `extra_env` added; yield its client and process id."""

    process, socket_path, log_path = _start_engine(Path(shared_dir), "solo", extra_env)
    client = None
    try:
        wait_for_server(process, socket_path, name="engine solo", log_path=log_path)
        # The secret this engine was started with; without the session engine none is
        # set.
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret="test-medulla-secret",
            verified_context=request_context(),
        )
        yield SoloEngine(client, process.pid, socket_path)
    finally:
        if client is not None:
            client.close()
        stop_server(process, name="engine solo", log_path=log_path)


@contextlib.contextmanager
def second_tenant_engine(shared_dir, tenant: str):
    """One engine deployed under `tenant`, with its identity store provisioned.

    A fresh deployment holds no identities, and every data-path check refuses
    an unprovisioned policy (`require_provisioned_policy`: "a provisioned
    identity/RBAC policy is required"), so a test that deploys its own engine
    runs the same first-admin step the session engine runs at startup: it
    registers the suite's System identity under the deployment's own tenant.
    Callers then speak to it with that tenant's claims (the deployment-binding
    boundary refuses any other tenant on this engine).
    """
    with spawn_one_engine(shared_dir, {"MEDULLA_TENANT": tenant}) as engine:
        bootstrap = SyncMedullaClient.connect(
            socket_path=engine.socket_path,
            auth_secret="test-medulla-secret",
            verified_context=tenant_request_context(
                tenant, roles=[], scopes=["security:bootstrap"]
            ),
        )
        try:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            bootstrap.close()
        yield engine


@pytest.fixture(scope="module", autouse=True)
def dedicated_engine(request, tmp_path_factory):
    """A module that needs its own engine environment gets its own engine.

    A module names the environment its engine needs (a connector gateway, outbound
    allow-list entries, tuned knobs) by defining a module-scoped ``engine_env`` fixture
    that returns a dict. The suite then starts one engine with that environment for the
    module and points ``GRAPH_SERVICE_SOCKET`` at it for the module's duration only. The
    shared session engine never sees the variables, so what a test observes cannot
    depend on which modules a worker collected or ran first. A module with no
    ``engine_env`` uses the session engine unchanged.
    """
    try:
        env = request.getfixturevalue("engine_env")
    except pytest.FixtureLookupError as error:
        # A module that defines the fixture over one that does not exist asked for its
        # own engine: running it on the shared engine would hide that.
        if any(fixture.argname == "engine_env" for fixture in error.fixturestack):
            raise
        yield None
        return
    request.getfixturevalue("start_medulla_server")
    shared = tmp_path_factory.mktemp("dedicated-engine")
    defaults = {
        "MEDULLA_CDC_RING_EVENTS": "4096",
        "MEDULLA_RETRIEVAL_RERANKER_MODEL": "builtin:lexical-overlap",
        "MEDULLA_UQL_TEXT_EMBEDDER": "hash",
        "MEDULLA_EMBEDDING_ENCODER_DIR": str(
            Path(__file__).resolve().parent / "retrieval" / "fixtures" / "encoders"
        ),
    }
    process, socket_path, log_path = _start_engine(
        shared, "dedicated", {**defaults, **env}
    )
    try:
        wait_for_server(
            process, socket_path, name="dedicated engine", log_path=log_path
        )
        bootstrap = SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret="test-medulla-secret",
            verified_context=bootstrap_context(),
        )
        try:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            bootstrap.close()
        with pytest.MonkeyPatch.context() as patch:
            patch.setenv("GRAPH_SERVICE_SOCKET", socket_path)
            yield process
    finally:
        stop_server(process, name="dedicated engine", log_path=log_path)


@pytest.fixture
def small_frame_engine(tmp_path):
    """One engine whose request frame cap is 1 MiB (`MEDULLA_MAX_REQUEST_BYTES`).

    A spawned engine holds no identities, so it runs the same first-admin
    step the session engine runs at startup (the chunked-write path requires
    the provisioned policy, like every other data-path check).
    """
    with spawn_one_engine(
        tmp_path, {"MEDULLA_MAX_REQUEST_BYTES": str(1 << 20)}
    ) as engine:
        bootstrap = SyncMedullaClient.connect(
            socket_path=engine.socket_path,
            auth_secret="test-medulla-secret",
            verified_context=bootstrap_context(),
        )
        try:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            bootstrap.close()
        yield engine


@pytest.fixture(scope="session")
def _provisioned_postgres():
    """One PostgreSQL server per test process, provisioned from the ``test`` extra's
    wheel with no container runtime (`tests/_postgres_server.py`)."""
    with provisioned_postgres() as server:
        yield server


@pytest.fixture
def outside_postgres_dsn(request) -> str:
    """The DSN of the outside PostgreSQL server the test environment provides
    (MEDULLA-ENGINE-PARITY-R019.3): the one `MEDULLA_TEST_POSTGRES_DSN` names, else the
    server this process provisions under its own temp dir. Never a skip."""
    dsn = os.environ.get("MEDULLA_TEST_POSTGRES_DSN")
    if dsn:
        return dsn
    return request.getfixturevalue("_provisioned_postgres").dsn


@pytest.fixture
def clean_graph() -> Iterator[SyncMedullaClient]:
    """A client of the emptied default graph, closed after the test.

    Each client owns an event loop and a socket: one left open per test runs a long
    session past the 1024 descriptors ``select()`` can wait on."""
    socket_path = os.environ.get("GRAPH_SERVICE_SOCKET")
    assert socket_path is not None
    client = SyncMedullaClient.connect(
        socket_path=socket_path,
        verified_context=request_context(),
    )
    try:
        _clear(client, socket_path)
        yield client
    finally:
        client.close()


def _clear(client: SyncMedullaClient, socket_path: str) -> None:
    """Empty the default graph, as a holder of every marking an earlier test registered:
    nobody clears rows whose markings they do not hold."""
    asked = {"label": "Marking", "after": None, "limit": 1_000}
    answer = client._send("GetNodesByLabel", asked)
    markings = [str(row[0]) for row in answer]
    if not markings:
        client.graph.clear()
        return
    holder = SyncMedullaClient.connect(
        socket_path=socket_path,
        verified_context=request_context(scopes=["*", *markings]),
    )
    try:
        holder.graph.clear()
    finally:
        holder.close()


@pytest.fixture
def load_script(monkeypatch):
    """Load ``scripts/<name>.py`` as a fresh module for one test.

    The module is registered in ``sys.modules`` under ``name`` (dataclasses and
    ``multiprocessing`` pickling resolve it there) only for the test's
    duration; ``monkeypatch`` removes or restores the entry afterwards, so no
    loaded module or its monkeypatched state leaks into another test.
    """

    def load(name: str):
        path = Path(__file__).resolve().parents[1] / "scripts" / f"{name}.py"
        spec = importlib.util.spec_from_file_location(name, path)
        assert spec is not None and spec.loader is not None
        module = importlib.util.module_from_spec(spec)
        monkeypatch.setitem(sys.modules, name, module)
        spec.loader.exec_module(module)
        return module

    return load
