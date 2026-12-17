"""Start the packaged medulla-server, write one node, read it back, stop it.

Run with the Python of the venv the wheel is installed in. Prints one line per step
and exits non-zero on the first failure. Uses only a loopback TCP port and temporary
directories; the shared secret is made here and never leaves the process environment.
"""

import json
import os
import secrets
import socket
import subprocess
import tempfile
import time
from pathlib import Path

from medulla.client import SyncMedullaClient
from medulla.server_binary import resolve_server_binary

AGENT = "service:winvm-smoke"
KEY = secrets.token_hex(16)
SECRET = secrets.token_hex(32)
AUDIENCE, TENANT, POLICY = "medulla-smoke", "tenant:smoke", "policy:smoke"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main():
    work = Path(tempfile.mkdtemp(prefix="medulla-smoke-"))
    port = free_port()
    env = {
        **os.environ,
        "GRAPH_SERVICE_AUTH_SECRET": SECRET,
        "MEDULLA_REQUIRE_OIDC": "false",
        "MEDULLA_AUDIENCE": AUDIENCE,
        "MEDULLA_TENANT": TENANT,
        "MEDULLA_POLICY_VERSION": POLICY,
        "MEDULLA_SECURITY_STATE_DIR": str(work / "security"),
        "GRAPH_SERVICE_PERSIST_DIR": str(work / "data"),
        "MEDULLA_SIGNER_KEYS_JSON": json.dumps(
            {
                AGENT: {
                    "key": KEY,
                    "allowed_roles": ["commons-access"],
                    "may_grant_system": True,
                }
            }
        ),
    }
    (work / "security").mkdir()
    (work / "data").mkdir()
    log = open(work / "server.log", "wb")
    command = [resolve_server_binary(), "--tcp-addr", f"127.0.0.1:{port}"]
    if os.name != "nt":
        command += ["--socket-path", str(work / "s.sock")]
    proc = subprocess.Popen(command, env=env, stdout=log, stderr=log, cwd=work)
    try:
        deadline = time.time() + 60
        while time.time() < deadline:
            if proc.poll() is not None:
                raise SystemExit(
                    f"server exited early: {(work / 'server.log').read_text()[-800:]}"
                )
            try:
                socket.create_connection(("127.0.0.1", port), 1).close()
                break
            except OSError:
                time.sleep(0.3)
        else:
            raise SystemExit("server did not listen")
        print("server-listening", port)
        ctx = {
            "principal": AGENT,
            "tenant": TENANT,
            "audience": AUDIENCE,
            "agent_id": AGENT,
            "roles": ["test"],
            "scopes": ["*"],
            "policy_version": POLICY,
            "delegation": [],
        }
        boot = dict(ctx, roles=[], scopes=["security:bootstrap"])
        first = SyncMedullaClient.connect(
            tcp_addr=f"127.0.0.1:{port}", auth_secret=SECRET, verified_context=boot
        )
        try:
            first.consensus.bootstrap_system_identity(
                agent_id=AGENT, signer_id=AGENT, signer_key=KEY
            )
        finally:
            first.close()
        print("identity-bootstrapped")
        client = SyncMedullaClient.connect(
            tcp_addr=f"127.0.0.1:{port}", auth_secret=SECRET, verified_context=ctx
        )
        try:
            client.nodes.add("smoke:hello", {"type": "Greeting", "text": "hi"})
            got = client.nodes.properties("smoke:hello")
            print("roundtrip", got)
            assert client.nodes.has("smoke:hello") is True
            assert got and got.get("text") == "hi", got
        finally:
            client.close()
    finally:
        proc.terminate()
        try:
            proc.wait(10)
        except subprocess.TimeoutExpired:
            proc.kill()
    print("server-stopped")


if __name__ == "__main__":
    main()
