#!/usr/bin/env python3
"""Decide what a pushed tag may do (MEDULLA-CONTRACT-R070.16).

    release_candidate_lookup.py

`v<version>-rc.<n>` builds the candidate set of its commit. `v<version>` on the same
commit builds nothing: it takes over the one finished set of that commit. The script
reads the tag, the commit and the repository from the environment of the workflow and
asks GitHub through `gh api`. It writes `version`, and `run=<id>` for a set it takes
over. A refusal exits 1 with its code. A manual start is not a tag and passes.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
from pathlib import Path
from typing import Any

import tomllib

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ".github/workflows/release.yml"
SET = "candidate-set"


def ask(path: str) -> Any:
    done = subprocess.run(
        ["gh", "api", path], capture_output=True, text=True, check=False
    )
    if done.returncode:
        raise SystemExit(f"GitHub gave no answer for {path}: {done.stderr.strip()}")
    return json.loads(done.stdout)


def note(name: str, value: str) -> None:
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"{name}={value}\n")


def commit_of(repository: str, target: dict) -> str:
    for _ in range(8):
        if target["type"] == "commit":
            return target["sha"]
        target = ask(f"repos/{repository}/git/tags/{target['sha']}")["object"]
    raise SystemExit("a tag points at too many tags")


def finished_set(repository: str, commit: str, tag: str) -> int:
    """The run of `tag` that holds the one usable candidate set of the commit."""
    query = f"head_sha={commit}&event=push&per_page=100"
    found = ask(f"repos/{repository}/actions/workflows/release.yml/runs?{query}")
    sets = [
        (run["id"], artifact["expired"])
        for run in found["workflow_runs"]
        if (run["head_branch"], run["head_sha"], run["event"]) == (tag, commit, "push")
        and run["path"].partition("@")[0] == WORKFLOW
        and run["repository"]["full_name"] == repository
        and run["head_repository"]["full_name"] == repository
        for artifact in ask(
            f"repos/{repository}/actions/runs/{run['id']}/artifacts?name={SET}&per_page=100"
        )["artifacts"]
    ]
    if len(sets) > 1:
        raise SystemExit(
            f"CANDIDATE_SET_AMBIGUOUS: {len(sets)} sets exist for {commit}"
        )
    if not sets or sets[0][1]:
        state = "has expired" if sets else "does not exist"
        raise SystemExit(
            f"CANDIDATE_SET_MISSING: the set of {tag} {state}. This run builds no "
            "other files after a smoke test; push the next candidate tag on a new"
            " commit"
        )
    return sets[0][0]


def main() -> int:
    if os.environ["GITHUB_EVENT_NAME"] != "push":
        print("a manual start builds and checks; it is no release")
        return 0
    repository, commit = os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_SHA"]
    tag = os.environ["GITHUB_REF_NAME"]
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    final = f"v{manifest['package']['version']}"
    note("version", final.removeprefix("v"))
    is_candidate = re.fullmatch(rf"{re.escape(final)}-rc\.[1-9][0-9]*", tag)
    if tag != final and not is_candidate:
        raise SystemExit(f"RELEASE_TAG_DIFFERS: {tag} is not {final} or {final}-rc.<n>")
    candidates = {
        ref["ref"].removeprefix("refs/tags/"): commit_of(repository, ref["object"])
        for ref in ask(f"repos/{repository}/git/matching-refs/tags/{final}-rc.")
    }
    here = [name for name, target in candidates.items() if target == commit]
    if is_candidate:
        if here != [tag]:
            raise SystemExit(
                f"CANDIDATE_TAG_REPEATED: {commit} carries {here or 'no such tag'}; "
                "each candidate tag needs a commit of its own"
            )
        print(f"{tag} builds the candidate set of {commit}")
        return 0
    if not candidates:
        print(f"no candidate tag exists for {final}; this run builds the set")
        return 0
    if len(here) != 1:
        raise SystemExit(
            f"CANDIDATE_OTHER_COMMIT: {commit} carries {here or 'none'} "
            f"of {sorted(candidates)}"
        )
    run = finished_set(repository, commit, here[0])
    place = ask(f"repos/{repository}/compare/main...{commit}")["status"]
    if place not in ("identical", "behind"):
        raise SystemExit(f"CANDIDATE_NOT_ON_MAIN: {commit} is {place}")
    note("run", str(run))
    print(f"{tag} takes over the set of {here[0]} from run {run} and builds nothing")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
