"""The release train's promotion proofs and workflows
(MEDULLA-CONTRACT-R084).

The suite binds to the committed spec rows in
``specs/public-engine-contract-and-release``:

* ``test_the_stable_release_promotes_a_validated_sha`` (R084.3) reads the
  promotion workflow's structure and exercises the equivalence script against
  synthetic wheel fixtures, so the proof logic is proven fail-closed: a
  content-drifted or container-drifted rebuild, a stable wheel whose delta
  leaves the version-bearing members, and a missing dev spelling all refuse.

The wheel fixtures are in-memory zips shaped like the published wheel -- the
compiled extensions, the packaged server, the dist-info metadata, RECORD and
the SBOM member -- because the equivalence script's whole contract is over
the archives: no git, no network, no bump tool.
"""

from __future__ import annotations

import io
import zipfile
from pathlib import Path

import pytest
import yaml

from scripts.release_train_equivalence import (
    cmd_identical,
    cmd_version_delta,
)
from scripts.release_train_equivalence import (
    main as equivalence_main,
)

pytestmark = pytest.mark.no_engine

WORKFLOW = (
    Path(__file__).resolve().parents[1] / ".github" / "workflows" / "stable-release.yml"
)

#: The pinned PyPA publisher commit this lane verified against the PyPA
#: releases; a promote publishes only through trusted publishing.
PUBLISHER_PIN = "7245906fb61fa33a13554f9d5fb856fe61758086"


def _doc() -> dict:
    return yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))


def _jobs() -> dict:
    return _doc()["jobs"]


def _runs(job: dict) -> str:
    return "\n".join(step.get("run", "") for step in job["steps"])


def _triggers() -> dict:
    doc = _doc()
    return doc[True] if True in doc else doc["on"]


