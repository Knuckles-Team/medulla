"""The candidate set proves the start of every program (MEDULLA-CONTRACT-R070.13)."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import zipfile
from pathlib import Path

import pytest
import tomllib
import yaml

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R070.13")]

ROOT = Path(__file__).resolve().parents[1]
WHEELS = ("medulla-1.2.3-win_amd64.whl", "medulla-1.2.3-macosx_11_0_arm64.whl")
BUILD_IDS = (b"\xaa" * 20, b"\xbb" * 16)


def _digest(content: bytes) -> str:
    return f"sha256:{hashlib.sha256(content).hexdigest()}"


def _server(build_id: bytes, sections: tuple[int, ...] = ()) -> bytes:
    """An ELF file with a build-id note and one section header for each given type."""
    note = struct.pack("<III", 4, len(build_id), 3) + b"GNU\x00" + build_id
    end = 64 + 56 + len(note)
    head = bytearray(b"\x7fELF\x02\x01\x01".ljust(64, b"\x00"))
    struct.pack_into("<QQ", head, 32, 64, end)
    struct.pack_into("<HHHH", head, 54, 56, 1, 64, len(sections))
    load = struct.pack("<IIQQQQQQ", 4, 4, 120, 0, 0, len(note), len(note), 4)
    table = b"".join(struct.pack("<II56x", 0, kind) for kind in sections)
    return bytes(head) + load + note + table


def _wheel(path: Path, server: bytes) -> bytes:
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("medulla/_bin/medulla-server", server)
    return path.read_bytes()


def _symbols(folder: Path, platform: str, build_id: bytes) -> str:
    path = folder / f"symbols-{platform}-{build_id.hex()}.tar.zst"
    path.write_bytes(platform.encode())
    line = f"{_digest(platform.encode())[7:]}  {path.name}\n"
    path.with_name(f"{path.name}.sha256").write_text(line)
    return path.name


PLATFORMS = {"linux/amd64": _digest(b"amd64"), "linux/arm64": _digest(b"arm64")}


def _run(folder: Path, *arguments: object) -> subprocess.CompletedProcess[str]:
    root = folder / "root"
    (root / "scripts").mkdir(parents=True, exist_ok=True)
    (root / "Cargo.toml").write_text('[package]\nversion = "1.2.3"\n')
    script = root / "scripts/release_candidate_set.py"
    for name in ("release_candidate_set", "check_shipped_server", "read_build_id"):
        shutil.copy(ROOT / f"scripts/{name}.py", script.with_name(f"{name}.py"))
    arguments = arguments or (
        folder / "dist",
        folder / "images.json",
        folder / "proofs",
        folder / "symbols",
    )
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
    for name in ("dist", "proofs", "symbols"):
        (tmp_path / name).mkdir()
    programs = dict(PLATFORMS)
    for name, build_id in zip(WHEELS, BUILD_IDS, strict=True):
        content = _wheel(tmp_path / "dist" / name, _server(build_id))
        programs[name] = _digest(content)
        _symbols(tmp_path / "symbols", name.split("-")[2], build_id)
    (tmp_path / "dist/medulla-1.2.3.tar.gz").write_bytes(b"source")
    images = {"image": "team/server", "file": "server.oci.tar", "index": "x"}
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
    archives = {item["name"]: item["file"] for item in candidate["symbols"]}
    assert archives == {
        WHEELS[0]: f"symbols-win_amd64.whl-{'aa' * 20}.tar.zst",
        WHEELS[1]: f"symbols-macosx_11_0_arm64.whl-{'bb' * 16}.tar.zst",
    }
    others = {"medulla-1.2.3.tar.gz", "candidate.json"}
    assert set(listed) == {*WHEELS, *archives.values(), *others}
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


@pytest.mark.spec("MEDULLA-CONTRACT-R060.7")
@pytest.mark.parametrize(
    ("fault", "code"),
    [
        ("absent", "SYMBOL_ARTIFACT_MISSING"),
        ("other build", "SYMBOL_ARTIFACT_MISSING"),
        ("changed", "SYMBOL_ARTIFACT_DIGEST_MISMATCH"),
        ("symbol table", "SHIPPED_SERVER_REFUSED"),
    ],
)
def test_a_server_without_its_symbol_file_refuses_the_set(
    staged: Path, fault: str, code: str
) -> None:
    archive = staged / f"symbols/symbols-win_amd64.whl-{'aa' * 20}.tar.zst"
    if fault == "symbol table":
        content = _wheel(staged / "dist" / WHEELS[0], _server(BUILD_IDS[0], (0, 2)))
        proof = json.loads((staged / "proofs/2.json").read_text())
        assert proof["name"] == WHEELS[0]
        proof["digest"] = _digest(content)
        (staged / "proofs/2.json").write_text(json.dumps(proof))
    elif fault == "changed":
        archive.write_bytes(b"other")
    else:
        archive.unlink()
        if fault == "other build":
            _symbols(staged / "symbols", "win_amd64.whl", b"\xcc" * 20)
    done = _run(staged)
    assert done.returncode != 0 and code in done.stderr, done.stderr
    assert not (staged / "dist/SHA256SUMS").exists()


ARCHIVE = "medulla-1.2.3.tar.gz"


def _announce(folder: Path, **changes: object) -> None:
    entry = {
        "version": "1.2.3",
        "decided": "2026-01-02",
        "reason": "the machine is too small",
        "files": [WHEELS[1], ARCHIVE],
    }
    (folder / "root/.github").mkdir(parents=True, exist_ok=True)
    (folder / "root/.github/release-follows.json").write_text(
        json.dumps(entry | changes)
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R070.15")
def test_the_set_names_what_follows_and_a_second_set_holds_exactly_that(
    staged: Path,
) -> None:
    _announce(staged)
    done = _run(staged)
    assert done.returncode != 0 and "RELEASE_FOLLOWS_DIFFER" in done.stderr

    later, proofs = staged / "later", staged / "later-proofs"
    later.mkdir()
    proofs.mkdir()
    for name in (WHEELS[1], ARCHIVE):
        (staged / "dist" / name).rename(later / name)
    (staged / "proofs/3.json").rename(proofs / "wheel.json")
    assert _run(staged).returncode == 0
    first = json.loads((staged / "dist/candidate.json").read_text())
    assert [item["name"] for item in first["follows"]] == [WHEELS[1], ARCHIVE]
    assert {item["decided"] for item in first["follows"]} == {"2026-01-02"}

    done = _run(staged, "--follow", later, proofs, staged / "symbols")
    assert done.returncode == 0, done.stderr
    second = json.loads((later / "candidate.json").read_text())
    assert [item["name"] for item in second["starts"]] == [WHEELS[1]]
    assert not {"follows", "images", "github_release"} & set(second)
    assert (second["commit"], second["version"]) == (first["commit"], first["version"])
    notes = _run(staged, "--notes").stdout
    assert WHEELS[1] in notes and ARCHIVE in notes and "too small" in notes

    (later / "extra.whl").write_bytes(b"not announced")
    done = _run(staged, "--follow", later, proofs, staged / "symbols")
    assert done.returncode != 0 and "RELEASE_FOLLOWS_DIFFER" in done.stderr


@pytest.mark.spec("MEDULLA-CONTRACT-R070.15")
@pytest.mark.parametrize(
    "change",
    [
        {"version": "1.2.2"},
        {"files": ["medulla-1.2.2.tar.gz"]},
        {"files": []},
        {"reason": ""},
        {"decided": "soon"},
    ],
)
def test_an_announcement_is_dated_and_for_one_version_only(
    staged: Path, change: dict
) -> None:
    _announce(staged, **change)
    assert _run(staged).returncode != 0
    assert not (staged / "dist/candidate.json").exists()


@pytest.mark.spec("MEDULLA-CONTRACT-R070.15")
def test_macos_holds_up_nothing_only_while_its_wheel_is_announced() -> None:
    """The next version needs the macOS wheel in the first set again."""
    jobs = yaml.safe_load((ROOT / ".github/workflows/release.yml").read_text())["jobs"]
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    entry = json.loads((ROOT / ".github/release-follows.json").read_text())
    assert entry["version"] == manifest["package"]["version"] == "3.3.6"

    def needs(name: str) -> set[str]:
        direct = jobs[name].get("needs", [])
        direct = {direct} if isinstance(direct, str) else set(direct)
        return direct.union(*map(needs, direct))

    apart = {"server-binary-macos", "build-macos"}
    for name in ("server-image", "candidate-set", "github-release"):
        assert not needs(name) & apart, name
    assert apart < needs("follow-set") and "candidate-set" in needs("follow-set")
    for name in ("server-binary", "build"):
        for other in (f"{name}-macos", f"{name}-linux"):
            assert jobs[name]["steps"] == jobs[other]["steps"]
            assert jobs[name]["env"] == jobs[other]["env"]
    # The images wait for Linux only.
    assert not needs("server-image") & {"server-binary", "build"}


@pytest.mark.spec("MEDULLA-CONTRACT-R070.15")
def test_only_the_announced_files_may_be_absent(tmp_path: Path) -> None:
    names = [
        f"medulla-3.3.6-cp39-abi3-{tag}.whl"
        for tag in ("manylinux_2_28_x86_64", "manylinux_2_28_aarch64", "win_amd64")
    ]

    def gate() -> subprocess.CompletedProcess[str]:
        script = ROOT / "scripts/check_release_artifact_set.py"
        command = [sys.executable, str(script), str(tmp_path)]
        return subprocess.run(command, capture_output=True, text=True, check=False)

    for name in names:
        (tmp_path / name).write_bytes(b"wheel")
    done = gate()
    assert done.returncode == 0, done.stderr
    assert "follows later: medulla-3.3.6.tar.gz" in done.stdout
    for name in names:
        (tmp_path / name).unlink()
        assert "RELEASE_WHEEL_SET_INCOMPLETE" in gate().stderr
        (tmp_path / name).write_bytes(b"wheel")


@pytest.mark.spec("MEDULLA-CONTRACT-R070.16")
@pytest.mark.parametrize("wrong", ["", "commit", "version", "release", "digests"])
def test_a_release_is_drafted_only_from_the_set_of_its_tag(
    staged: Path, wrong: str
) -> None:
    assert _run(staged).returncode == 0
    dist = staged / "dist"
    candidate = json.loads((dist / "candidate.json").read_text())
    changes = {
        "commit": {"commit": "b" * 40},
        "version": {"version": "1.2.4"},
        "release": {"github_release": {"repository": "other/demo", "tag": "v1.2.3"}},
    }
    if wrong == "digests":
        (dist / WHEELS[0]).write_bytes(b"other")
    elif wrong:
        text = json.dumps(candidate | changes[wrong])
        (dist / "candidate.json").write_text(text)
        lines = (dist / "SHA256SUMS").read_text().splitlines()
        lines = [x for x in lines if "candidate.json" not in x]
        lines.append(f"{_digest(text.encode())[7:]}  candidate.json")
        (dist / "SHA256SUMS").write_text("\n".join(lines) + "\n")
    done = _run(staged, "--check", dist)
    if wrong:
        assert done.returncode != 0
        assert f"CANDIDATE_SET_DIFFERS: {wrong}" in done.stderr
    else:
        assert done.returncode == 0 and "belongs to v1.2.3" in done.stdout, done.stderr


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
    assert "start-proof-{image,wheel-linux,wheel-windows}-*" in staged
    assert "symbols-{linux,windows}-*" in staged
    freeze = step("candidate-set", "preflight")["run"]
    assert "release_candidate_set.py dist" in freeze and "dist-symbols" in freeze
    assert "dist-symbols" in step("follow-set", "--follow")["run"]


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
