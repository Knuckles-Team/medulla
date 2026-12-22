"""Start the packaged server, write, stop, start again, read (R070.10).

Run with the Python of the environment the wheel is installed in, from a neutral
directory. It uses only a loopback TCP port and temporary directories; the shared secret
and the signer key are made here and stay in the process environment. It prints one line
per step and exits non-zero at the first failure, naming the step.

`--image <reference>` runs the same steps against the server image instead of the
packaged server (MEDULLA-CONTRACT-R066.3.3): the container starts as the image declares
it (its own user, entry point and data volume); only the client comes from the wheel.
"""

from __future__ import annotations

import argparse
import hashlib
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
from unittest import mock

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.server_binary import resolve_server_binary

AGENT = "service:release-smoke"
NEW_GROUP = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
# A normal stop ends when every store file is closed; the stores of this test are small.
STOP_SECONDS = 60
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


def server_settings(work: Path) -> dict[str, str]:
    signers = {
        AGENT: {
            "key": KEY,
            "allowed_roles": ["commons-access"],
            "may_grant_system": True,
        }
    }
    return {
        "GRAPH_SERVICE_AUTH_SECRET": SECRET,
        "MEDULLA_REQUIRE_OIDC": "false",
        "MEDULLA_AUDIENCE": AUDIENCE,
        "MEDULLA_TENANT": TENANT,
        "MEDULLA_POLICY_VERSION": POLICY,
        "MEDULLA_SECURITY_STATE_DIR": str(work / "security"),
        "GRAPH_SERVICE_PERSIST_DIR": str(work / "data"),
        "MEDULLA_SIGNER_KEYS_JSON": json.dumps(signers),
    }


class ServerImage:
    """The server image under test: one named data volume, one container per start."""

    data = "/var/lib/medulla/data"

    def __init__(self, reference: str) -> None:
        self.reference = reference
        self.name = f"medulla-image-smoke-{secrets.token_hex(4)}"

    def command(self, work: Path, port: int) -> list[str]:
        # Only the names go on the command line; docker reads the values itself.
        fixed = {
            "MEDULLA_SECURITY_STATE_DIR": f"{self.data}/security",
            "GRAPH_SERVICE_PERSIST_DIR": self.data,
            "GRAPH_SERVICE_METRICS_ADDR": f"127.0.0.1:{free_port()}",
        }
        names = sorted(server_settings(work).keys() - fixed.keys())
        named = [arg for name in names for arg in ("--env", name)]
        given = [arg for item in fixed.items() for arg in ("--env", "=".join(item))]
        return [
            *("docker", "run", "--rm", "--name", self.name, "--network", "host"),
            *("--volume", f"{self.name}:{self.data}", *named, *given),
            *(self.reference, "--tcp-addr", f"127.0.0.1:{port}"),
        ]

    def kill(self) -> None:
        """End the container without a graceful stop."""
        subprocess.run(["docker", "kill", self.name], check=True, capture_output=True)

    def remove(self) -> None:
        for command in (("rm", "--force"), ("volume", "rm", "--force")):
            subprocess.run(["docker", *command, self.name], capture_output=True)