# spec: MEDULLA-CONTRACT-R084.3
@pytest.mark.spec("MEDULLA-CONTRACT-R084.3")
def test_the_stable_release_promotes_a_validated_sha() -> None:
    # (1) The dispatch surface: a required sha, an optional version.
    triggers = _triggers()
    assert "workflow_dispatch" in triggers
    inputs = triggers["workflow_dispatch"]["inputs"]
    assert inputs["sha"]["required"] is True
    assert inputs["version"]["required"] is False

    jobs = _jobs()

    # (2) The guard refuses a SHA without a fully-green ci.yml push run on
    # main, and the workflow carries no force escape hatch and no stored
    # PyPI token.
    guard = jobs["guard"]
    guard_runs = _runs(guard)
    assert "actions/workflows/ci.yml/runs?head_sha=" in guard_runs
    assert "status=success&event=push" in guard_runs
    assert 'select(.head_branch == "main")' in guard_runs
    assert "REFUSING" in guard_runs
    text = WORKFLOW.read_text(encoding="utf-8")
    assert "force" not in inputs
    assert PUBLISHER_PIN in text
    assert "secrets.PYPI_API_TOKEN" not in text

    # (3) The rebuild: every published platform builds from the validated
    # SHA with the stable version stamped ephemerally (the repo's own config,
    # never committed), and windows-x86_64 is a required platform.
    build = jobs["build"]
    assert "needs.guard.outputs.sha" in yaml.safe_dump(build["steps"])
    build_runs = _runs(build)
    assert ".config/bumpversion.cfg" in build_runs
    assert "--no-commit --no-tag" in build_runs
    assert "./.github/actions/folded-wheel" in yaml.safe_dump(build["steps"])
    assert "scripts/release_wheel_smoke.sh" in build_runs
    platforms = {
        leg["name"]: bool(leg.get("optional", False))
        for leg in build["strategy"]["matrix"]["include"]
    }
    assert platforms["linux-x86_64"] is False
    assert platforms["linux-aarch64"] is False
    assert platforms["windows-x86_64"] is False
    assert platforms["macos-aarch64"] is True

    # (4) The rebuild proof: the linux-x86_64 wheel rebuilt at the validated
    # run's own dev version, downloaded from that run, stamped through the
    # train script's overlay, and uploaded beside the validated artifact.
    reproduction = jobs["build-reproduction"]
    repro_runs = _runs(reproduction)
    repro_dump = yaml.safe_dump(reproduction["steps"])
    assert "dev-dists-linux-x86_64" in repro_dump
    assert "run-id" in repro_dump
    assert "release_train_version.py overlay" in repro_runs
    assert "--no-commit --no-tag" in repro_runs
    uploads = {
        step["with"]["name"]
        for step in reproduction["steps"]
        if str(step.get("uses", "")).startswith("actions/upload-artifact@")
    }
    assert "validated-dev-wheel" in uploads
    assert "promote-reproduction-wheel" in uploads

    # (5) The equivalence proof decides both verdicts over the archives.
    equivalence = jobs["equivalence"]
    assert "build-reproduction" in equivalence["needs"]
    equiv_runs = _runs(equivalence)
    assert "release_train_equivalence.py identical" in equiv_runs
    assert "release_train_equivalence.py version-delta" in equiv_runs

    # (6) The sdist is built twice and required byte-identical.
    sdist_runs = _runs(jobs["build-sdist"])
    assert "maturin sdist" in sdist_runs
    assert "cmp dist-sdist/*.tar.gz dist-sdist-reproduction/*.tar.gz" in sdist_runs

    # (7) Publishing is one trusted-publishing hop, skip-existing, and the
    # supported platform set is required at the boundary.
    publish = jobs["publish"]
    assert publish["permissions"]["id-token"] == "write"
    publish_runs = _runs(publish)
    assert "manylinux_2_28_x86_64" in publish_runs
    assert "manylinux_2_28_aarch64" in publish_runs
    assert "win_amd64" in publish_runs
    assert "medulla-*.tar.gz" in publish_runs
    publish_steps = [
        step
        for step in publish["steps"]
        if str(step.get("uses", "")).startswith("pypa/gh-action-pypi-publish@")
    ]
    assert len(publish_steps) == 1
    assert f"pypa/gh-action-pypi-publish@{PUBLISHER_PIN}" in publish_steps[0]["uses"]
    assert publish_steps[0]["with"]["skip-existing"] == "true"

    # (8) The record: publish first, refuse a moved main, stamp with the
    # repo's own config, push the bump before the tag, and push the tag only
    # after the bump commit's CI concludes green; a ruleset refusal stops
    # the record with its reason.
    record = jobs["record"]
    assert "publish" in record["needs"]
    record_runs = _runs(record)
    assert "git rev-parse HEAD" in record_runs
    assert "main moved" in record_runs
    assert "--commit --tag" in record_runs
    assert '--tag-name "v$PROMOTE_VERSION"' in record_runs
    assert "HEAD:refs/heads/main" in record_runs
    assert "refs/tags/v$PROMOTE_VERSION" in record_runs
    assert "ruleset refused" in record_runs
    assert "Wait for the bump commit's CI" in yaml.safe_dump(record["steps"])

    # (9) The order the spec names: guard -> build -> reproduction ->
    # equivalence -> publish -> record, with publish gated on equivalence.
    assert "equivalence" in publish["needs"]
    assert "record" not in publish["needs"]


# ---------------------------------------------------------------------------
# The equivalence script's verdicts, over synthetic wheel fixtures.
# ---------------------------------------------------------------------------

_DEV = "3.4.0.dev17"
_STABLE = "3.4.0"

_SO = "medulla/medulla_engine.cpython-312-x86_64-linux-gnu.so"
_SERVER = "medulla/_bin/medulla-server"
_INIT = "medulla/__init__.py"


