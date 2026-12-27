#!/usr/bin/env python3
"""Check that no code behind a feature is lost from a shipped build.

MEDULLA-CONTRACT-R066.7. A crate split can leave a feature behind: the new crate has it,
its own tests turn it on, and the release build compiles the code out in silence. For
each shipped build this script resolves the features as cargo does (normal dependencies
only) and compares them with the features that guard code in each crate. The tests of a
crate turn all of them on.

* A feature that is on in one crate of a build and off in another one that guards code
  with it is refused, unless ``PARTLY_ON`` names that crate and says why.
* A feature that is off in the whole build is refused, unless ``LEFT_OUT`` says why.
* A feature that only tests may use is refused when a shipped build turns it on.
* An entry of the two lists that no longer applies is refused.
* A crate of the server that is a ``cdylib`` and a library at once is refused: cargo
  can then not start it before all its dependencies have generated their code.

Usage: check_release_features.py [--root PATH] [--list]. Exit status 0 when all pass.
"""

from __future__ import annotations

import argparse
import re
import sys
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import tomllib

ROOT = Path(__file__).resolve().parents[1]
GUARD = re.compile(r'\bfeature\s*=\s*"([^"]+)"')
#: A line that holds only a comment; a feature named there guards nothing.
COMMENT = re.compile(r"^\s*//.*$", re.MULTILINE)
SERVER_SCRIPT = Path("scripts/build_release_server.sh")

#: Only tests may turn these on.
TEST_ONLY = frozenset(
    "chaos harness live-object-store request-policy-fixture test-ambient-auth "
    "test-support".split()
)

_CLUSTER = "the shipped server is built without clustering (feature `cluster`)"
_QUANTUM = "the simulators and the hardware adapters are not in the release"
_CONTRACT = "the modality contract is used by the conformance tests only"

#: feature -> (crates that guard code with it and do not get it, why that is right)
PARTLY_ON: dict[str, tuple[frozenset[str], str]] = {
    "compute-dist": (
        frozenset(
            (
                "medulla-h-admin medulla-h-txn medulla-persistence "
                "medulla-raft-command medulla-raft-xshard medulla-server-api "
                "medulla-server-graph medulla-server-ops medulla-store "
                "medulla-store-apply"
            ).split()
        ),
        _CLUSTER,
    ),
    "contract": (
        frozenset(
            (
                "medulla-compute-assemble medulla-epistemic medulla-graph-algos "
                "medulla-lake medulla-reasoner medulla-shacl medulla-shex "
                "medulla-stream medulla-tensor medulla-text"
            ).split()
        ),
        _CONTRACT,
    ),
    "raft": (
        frozenset(
            (
                "medulla-engine medulla-h-admin-content medulla-h-admin-schema "
                "medulla-h-graph medulla-h-ingest-repository medulla-h-jobs "
                "medulla-h-jobs-executor-quality "
                "medulla-h-query-read-explain-handlers medulla-h-txn "
                "medulla-server "
                "medulla-server-consensus medulla-server-graph "
                "medulla-server-graph-served-methods medulla-server-router "
                "medulla-server-router-arms "
                "medulla-server-router-arms-request-boundary"
            ).split()
        ),
        _CLUSTER,
    ),
}

#: feature -> why no shipped build has it
LEFT_OUT: dict[str, str] = {
    "contract": _CONTRACT,
    "arrow-ipc": "an export format of the chart store that no caller asks for",
    "asr": "speech needs a model or a native runtime",
    "asr-native": "speech needs a model or a native runtime",
    "asr-whisper": "speech needs a model or a native runtime",
    "blob-s3": "the product bundles link no object-store library",
    "calvin": _CLUSTER,
    "cdc-kafka": "links a system C library",
    "cold-tier-s3": "the product bundles link no object-store library",
    "complex": "serves the quantum simulator only",
    "contract-schema": "writes the published contract at build time",
    "cypher-graphlearn": "the served methods run this work, not Cypher",
    "cypher-mining": "the served methods run this work, not Cypher",
    "dev-scope-grant": "a production build must not have the development grant",
    "evaluate": "the server serves this kernel, not the Python wheel",
    "federation-opensearch": "a declared adapter that no release ships yet",
    "gpu-cuda": "needs a native toolkit that the release hosts do not have",
    "graph-copy": "a maintenance tool for test builds",
    "ingress": "speech needs a model or a native runtime",
    "lineage-transport": "a declared adapter that no release ships yet",
    "lineage-transport-kafka": "links a system C library",
    "lz4": "the alternative to the default codec",
    "motif": "needs a library that the Python kernel wheel leaves out",
    "nonblocking": _CLUSTER,
    "obda-wire": "a declared adapter that no release ships yet",
    "object-archive": "the product bundles link no object-store library",
    "object-store": "the product bundles link no object-store library",
    "par-runtime": "the parallel runtime is opt-in",
    "path-persist": "the index is built again at start",
    "policy_export": "a declared adapter that no release ships yet",
    "probabilistic": "the query operator is opt-in",
    "pyo3-engine": "the Python binding is a crate of its own",
    "python": "only the kernel wheel has Python bindings",
    "quantum": _QUANTUM,
    "quantum-agent-api": _QUANTUM,
    "ros2-bridge": "needs a native toolkit that the release hosts do not have",
    "ros2-dds": "needs a native toolkit that the release hosts do not have",
    "ros2-rmw": "needs a native toolkit that the release hosts do not have",
    "sql-text": "the kernel wheel and the client codec take no SQL text",
    "sparql-fuseki": "a declared adapter that no release ships yet",
    "tts": "speech needs a model or a native runtime",
}


