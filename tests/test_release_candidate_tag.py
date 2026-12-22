"""One build, one set: what a candidate tag and the version tag may do (R070.16)."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
import shutil
import stat
import subprocess
import sys
import tarfile
from collections.abc import Sequence
from io import BytesIO
from pathlib import Path

import pytest
import yaml

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R070.16")]

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github/workflows"
REPO, COMMIT, OTHER = "team/demo", "a" * 40, "b" * 40
GH = """#!{python}
import json, sys
answers = json.load(open({answers!r}))
path = sys.argv[2]
key = next((k for k in answers if path.startswith(k)), None)
if key is None:
    sys.exit("no answer for " + path)
print(json.dumps(answers[key]))
"""


def _tag(name: str, commit: str = COMMIT) -> dict:
    return {
        "ref": f"refs/tags/{name}",
        "object": {"type": "commit", "sha": commit},
    }


def _run_of(tag: str, **changes: object) -> dict:
    run: dict[str, object] = {
        "id": 7,
        "head_branch": tag,
        "head_sha": COMMIT,
        "event": "push",
        "path": ".github/workflows/release.yml",
        "repository": {"full_name": REPO},
        "head_repository": {"full_name": REPO},
    }
    return run | changes


def _look(
    folder: Path,
    tag: str,
    tags: list[dict],
    runs: Sequence[dict] = (),
    sets: Sequence[bool] = (False,),
    place: str = "behind",
    event: str = "push",
) -> tuple[subprocess.CompletedProcess[str], str]:
    """Run the script with a stand-in for `gh`; `sets` holds one `expired` per set."""
    root, tools = folder / "root", folder / "bin"
    (root / "scripts").mkdir(parents=True)
    tools.mkdir()
    (root / "Cargo.toml").write_text('[package]\nversion = "1.2.3"\n')
    script = root / "scripts/release_candidate_lookup.py"
    shutil.copy(ROOT / "scripts/release_candidate_lookup.py", script)
    base = f"repos/{REPO}"
    answers = {
        f"{base}/git/matching-refs/tags/v1.2.3-rc.": tags,
        f"{base}/actions/workflows/release.yml/runs?head_sha={COMMIT}&event=push": {
            "workflow_runs": list(runs)
        },
        f"{base}/actions/runs/": {"artifacts": [{"expired": item} for item in sets]},
        f"{base}/compare/main...{COMMIT}": {"status": place},
    }
    (folder / "answers.json").write_text(json.dumps(answers))
    gh = tools / "gh"
    gh.write_text(GH.format(python=sys.executable, answers=f"{folder}/answers.json"))
    gh.chmod(gh.stat().st_mode | stat.S_IXUSR)
    output = folder / "output"
    output.touch()
    context = {
        "PATH": f"{tools}:{os.environ['PATH']}",
        "GITHUB_EVENT_NAME": event,
        "GITHUB_REPOSITORY": REPO,
        "GITHUB_SHA": COMMIT,
        "GITHUB_REF_NAME": tag,
        "GITHUB_OUTPUT": str(output),
    }
    done = subprocess.run(
        [sys.executable, "-I", str(script)],
        env={**os.environ, **context},
        capture_output=True,
        text=True,
        check=False,
    )
    return done, output.read_text()


def test_a_candidate_tag_builds_and_the_version_tag_takes_its_set_over(
    tmp_path: Path,
) -> None:
    tags = [_tag("v1.2.3-rc.1", OTHER), _tag("v1.2.3-rc.2")]
    done, output = _look(tmp_path / "a", "v1.2.3-rc.2", tags)
    assert done.returncode == 0, done.stderr
    assert output == "version=1.2.3\n"
    done, output = _look(tmp_path / "b", "v1.2.3", tags, [_run_of("v1.2.3-rc.2")])
    assert done.returncode == 0, done.stderr
    assert output == "version=1.2.3\nrun=7\n"


def test_the_version_tag_builds_only_when_no_candidate_tag_exists(
    tmp_path: Path,
) -> None:
    done, output = _look(tmp_path / "a", "v1.2.3", [])
    assert done.returncode == 0 and "run=" not in output
    assert "builds the set" in done.stdout
    done, output = _look(tmp_path / "b", "main", [], event="workflow_dispatch")
    assert done.returncode == 0 and output == ""


MINE = [_tag("v1.2.3-rc.1")]
RUN = [_run_of("v1.2.3-rc.1")]
REFUSED: dict[str, tuple[list[dict], list[dict], list[bool], str, str]] = {
    "no finished set": (MINE, [], [False], "behind", "CANDIDATE_SET_MISSING"),
    "a run without a set": (MINE, RUN, [], "behind", "CANDIDATE_SET_MISSING"),
    "an expired set": (MINE, RUN, [True], "behind", "has expired"),
    "two sets": (MINE, RUN, [False, False], "behind", "CANDIDATE_SET_AMBIGUOUS"),
    "two runs": (MINE, RUN * 2, [False], "behind", "CANDIDATE_SET_AMBIGUOUS"),
    "an old and a new set": (MINE, RUN, [True, False], "behind", "AMBIGUOUS"),
    "two tags on it": (
        [*MINE, _tag("v1.2.3-rc.2")],
        RUN,
        [False],
        "behind",
        "CANDIDATE_OTHER_COMMIT",
    ),
    "a candidate elsewhere": (
        [_tag("v1.2.3-rc.1", OTHER)],
        [],
        [],
        "behind",
        "CANDIDATE_OTHER_COMMIT",
    ),
    "not on main": (MINE, RUN, [False], "ahead", "CANDIDATE_NOT_ON_MAIN"),
}
FOREIGN: dict[str, dict[str, object]] = {
    "a run of a fork": {"head_repository": {"full_name": "fork/demo"}},
    "a run of a branch": {"head_branch": "main"},
    "a manual run": {"event": "workflow_dispatch"},
    "another workflow": {"path": ".github/workflows/other.yml"},
    "another commit": {"head_sha": OTHER},
}
for reason, change in FOREIGN.items():
    runs = [_run_of("v1.2.3-rc.1", **change)]
    REFUSED[reason] = (MINE, runs, [False], "behind", "CANDIDATE_SET_MISSING")


@pytest.mark.parametrize("reason", REFUSED)
def test_the_version_tag_refuses_and_never_builds_other_files(
    tmp_path: Path, reason: str
) -> None:
    tags, runs, sets, place, code = REFUSED[reason]
    done, output = _look(tmp_path, "v1.2.3", tags, runs, sets, place)
    assert done.returncode != 0 and code in done.stderr, done.stderr
    assert "run=" not in output


@pytest.mark.parametrize(
    ("tag", "tags", "code"),
    [
        ("v1.2.4", [], "RELEASE_TAG_DIFFERS"),
        ("v1.2.4-rc.1", [], "RELEASE_TAG_DIFFERS"),
        ("v1.2.3-rc.0", [], "RELEASE_TAG_DIFFERS"),
        ("v1.2.3-rc1", [], "RELEASE_TAG_DIFFERS"),
        ("v1.2.3-rc.1", [_tag("v1.2.3-rc.1", OTHER)], "CANDIDATE_TAG_REPEATED"),
        ("v1.2.3-rc.2", [*MINE, _tag("v1.2.3-rc.2")], "CANDIDATE_TAG_REPEATED"),
    ],
)
def test_a_tag_of_another_version_or_a_second_tag_on_one_commit_is_refused(
    tmp_path: Path, tag: str, tags: list[dict], code: str
) -> None:
    done, _ = _look(tmp_path, tag, tags)
    assert done.returncode != 0 and code in done.stderr


def test_every_job_that_builds_waits_for_the_decision() -> None:
    jobs = yaml.safe_load((WORKFLOWS / "release.yml").read_text())["jobs"]

    def ancestors(name: str) -> set[str]:
        direct = jobs[name].get("needs", [])
        direct = {direct} if isinstance(direct, str) else set(direct)
        return direct.union(*map(ancestors, direct))

    takes_over = {"guard", "draft-from-candidate"}
    for name in jobs.keys() - takes_over:
        condition = jobs[name]["if"]
        assert "guard" in ancestors(name), name
        # A job runs only without a finished set, or after a job that ran.
        assert (
            "needs.guard.outputs.built == ''" in condition
            or ".result == 'success'" in condition
        ), name
    draft = jobs["draft-from-candidate"]
    assert draft["if"] == "needs.guard.outputs.built != ''"
    assert draft["steps"] == jobs["github-release"]["steps"]
    steps = "\n".join(step.get("run", "") for step in draft["steps"])
    assert steps.index("--check dist") < steps.index("gh release create")
    downloads = [s for s in draft["steps"] if "download-artifact" in s.get("uses", "")]
    source = "${{ needs.guard.outputs.built || github.run_id }}"
    assert [step["with"]["run-id"] for step in downloads] == [source] * 2


def test_a_candidate_tag_publishes_nothing_and_starts_one_workflow() -> None:
    started, text = [], (WORKFLOWS / "release.yml").read_text()
    for path in sorted(WORKFLOWS.glob("*.yml")):
        document = yaml.safe_load(path.read_text())
        triggers = document.get(True, document.get("on"))
        assert not {"create", "release", "repository_dispatch"} & set(triggers), path
        push = triggers.get("push") if isinstance(triggers, dict) else None
        if push and "branches" not in push or push and "tags" in push:
            if "!v*-rc.*" not in push["tags"]:
                started.append(path.name)
    assert started == ["release.yml"]
    for forbidden in ("PYPI", "pypa/", "twine", "login-action", "DOCKER_PASSWORD"):
        assert forbidden not in text, forbidden
    jobs = yaml.safe_load(text)["jobs"]
    writers = {
        name
        for name, job in jobs.items()
        if "write" in (job.get("permissions") or {}).values()
    }
    assert writers == {"github-release", "draft-from-candidate"}
    assert "!contains(github.ref, '-rc.')" in jobs["github-release"]["if"]
    for name in ("candidate-set", "follow-set"):
        upload = jobs[name]["steps"][-1]
        assert upload["with"]["retention-days"] == 90


def _archive(path: Path, architecture: str) -> str:
    def blob(content: bytes) -> str:
        digest = hashlib.sha256(content).hexdigest()
        files[f"blobs/sha256/{digest}"] = content
        return f"sha256:{digest}"

    files: dict[str, bytes] = {}
    config = {"os": "linux", "architecture": architecture}
    manifest = {
        "config": {"digest": blob(json.dumps(config).encode())},
        "layers": [{"digest": blob(architecture.encode())}, {"digest": blob(b"base")}],
    }
    digest = blob(json.dumps(manifest).encode())
    entry = {"mediaType": "application/vnd.oci.image.manifest.v1+json"}
    files["index.json"] = json.dumps(
        {"manifests": [entry | {"digest": digest}]}
    ).encode()
    with tarfile.open(path, "w") as archive:
        for name, content in files.items():
            member = tarfile.TarInfo(name)
            member.size = len(content)
            archive.addfile(member, BytesIO(content))
    return digest


@pytest.mark.spec("MEDULLA-CONTRACT-R053.11")
def test_both_images_are_joined_without_a_change_to_either(tmp_path: Path) -> None:
    path = ROOT / "scripts/release_image_archive.py"
    spec = importlib.util.spec_from_file_location("release_image_archive", path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    platforms = {}
    sources = {}
    for architecture in ("amd64", "arm64"):
        source = tmp_path / f"{architecture}.tar"
        platforms[f"linux/{architecture}"] = _archive(source, architecture)
        sources[f"linux/{architecture}"] = source
    first, second = tmp_path / "one.tar", tmp_path / "two.tar"
    images = module.join(first, "team/server", sources)
    assert images["platforms"] == platforms and images["file"] == "one.tar"
    module.join(second, "team/server", dict(reversed(sources.items())))
    assert first.read_bytes() == second.read_bytes()
    entry, blobs = module.blobs(first)
    assert entry["digest"] == images["index"]
    # Two manifests, two configurations, two layers, one shared layer and the index.
    assert len(blobs) == 8
    swapped = {"linux/amd64": sources["linux/arm64"], "linux/arm64": first}
    with pytest.raises(SystemExit, match="no image for linux/amd64"):
        module.join(second, "team/server", swapped)