def _wheel_bytes(version: str, *, overrides: dict[str, bytes] | None = None) -> bytes:
    """A wheel-shaped zip at ``version``; overrides replace a member body."""
    stem = f"medulla-{version}.dist-info"
    metadata = (f"Metadata-Version: 2.1\nName: medulla\nVersion: {version}\n").encode()
    members = {
        _INIT: b"__version__ = '1'\n",
        _SO: b"compiled-kernel-bits",
        _SERVER: b"compiled-server-bits",
        f"{stem}/METADATA": metadata,
        f"{stem}/WHEEL": b"Wheel-Version: 1.0\nGenerator: medulla\n",
        f"{stem}/RECORD": b"medulla/__init__.py,,\n",
        f"{stem}/sboms/medulla.cyclonedx.json": b'{"bomFormat": "CycloneDX"}',
    }
    members.update(overrides or {})
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for name in sorted(members):
            info = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, members[name])
    return buffer.getvalue()


def _stable_wheel_bytes(*, overrides: dict[str, bytes] | None = None) -> bytes:
    """The stable sibling of the dev wheel above: built at the stable
    version, its version-bearing members drifted (the compiled bits, the
    packaged server, the metadata version line, RECORD and the SBOM), and the
    caller's overrides applied on top."""
    stem = f"medulla-{_STABLE}.dist-info"
    version_bearing = {
        f"{stem}/METADATA": (
            f"Metadata-Version: 2.1\nName: medulla\nVersion: {_STABLE}\n"
        ).encode(),
        f"{stem}/RECORD": b"medulla/__init__.py,,\n#r",
        f"{stem}/sboms/medulla.cyclonedx.json": (
            b'{"bomFormat": "CycloneDX", "version": 1}'
        ),
        _SO: b"compiled-kernel-bits-stable",
        _SERVER: b"compiled-server-bits-stable",
    }
    version_bearing.update(overrides or {})
    return _wheel_bytes(_STABLE, overrides=version_bearing)


def _write(tmp_path: Path, name: str, data: bytes) -> Path:
    path = tmp_path / name
    path.write_bytes(data)
    return path


def test_identical_accepts_the_byte_identical_rebuild(tmp_path: Path, capsys) -> None:
    validated = _write(tmp_path, "validated.whl", _wheel_bytes(_DEV))
    rebuilt = _write(tmp_path, "rebuilt.whl", _wheel_bytes(_DEV))
    assert cmd_identical(validated, rebuilt) == 0
    out = capsys.readouterr().out
    assert "release_train_equivalence=identical" in out


def test_identical_refuses_content_drift_and_classifies_it(
    tmp_path: Path, capsys
) -> None:
    validated = _write(tmp_path, "validated.whl", _wheel_bytes(_DEV))
    drifted = _wheel_bytes(_DEV, overrides={_SO: b"compiled-kernel-bits-drift"})
    rebuilt = _write(tmp_path, "rebuilt.whl", drifted)
    assert cmd_identical(validated, rebuilt) == 1
    err = capsys.readouterr().err
    assert "REFUSING" in err
    assert f"{_SO}: CONTENT" in err


def test_identical_refuses_container_only_drift(tmp_path: Path, capsys) -> None:
    # Same decompressed member bytes, a different container: one member is
    # stored uncompressed and another carries a different timestamp.
    validated = _write(tmp_path, "validated.whl", _wheel_bytes(_DEV))
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        with zipfile.ZipFile(io.BytesIO(_wheel_bytes(_DEV))) as source:
            for info in source.infolist():
                data = source.read(info.filename)
                if info.filename == _INIT:
                    info.compress_type = zipfile.ZIP_STORED
                if info.filename == _SO:
                    info.date_time = (2026, 12, 13, 0, 0, 0)
                archive.writestr(info, data)
    rebuilt = _write(tmp_path, "rebuilt.whl", buffer.getvalue())
    assert cmd_identical(validated, rebuilt) == 1
    err = capsys.readouterr().err
    assert "REFUSING" in err
    assert f"{_INIT}: CONTAINER-ONLY" in err
    assert f"{_SO}: CONTAINER-ONLY" in err


