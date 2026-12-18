"""Start the packaged server, write, stop, start again, read (R070.10).

Run with the Python of the environment the wheel is installed in, from a neutral
directory. It uses only a loopback TCP port and temporary directories; the shared secret
and the signer key are made here and stay in the process environment. It prints one line
per step and exits non-zero at the first failure, naming the step.
"""

from __future__ import annotations

import json
import os
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from medulla.client import SyncMedullaClient
from medulla.server_binary import resolve_server_binary

AGENT = "service:release-smoke"
NEW_GROUP = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
KEY = secrets.token_hex(16)
SECRET = secrets.token_hex(32)
AUDIENCE, TENANT, POLICY = "medulla-smoke", "tenant:smoke", "policy:smoke"
CONTEXT: dict[str, object] = {
    "principal": AGENT,
    "tenant": TENANT,
    "audience": AUDIENCE,
    "agent_id": AGENT,
    "roles": ["test"],
    "scopes": ["*"],
    "policy_version": POLICY,
    "delegation": [],
}


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def server_environment(work: Path) -> dict[str, str]:
    signers = {
        AGENT: {
            "key": KEY,
            "allowed_roles": ["commons-access"],
            "may_grant_system": True,
        }
    }
    return {
        **os.environ,
        "GRAPH_SERVICE_AUTH_SECRET": SECRET,
        "MEDULLA_REQUIRE_OIDC": "false",
        "MEDULLA_AUDIENCE": AUDIENCE,
        "MEDULLA_TENANT": TENANT,
        "MEDULLA_POLICY_VERSION": POLICY,
        "MEDULLA_SECURITY_STATE_DIR": str(work / "security"),
        "GRAPH_SERVICE_PERSIST_DIR": str(work / "data"),
        "MEDULLA_SIGNER_KEYS_JSON": json.dumps(signers),
    }


def start(work: Path, step: str) -> tuple[subprocess.Popen[bytes], int]:
    port = free_port()
    command = [resolve_server_binary(), "--tcp-addr", f"127.0.0.1:{port}"]
    if os.name != "nt":
        command += ["--socket-path", str(work / "s.sock")]
    log = work / f"{step}.log"
    with open(log, "wb") as sink:
        proc = subprocess.Popen(
            command,
            env=server_environment(work),
            stdout=sink,
            stderr=sink,
            cwd=work,
            creationflags=NEW_GROUP,
        )
    deadline = time.time() + 90
    while time.time() < deadline:
        if proc.poll() is not None:
            tail = log.read_text(errors="replace")[-1500:]
            raise SystemExit(f"FAIL {step}: server exited early: {tail}")
        try:
            socket.create_connection(("127.0.0.1", port), 1).close()
            print(f"ok {step}: server listening")
            return proc, port
        except OSError:
            time.sleep(0.3)
    proc.kill()
    raise SystemExit(f"FAIL {step}: server did not listen")


def stop(proc: subprocess.Popen[bytes], step: str) -> None:
    # A graceful stop seals the replay window for the next start; a hard kill would
    # make the restarted server refuse any request signed in the last accepted second.
    if sys.platform == "win32":
        proc.send_signal(signal.CTRL_BREAK_EVENT)
    else:
        proc.terminate()
    try:
        proc.wait(15)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(10)
    print(f"ok {step}: server stopped")


def connect(port: int, context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        tcp_addr=f"127.0.0.1:{port}", auth_secret=SECRET, verified_context=context
    )


def main() -> None:
    work = Path(tempfile.mkdtemp(prefix="medulla-release-smoke-"))
    (work / "security").mkdir()
    (work / "data").mkdir()
    proc, port = start(work, "first-start")
    try:
        boot: dict[str, object] = {
            **CONTEXT,
            "roles": [],
            "scopes": ["security:bootstrap"],
        }
        first = connect(port, boot)
        try:
            first.consensus.bootstrap_system_identity(
                agent_id=AGENT, signer_id=AGENT, signer_key=KEY
            )
        finally:
            first.close()
        client = connect(port, CONTEXT)
        try:
            client.nodes.add("smoke:hello", {"type": "Greeting", "text": "hi"})
            assert client.nodes.has("smoke:hello") is True, "write not visible"
        finally:
            client.close()
        print("ok write: one node written and read back before the stop")
    finally:
        stop(proc, "first-stop")
    proc, port = start(work, "restart")
    try:
        client = connect(port, CONTEXT)
        try:
            assert client.nodes.has("smoke:hello") is True, "node missing after restart"
            got = client.nodes.properties("smoke:hello")
            assert got and got.get("text") == "hi", got
        finally:
            client.close()
        print("ok read: the node survived the restart")
    finally:
        stop(proc, "second-stop")


def show_logs(work: Path) -> None:
    """Print the tail of each server log so a failed leg says why."""
    for log in sorted(work.glob("*.log")):
        tail = log.read_text(errors="replace")[-14000:]
        print(f"--- {log.name} (tail) ---\n{tail}")


if __name__ == "__main__":
    try:
        main()
    except BaseException:
        for directory in sorted(
            Path(tempfile.gettempdir()).glob("medulla-release-smoke-*")
        ):
            show_logs(directory)
        raise