@dataclass(frozen=True)
class Build:
    """One shipped build: its root crate and the features its command names."""

    name: str
    crate: str
    features: tuple[str, ...]
    #: False: a library with a small set of its own; only the test-only rule holds.
    compared: bool = True


def shipped_builds(root: Path) -> list[Build]:
    """Read the feature sets from the files that the release builds use."""
    script = (root / SERVER_SCRIPT).read_text(encoding="utf-8")
    named = re.findall(r"--features[ =]([a-z0-9_,-]+)", script)
    if len(named) != 1:
        raise SystemExit(f"{SERVER_SCRIPT}: expected one --features, found {named}")
    project = tomllib.loads((root / "pyproject.toml").read_text(encoding="utf-8"))
    binding = project["tool"]["maturin"]["features"]
    return [
        Build("server", "medulla-engine", tuple(named[0].split(","))),
        Build("python binding", "medulla-pyengine", tuple(binding), compared=False),
        Build("numeric kernel", "medulla-numeric", ("python",)),
        Build("client codec", "medulla-method-codec", ()),
    ]


class Workspace:
    """The manifests of the workspace and the features that guard code in each crate."""

    def __init__(self, root: Path) -> None:
        self.manifests: dict[str, dict[str, Any]] = {}
        self.guards: dict[str, frozenset[str]] = {}
        for path in [root / "Cargo.toml", *sorted(root.glob("crates/*/Cargo.toml"))]:
            manifest = tomllib.loads(path.read_text(encoding="utf-8"))
            name = manifest["package"]["name"]
            self.manifests[name] = manifest
            self.guards[name] = _guards(path.parent / "src")

    def dependencies(self, crate: str) -> dict[str, tuple[str, dict[str, Any]]]:
        """Normal dependencies: name in the manifest -> (package, specification)."""
        manifest = self.manifests[crate]
        tables = [manifest.get("dependencies", {})]
        tables += [
            t.get("dependencies", {}) for t in manifest.get("target", {}).values()
        ]
        found = {}
        for table in tables:
            for name, spec in table.items():
                spec = spec if isinstance(spec, dict) else {}
                found[name] = (spec.get("package", name), spec)
        return found

    def resolve(self, build: Build) -> dict[str, set[str]]:
        """The features of every workspace crate of the build."""
        enabled: dict[str, set[str]] = defaultdict(set)
        stack = [(build.crate, f) for f in ("", "default", *build.features)]
        seen: set[tuple[str, str]] = set()
        waiting: dict[tuple[str, str], list[str]] = defaultdict(list)
        while stack:
            crate, feature = stack.pop()
            if (crate, feature) in seen or crate not in self.manifests:
                continue
            seen.add((crate, feature))
            enabled[crate].add(feature)
            named = self.manifests[crate].get("features", {})
            dependencies = self.dependencies(crate)
            if feature == "":
                for name, (_, spec) in dependencies.items():
                    if not spec.get("optional"):
                        stack += self._open(dependencies, name)
            for entry in named.get(feature, []):
                target, _, wanted = entry.partition("/")
                weak, target = target.endswith("?"), target.rstrip("?")
                if entry.startswith("dep:"):
                    name = entry[4:]
                    stack += self._open(dependencies, name)
                    package = dependencies[name][0]
                    stack += [(package, f) for f in waiting.pop((crate, name), [])]
                    enabled[crate].add(f"dep:{name}")
                elif not wanted:
                    stack.append((crate, entry))
                elif target in dependencies:
                    package, spec = dependencies[target]
                    opened = f"dep:{target}" in enabled[crate]
                    if weak and spec.get("optional") and not opened:
                        waiting[(crate, target)].append(wanted)
                        continue
                    if spec.get("optional") and not weak:
                        stack.append((crate, target))
                        stack += self._open(dependencies, target)
                        enabled[crate].add(f"dep:{target}")
                    stack.append((package, wanted))
            if feature not in named and feature in dependencies:
                stack += self._open(dependencies, feature)
                enabled[crate].add(f"dep:{feature}")
        return enabled

    def _open(
        self, dependencies: dict[str, tuple[str, dict[str, Any]]], name: str
    ) -> list[tuple[str, str]]:
        package, spec = dependencies[name]
        wanted = ["", *spec.get("features", [])]
        if spec.get("default-features", True):
            wanted.append("default")
        return [(package, feature) for feature in wanted]


