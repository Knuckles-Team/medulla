"""A store of the last 2.x release is refused by its format and kept (R070.4).

Spec row: MEDULLA-DURABLE-KERNEL-R070.4. The release pinned in
`tests/fixtures/production_release.json` writes a store with its own engine and
client. That store holds tenant graphs on every graph shard, committed
transactions with signed authority records, and a blob. This build refuses a start and
the store commands on that directory and changes no file of it. The pinned release then
opens it again and reads every node, edge and blob.

`scripts/fetch_production_engine.py <dir>` prepares that release:
`<dir>/server` is its engine and `<dir>/venv/bin/python` holds its client. Point
`MEDULLA_PRODUCTION_SERVER_BINARY` and `MEDULLA_PRODUCTION_PYTHON` at them. With
`MEDULLA_REQUIRE_PRODUCTION_UPGRADE=1`, as the CI gate sets it, a missing input
fails the test instead of skipping it.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any, NoReturn

import pytest
from _earlier_store import assert_refused
from conftest import find_server_binary, server_timeout

pytestmark = [
    pytest.mark.no_engine,  # The case owns its engines on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R070.4"),
]

HERE = Path(__file__).resolve().parent
PIN = HERE / "fixtures" / "production_release.json"
WRITER = HERE / "_production_store_writer.py"
SERVER_ENV = "MEDULLA_PRODUCTION_SERVER_BINARY"
PYTHON_ENV = "MEDULLA_PRODUCTION_PYTHON"
REQUIRE_ENV = "MEDULLA_REQUIRE_PRODUCTION_UPGRADE"

AGENT = "service:test-suite"
SETTINGS: dict[str, Any] = {
    "agent": AGENT,
    "signer_key": "test-operation-signer-key",  # sanitizer:ignore
    "auth_secret": "test-production-upgrade-secret",  # sanitizer:ignore
    "audience": "medulla-test",
    "tenant": "tenant:test",
    "policy_version": "policy:test",
    "encryption_key": "test-production-upgrade-key",  # sanitizer:ignore
    "context": {
        "principal": AGENT,
        "tenant": "tenant:test",
        "audience": "medulla-test",
        "agent_id": AGENT,
        "roles": ["test"],
        "scopes": ["*"],
        "policy_version": "policy:test",
        "delegation": [],
    },
}


def _missing(reason: str) -> NoReturn:
    if os.environ.get(REQUIRE_ENV, "").strip() == "1":
        raise pytest.fail.Exception(f"{REQUIRE_ENV}=1 but {reason}")
    raise pytest.skip.Exception(reason)


def _input(name: str) -> str:
    value = os.environ.get(name, "").strip()
    if not value or not os.path.isfile(value):
        _missing(f"{name} does not name a file; run scripts/fetch_production_engine.py")
    return value


def _env(root: Path) -> dict[str, str]:
    inherited = {
        key: value
        for key, value in os.environ.items()
        if not key.startswith(("GRAPH_SERVICE_", "MEDULLA_", "EPISTEMIC_GRAPH_"))
    }
    signers = {
        AGENT: {
            "key": SETTINGS["signer_key"],
            "allowed_roles": ["test"],
            "may_grant_system": True,
        }
    }
    return {
        **inherited,
        "GRAPH_SERVICE_AUTH_SECRET": SETTINGS["auth_secret"],
        "MEDULLA_REQUIRE_OIDC": "false",
        "MEDULLA_AUDIENCE": SETTINGS["audience"],
        "MEDULLA_TENANT": SETTINGS["tenant"],
        "MEDULLA_POLICY_VERSION": SETTINGS["policy_version"],
        "MEDULLA_SECURITY_STATE_DIR": str(root / "security"),
        "MEDULLA_ENCRYPTION_KEY": SETTINGS["encryption_key"],
        "MEDULLA_SIGNER_KEYS_JSON": json.dumps(signers),
    }


def _production(root: Path, *verb: str, given: str = "") -> dict:
    """Run the pinned engine and client; return the manifest of the store."""

    settings = root / "settings.json"
    settings.write_text(json.dumps(SETTINGS), encoding="utf-8")
    ran = subprocess.run(
        [
            _input(PYTHON_ENV),
            "-I",
            str(WRITER),
            str(PIN),
            _input(SERVER_ENV),
            str(root),
            str(settings),
            *verb,
        ],
        input=given,
        capture_output=True,
        text=True,
        timeout=server_timeout() + 600,
    )
    assert ran.returncode == 0, ran.stdout + ran.stderr
    return json.loads(ran.stdout.strip().splitlines()[-1])


def test_a_store_of_the_last_2x_release_is_refused_and_kept(tmp_path):
    binary = find_server_binary()
    if binary is None:
        _missing("build the full-featured engine binary before this served test")
    root = tmp_path / "store"
    root.mkdir()
    written = _production(root)
    assert written["version"] == json.loads(PIN.read_text(encoding="utf-8"))["version"]

    persist = root / "persist"
    start = [binary, "--socket-path", str(root / "current.sock")]
    start += ["--persist-dir", str(persist)]
    assert_refused(binary, persist, start, _env(root), root / "security")
    assert _production(root, "read", given=written["blob"]) == written


if __name__ == "__main__":
    sys.exit(pytest.main([__file__, "-q"]))
