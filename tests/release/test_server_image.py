"""The server image starts its server (MEDULLA-CONTRACT-R066.3.3).

The server loads the embedded analytical database from its own directory. An image that
copied the server alone was built without an error, because the only start of the server
was in the build stage, and it ended with exit 127 where it ran.
"""

from __future__ import annotations

import importlib.util
import re
import subprocess
from pathlib import Path
from types import ModuleType

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[2]
ROUNDTRIP = ROOT / "scripts/release_server_roundtrip.py"


def _stages() -> dict[str, str]:
    """The instructions of each named stage, comments removed and lines joined."""
    text = (ROOT / "docker/Dockerfile").read_text(encoding="utf-8")
    text = re.sub(r"(?m)^\s*#.*\n", "", text).replace("\\\n", " ")
    parts = re.split(r"(?m)^FROM \S+ AS (\w+)\n", text)
    return dict(zip(parts[1::2], parts[2::2], strict=True))


def _module() -> ModuleType:
    spec = importlib.util.spec_from_file_location("release_roundtrip", ROUNDTRIP)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.spec("MEDULLA-CONTRACT-R066.3.3")
def test_the_final_stage_holds_the_library_and_loads_the_server() -> None:
    stages = _stages()
    assert list(stages) == ["builder", "runtime"]
    builder, runtime = stages["builder"], stages["runtime"]
    assert 'test -s "${library}"' in builder
    for name in ("medulla-server", "libduckdb.so"):
        assert re.search(rf"install -m \d+ \S+ /server/{name};", builder), name
    copied = runtime.index("COPY --from=builder /server/ /usr/local/bin/\n")
    linked = runtime.index(
        "ldd /usr/local/bin/medulla-server /usr/local/bin/libduckdb.so"
    )
    refused = runtime.index("grep 'not found'; then exit 1; fi")
    started = runtime.index("medulla-server --version;")
    assert copied < linked < refused < started


@pytest.mark.spec("MEDULLA-CONTRACT-R066.3.3")
def test_the_roundtrip_starts_the_image_as_it_declares_itself(tmp_path: Path) -> None:
    roundtrip = _module()
    image = roundtrip.ServerImage("registry.example/server@sha256:" + "0" * 64)
    first, second = image.command(tmp_path, 4001), image.command(tmp_path, 4002)
    assert first[:3] == ["docker", "run", "--rm"]
    assert first[-3:] == [image.reference, "--tcp-addr", "127.0.0.1:4001"]
    assert not {"--user", "--entrypoint", "--privileged"} & set(first)
    volume = f"{image.name}:/var/lib/medulla/data"
    assert volume in first and volume in second
    settings = roundtrip.server_settings(tmp_path)
    for name in ("GRAPH_SERVICE_AUTH_SECRET", "MEDULLA_SIGNER_KEYS_JSON"):
        assert name in first
        assert not any(settings[name] in part for part in first)


@pytest.mark.spec("MEDULLA-CONTRACT-R066.3.3")
@pytest.mark.parametrize("code", [0, 75])
def test_a_normal_stop_counts_only_with_exit_zero(
    code: int, capsys: pytest.CaptureFixture[str]
) -> None:
    """The server ends with another code when a store did not close."""
    roundtrip = _module()
    server = subprocess.Popen(
        ["sh", "-c", f"trap 'exit {code}' TERM; echo up; while :; do sleep 0.05; done"],
        stdout=subprocess.PIPE,
    )
    assert server.stdout is not None
    assert server.stdout.readline() == b"up\n"
    if code == 0:
        roundtrip.stop(server, "first-stop")
        assert "stopped with exit 0" in capsys.readouterr().out
    else:
        with pytest.raises(SystemExit, match="first-stop: server stopped with exit 75"):
            roundtrip.stop(server, "first-stop")
    server.stdout.close()