def _guards(source: Path) -> frozenset[str]:
    """The features that guard code of a crate, files with only tests left out."""
    found: set[str] = set()
    for path in source.rglob("*.rs"):
        parts = path.relative_to(source).with_suffix("").parts
        if any(p == "tests" or p.endswith("_tests") for p in parts):
            continue
        code = COMMENT.sub("", path.read_text(encoding="utf-8"))
        found.update(GUARD.findall(code))
    return frozenset(found)


def differences(
    workspace: Workspace, build: Build
) -> dict[str, tuple[set[str], set[str]]]:
    """feature -> (crates that guard code with it and get it, crates that do not)."""
    enabled = workspace.resolve(build)
    table: dict[str, tuple[set[str], set[str]]] = defaultdict(lambda: (set(), set()))
    for crate, features in enabled.items():
        for feature in workspace.guards[crate]:
            table[feature][feature not in features].add(crate)
    return table


def findings(root: Path) -> list[str]:
    """One line for each violation; empty means pass."""
    workspace = Workspace(root)
    found: list[str] = []
    partly_used: dict[str, set[str]] = defaultdict(set)
    left_out_used: set[str] = set()
    for build in shipped_builds(root):
        enabled = workspace.resolve(build)
        for crate, features in sorted(enabled.items()):
            for feature in sorted(TEST_ONLY & features):
                found.append(f"{build.name}: {crate} is built with {feature}")
            kinds = workspace.manifests[crate].get("lib", {}).get("crate-type", [])
            if build.name == "server" and "cdylib" in kinds and len(kinds) > 1:
                found.append(f"{build.name}: {crate} is a cdylib and {kinds} at once")
        if not build.compared:
            continue
        for feature, (on, off) in sorted(differences(workspace, build).items()):
            if not off or feature in TEST_ONLY:
                continue
            if not on:
                left_out_used.add(feature)
                if feature not in LEFT_OUT:
                    found.append(
                        f"{build.name}: no crate gets {feature}, which guards code in "
                        + ", ".join(sorted(off))
                    )
                continue
            allowed = PARTLY_ON.get(feature, (frozenset(), ""))[0]
            partly_used[feature] |= off & allowed
            for crate in sorted(off - allowed):
                found.append(
                    f"{build.name}: {crate} guards code with {feature} "
                    f"and does not get it, but {min(on)} does"
                )
    for feature, (crates, _) in sorted(PARTLY_ON.items()):
        for crate in sorted(crates - partly_used[feature]):
            found.append(f"PARTLY_ON names {feature} for {crate} without need")
    for feature in sorted(LEFT_OUT.keys() - left_out_used):
        found.append(f"LEFT_OUT names {feature} without need")
    return found


def main(argv: list[str] | None = None) -> int:
    """Print the findings, or with --list every difference with its reason."""
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--list", action="store_true")
    args = parser.parse_args(argv)
    if args.list:
        workspace = Workspace(args.root)
        for build in filter(lambda b: b.compared, shipped_builds(args.root)):
            print(f"{build.name}: {build.crate} {','.join(build.features)}")
            for feature, (on, off) in sorted(differences(workspace, build).items()):
                if off and feature not in TEST_ONLY:
                    why = PARTLY_ON[feature][1] if on else LEFT_OUT[feature]
                    print(f"  {feature}: off in {', '.join(sorted(off))}: {why}")
    found = findings(args.root)
    for line in found:
        print(line, file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    raise SystemExit(main())