def test_version_delta_bounds_the_stable_wheel(tmp_path: Path, capsys) -> None:
    dev = _write(tmp_path, "dev.whl", _wheel_bytes(_DEV))
    stable = _write(tmp_path, "stable.whl", _stable_wheel_bytes())
    assert cmd_version_delta(dev, stable) == 0
    out = capsys.readouterr().out
    assert "release_train_equivalence=version-delta-ok" in out
    assert f"dev={_DEV}" in out and f"stable={_STABLE}" in out


def test_version_delta_refuses_a_non_version_bearing_drift(
    tmp_path: Path, capsys
) -> None:
    dev = _write(tmp_path, "dev.whl", _wheel_bytes(_DEV))
    drifted = _stable_wheel_bytes(overrides={_INIT: b"__version__ = '2'\n"})
    stable = _write(tmp_path, "stable.whl", drifted)
    assert cmd_version_delta(dev, stable) == 1
    err = capsys.readouterr().err
    assert "REFUSING" in err
    assert "not version-bearing" in err


def test_version_delta_refuses_a_member_set_drift(tmp_path: Path, capsys) -> None:
    dev = _write(tmp_path, "dev.whl", _wheel_bytes(_DEV))
    extras = {
        f"medulla-{_STABLE}.dist-info/extra.txt": b"not in the dev wheel\n",
    }
    stable = _write(tmp_path, "stable.whl", _stable_wheel_bytes(overrides=extras))
    assert cmd_version_delta(dev, stable) == 1
    err = capsys.readouterr().err
    assert "member sets disagree" in err


def test_version_delta_refuses_a_metadata_delta_beyond_the_version_line(
    tmp_path: Path, capsys
) -> None:
    dev = _write(tmp_path, "dev.whl", _wheel_bytes(_DEV))
    drifted = _stable_wheel_bytes(
        overrides={
            f"medulla-{_STABLE}.dist-info/METADATA": (
                "Metadata-Version: 2.1\n"
                "Name: medulla\n"
                f"Version: {_STABLE}\n"
                "Summary: a different summary\n"
            ).encode()
        }
    )
    stable = _write(tmp_path, "stable.whl", drifted)
    assert cmd_version_delta(dev, stable) == 1
    err = capsys.readouterr().err
    assert "Version: line" in err


def test_version_delta_refuses_a_missing_dev_spelling(tmp_path: Path, capsys) -> None:
    # The dev side must be a dev release and the stable side must not be;
    # the CLI wrapper turns either refusal into exit 2.
    plain_dev = _write(tmp_path, "dev.whl", _wheel_bytes(_STABLE))
    stable = _write(tmp_path, "stable.whl", _stable_wheel_bytes())
    assert equivalence_main(["version-delta", str(plain_dev), str(stable)]) == 2
    assert "no dev version" in capsys.readouterr().err

    dev = _write(tmp_path, "dev2.whl", _wheel_bytes(_DEV))
    still_dev = _write(tmp_path, "stable2.whl", _wheel_bytes(_DEV))
    assert equivalence_main(["version-delta", str(dev), str(still_dev)]) == 2
    assert "dev version" in capsys.readouterr().err


def test_the_equivalence_cli_dispatches_both_verdicts(tmp_path: Path) -> None:
    validated = _write(tmp_path, "validated.whl", _wheel_bytes(_DEV))
    rebuilt = _write(tmp_path, "rebuilt.whl", _wheel_bytes(_DEV))
    assert equivalence_main(["identical", str(validated), str(rebuilt)]) == 0
    dev = _write(tmp_path, "dev.whl", _wheel_bytes(_DEV))
    stable = _write(tmp_path, "stable.whl", _stable_wheel_bytes())
    assert equivalence_main(["version-delta", str(dev), str(stable)]) == 0