def start(
    work: Path, step: str, image: ServerImage | None = None
) -> tuple[subprocess.Popen[bytes], int]:
    port = free_port()
    if image is not None:
        command = image.command(work, port)
    else:
        command = [resolve_server_binary(), "--tcp-addr", f"127.0.0.1:{port}"]
        if os.name != "nt":
            command += ["--socket-path", str(work / "s.sock")]
    log = work / f"{step}.log"
    with open(log, "wb") as sink:
        proc = subprocess.Popen(
            command,
            env={**os.environ, **server_settings(work)},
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
    # The server ends with 0 only when every store it opened is closed.
    # A graceful stop seals the replay window for the next start; a hard kill would
    # make the restarted server refuse any request signed in the last accepted second.
    if sys.platform == "win32":
        proc.send_signal(signal.CTRL_BREAK_EVENT)
    else:
        proc.terminate()
    try:
        code = proc.wait(STOP_SECONDS)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(10)
        raise SystemExit(
            f"FAIL {step}: server did not stop in {STOP_SECONDS} s"
        ) from None
    if code != 0:
        raise SystemExit(f"FAIL {step}: server stopped with exit {code}")
    print(f"ok {step}: server stopped with exit 0")


def connect(port: int, context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        tcp_addr=f"127.0.0.1:{port}", auth_secret=SECRET, verified_context=context
    )


def main(hard_kill: bool = False, image: ServerImage | None = None) -> None:
    second = 0
    work = Path(tempfile.mkdtemp(prefix="medulla-release-smoke-"))
    (work / "security").mkdir()
    (work / "data").mkdir()
    proc, port = start(work, "first-start", image)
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
            if hard_kill:
                # One read signed one second ahead of every earlier request: the last
                # second this server accepts, and so the floor an unclean stop leaves.
                second = int(time.time()) + 1
                with mock.patch.object(time, "time", return_value=float(second)):
                    assert client.nodes.has("smoke:hello") is True
        finally:
            client.close()
        print("ok write: one node written and read back before the stop")
    finally:
        if hard_kill:
            if image is None:
                proc.kill()
            else:
                image.kill()
            proc.wait(10)
            print("ok first-stop: server killed without a graceful stop")
        else:
            stop(proc, "first-stop")
    proc, port = start(work, "restart", image)
    try:
        client = connect(port, CONTEXT)
        try:
            if hard_kill:
                refused_unsealed(client, second)
            assert client.nodes.has("smoke:hello") is True, "node missing after restart"
            got = client.nodes.properties("smoke:hello")
            assert got and got.get("text") == "hi", got
        finally:
            client.close()
        print("ok read: the node survived the restart")
    finally:
        stop(proc, "second-stop")


def refused_unsealed(client: SyncMedullaClient, second: int) -> None:
    """A valid read in the last accepted second gets the retryable typed refusal."""
    with mock.patch.object(time, "time", return_value=float(second)):
        try:
            client.nodes.has("smoke:hello")
        except EngineResponseError as refusal:
            assert refusal.code == "AUTH_REPLAY_WINDOW_UNSEALED", refusal
            assert "retryable" in (refusal.detail or ""), refusal
            assert str(second + 1) in (refusal.detail or ""), refusal
        else:
            raise AssertionError("a request in the unsealed second was accepted")
    print("ok refusal: AUTH_REPLAY_WINDOW_UNSEALED, retryable, names the next second")
    # The refusal says when to retry: sign again once the named second has come.
    while time.time() < second + 1:
        time.sleep(0.1)


def write_proof(path: Path, subject: str, image: ServerImage | None) -> None:
    """Note what started here, by digest, for the candidate set (R070.13)."""
    if image is None:
        name = Path(subject).name
        digest = f"sha256:{hashlib.sha256(Path(subject).read_bytes()).hexdigest()}"
    else:
        name, digest = subject, image.reference.partition("@")[2]
    where = (
        os.environ.get(key, "") for key in ("GITHUB_JOB", "RUNNER_OS", "RUNNER_ARCH")
    )
    proof = {
        "name": name,
        "digest": digest,
        "by": " ".join(filter(None, where)) or "local run",
        "steps": ["start", "write", "kill", "start", "read"],
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(proof) + "\n", encoding="utf-8")
    print(f"ok proof: {name} {digest}")


def show_logs(work: Path) -> None:
    """Print the tail of each server log so a failed leg says why."""
    for log in sorted(work.glob("*.log")):
        tail = log.read_text(errors="replace")[-14000:]
        print(f"--- {log.name} (tail) ---\n{tail}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    parser.add_argument("--hard-kill", action="store_true")
    parser.add_argument("--image", type=ServerImage, metavar="REFERENCE")
    parser.add_argument("--proof", type=Path, help="write the start proof here")
    parser.add_argument(
        "--subject", help="the wheel file, or the platform of the image"
    )
    options = parser.parse_args()
    if options.proof and not (options.hard_kill and options.subject):
        parser.error("--proof needs --hard-kill and --subject")
    try:
        main(hard_kill=options.hard_kill, image=options.image)
        if options.proof:
            write_proof(options.proof, options.subject, options.image)
    except BaseException:
        for directory in sorted(
            Path(tempfile.gettempdir()).glob("medulla-release-smoke-*")
        ):
            show_logs(directory)
        raise
    finally:
        if options.image is not None:
            options.image.remove()
