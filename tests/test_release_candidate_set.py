"""The candidate set proves the start of every program (MEDULLA-CONTRACT-R070.13)."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
import yaml

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R070.13")]

ROOT = Path(__file__).resolve().parents[1]
WHEELS = ("medulla-1.2.3-win_amd64.whl", "medulla-1.2.3-macosx_11_0_arm64.whl")


def _digest(content: bytes) -> str:
    return f"sha256:{hashlib.sha256(content).hexdigest()}"


PLATFORMS = {"linux/amd64": _digest(b"amd64"), "linux/arm64": _digest(b"arm64")}


def _run(folder: Path) -> subprocess.CompletedProcess[str]:
    script = ROOT / "scripts/release_candidate_set.py"
    arguments = [folder / "dist", folder / "images.json", folder / "proofs"]
    context = {
        "GITHUB_REF_NAME": "v1.2.3",
        "GITHUB_SHA": "a" * 40,
        "GITHUB_REPOSITORY": "team/demo",
    }
    return subprocess.run(
        [sys.executable, "-I", str(script), *map(str, arguments)],
        env={**os.environ, **context},
        capture_output=True,
        text=True,
        check=False,
    )


@pytest.fixture
def staged(tmp_path: Path) -> Path:
    for name in ("dist", "proofs"):
        (tmp_path / name).mkdir()
    programs = dict(PLATFORMS)
    for name in WHEELS:
        (tmp_path / "dist" / name).write_bytes(name.encode())
        programs[name] = _digest(name.encode())
    (tmp_path / "dist/medulla-1.2.3.tar.gz").write_bytes(b"source")
    images = {"image": "team/server", "tag": "candidate-1.2.3", "index": "x"}
    (tmp_path / "images.json").write_text(
        json.dumps({**images, "platforms": PLATFORMS})
    )
    for number, (name, digest) in enumerate(programs.items()):
        (tmp_path / f"proofs/{number}.json").write_text(
            json.dumps({"name": name, "digest": digest, "by": "build", "steps": []})
        )
    return tmp_path


def test_the_set_freezes_every_file_and_the_proof_of_every_program(
    staged: Path,
) -> None:
    done = _run(staged)
    assert done.returncode == 0, done.stderr
    candidate = json.loads((staged / "dist/candidate.json").read_text())
    assert (candidate["commit"], candidate["version"]) == ("a" * 40, "1.2.3")
    assert {item["name"] for item in candidate["starts"]} == {*WHEELS, *PLATFORMS}
    sums = (staged / "dist/SHA256SUMS").read_text().splitlines()
    listed = {line.split("  ")[1]: line.split("  ")[0] for line in sums}
    assert set(listed) == {*WHEELS, "medulla-1.2.3.tar.gz", "candidate.json"}
    for name, digest in listed.items():
        assert _digest((staged / "dist" / name).read_bytes()) == f"sha256:{digest}"


def test_a_program_that_nothing_started_refuses_the_set(staged: Path) -> None:
    (staged / "proofs/0.json").unlink()
    done = _run(staged)
    assert done.returncode != 0
    assert "START_PROOF_MISSING: nothing started linux/amd64" in done.stderr
    assert not (staged / "dist/SHA256SUMS").exists()


def test_a_proof_of_other_bytes_refuses_the_set(staged: Path) -> None:
    (staged / "dist" / WHEELS[0]).write_bytes(b"rebuilt")
    done = _run(staged)
    assert done.returncode != 0 and "START_PROOF_FOREIGN" in done.stderr


def test_every_native_job_starts_what_it_built_and_hands_on_the_proof() -> None:
    jobs = yaml.safe_load((ROOT / ".github/workflows/release.yml").read_text())["jobs"]

    def step(job: str, text: str) -> dict:
        return next(s for s in jobs[job]["steps"] if text in s.get("run", ""))

    def uploads(job: str) -> list[str]:
        return [
            s["with"]["name"]
            for s in jobs[job]["steps"]
            if "upload-artifact" in s.get("uses", "")
        ]

    smoke = step("build", "release_wheel_smoke.sh")
    assert smoke["env"]["START_PROOF"].endswith("wheel-${{ matrix.name }}.json")
    assert "start-proof-wheel-${{ matrix.name }}" in uploads("build")
    script = (ROOT / "scripts/release_wheel_smoke.sh").read_text()
    assert "--hard-kill ${START_PROOF:+--proof" in script
    image = step("server-image", "release_server_roundtrip.py")
    assert '--image "$TESTED" --hard-kill' in image["run"]
    assert "wheel-linux-x86_64.json" in image["run"]
    assert "start-proof-image-${{ matrix.arch }}" in uploads("server-image")
    staged = [s.get("with", {}).get("pattern") for s in jobs["candidate-set"]["steps"]]
    assert "start-proof-*" in staged
    assert "release_candidate_set.py dist" in step("candidate-set", "preflight")["run"]


def test_a_proof_needs_a_killed_server_and_names_the_exact_file(
    tmp_path: Path,
) -> None:
    text = (ROOT / "scripts/release_server_roundtrip.py").read_text()
    start = text.index("def write_proof")
    scope: dict = {"hashlib": hashlib, "json": json, "os": os, "Path": Path}
    exec(  # the module itself needs the installed wheel
        "from __future__ import annotations\n"
        + text[start : text.index("def show_logs")],
        scope,
    )
    wheel = tmp_path / WHEELS[0]
    wheel.write_bytes(b"wheel")
    scope["write_proof"](tmp_path / "out/proof.json", str(wheel), None)
    proof = json.loads((tmp_path / "out/proof.json").read_text())
    assert (proof["name"], proof["digest"]) == (wheel.name, _digest(b"wheel"))
    assert proof["steps"] == ["start", "write", "kill", "start", "read"]
    assert "options.proof and not (options.hard_kill and options.subject)" in text
