"""Release artifacts build from their declared dependency closure.

MEDULLA-CONTRACT-R069.5.

The workspace-hack crate unifies every member's dependencies for development builds
(MEDULLA-CONTRACT-R069). The release wheel and server jobs reduce it to an empty crate
before they compile, so a cold release build compiles only what the shipped crates
declare. These tests run the reduction on copies of the real manifest and lock and on
small synthetic locks; they need no cargo.
"""

from __future__ import annotations

import importlib.util
import os
import shutil
import subprocess
from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]


def _load_closure():
    path = ROOT / "scripts" / "release_dependency_closure.py"
    spec = importlib.util.spec_from_file_location("release_dependency_closure", path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


closure = _load_closure()

HACK_MANIFEST = Path("crates") / closure.HACK / "Cargo.toml"


def _copy_tree(dest: Path) -> Path:
    (dest / HACK_MANIFEST).parent.mkdir(parents=True)
    shutil.copyfile(ROOT / HACK_MANIFEST, dest / HACK_MANIFEST)
    shutil.copyfile(ROOT / "Cargo.lock", dest / "Cargo.lock")
    return dest


def _hack_block(lock: str) -> str:
    blocks = [b.group(0) for b in closure._blocks(lock)]
    return next(b for b in blocks if closure._name(b) == closure.HACK)


# spec: MEDULLA-CONTRACT-R069.5
def test_release_build_drops_the_unified_set(tmp_path: Path) -> None:
    tree = _copy_tree(tmp_path)
    before = (tree / "Cargo.lock").read_text(encoding="utf-8")
    assert closure._deps(_hack_block(before)), "the generated crate names dependencies"

    assert closure.reduce_tree(tree) is True

    manifest = (tree / HACK_MANIFEST).read_text(encoding="utf-8")
    section = manifest.split(closure.BEGIN, 1)[1].split(closure.END, 1)[0]
    assert section.strip() == "", "no generated dependency section survives"
    after = (tree / "Cargo.lock").read_text(encoding="utf-8")
    assert closure._deps(_hack_block(after)) == []
    # Every lock entry stays reachable from a path package, so `--locked` resolves
    # the reduced tree to exactly this lock.
    blocks = closure._blocks(after)
    hack = next(b for b in blocks if closure._name(b.group(0)) == closure.HACK)
    assert closure._unreachable_without(blocks, hack) == []
    # Only the generated crate's own entry changed.
    assert len(closure._blocks(before)) == len(blocks)
    assert before.replace(_hack_block(before), "") == after.replace(
        _hack_block(after), ""
    )
    # Both release passes run it; the second run changes nothing.
    assert closure.reduce_tree(tree) is False
    assert (tree / "Cargo.lock").read_text(encoding="utf-8") == after


_SYNTHETIC = """\
version = 4

[[package]]
name = "member"
version = "0.1.0"
dependencies = [
 "medulla-workspace-hack",
 "shared",
]

[[package]]
name = "medulla-workspace-hack"
version = "0.1.0"
dependencies = [
 "only-through-hack",
 "shared",
]

[[package]]
name = "only-through-hack"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "shared"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"""


def _synthetic_tree(tmp_path: Path, lock: str) -> Path:
    (tmp_path / HACK_MANIFEST).parent.mkdir(parents=True)
    (tmp_path / HACK_MANIFEST).write_text(
        f'[package]\nname = "{closure.HACK}"\n\n{closure.BEGIN}\n[dependencies]\n'
        f'shared = {{ version = "1" }}\n{closure.END}\n',
        encoding="utf-8",
    )
    (tmp_path / "Cargo.lock").write_text(lock, encoding="utf-8")
    return tmp_path


# spec: MEDULLA-CONTRACT-R069.5
def test_a_dependency_only_the_generated_crate_reaches_is_refused(
    tmp_path: Path,
) -> None:
    tree = _synthetic_tree(tmp_path, _SYNTHETIC)
    with pytest.raises(closure.ClosureError, match="only-through-hack 1.0.0"):
        closure.reduce_tree(tree)
    assert (tree / "Cargo.lock").read_text(encoding="utf-8") == _SYNTHETIC
    assert closure.BEGIN + "\n[dependencies]" in (tree / HACK_MANIFEST).read_text(
        encoding="utf-8"
    )
    assert closure.main(["--root", str(tree)]) == 1


# spec: MEDULLA-CONTRACT-R069.5
def test_a_tree_without_the_generated_section_is_refused(tmp_path: Path) -> None:
    lock = _SYNTHETIC.replace(' "only-through-hack",\n', "")
    tree = _synthetic_tree(tmp_path, lock)
    (tree / HACK_MANIFEST).write_text('[package]\nname = "x"\n', encoding="utf-8")
    with pytest.raises(closure.ClosureError, match="HAKARI SECTION"):
        closure.reduce_tree(tree)
    assert (tree / "Cargo.lock").read_text(encoding="utf-8") == lock


# spec: MEDULLA-CONTRACT-R069.5
@pytest.mark.parametrize("action", ["folded-wheel", "server-binary"])
def test_every_release_compile_follows_the_reduction(action: str) -> None:
    spec = yaml.safe_load(
        (ROOT / ".github" / "actions" / action / "action.yml").read_text(
            encoding="utf-8"
        )
    )
    first = spec["runs"]["steps"][0]
    assert first["run"] == "python scripts/release_dependency_closure.py"
    assert first["shell"] == "bash"


# What a build with the generated set has and the release build does not, for the
# server executable on x86_64 Linux. A name is allowed only with the reason why it
# changes nothing a caller, a client or a stored row can see.
ONLY_API = "adds functions or types to the library, changes none"
SERVER_DIFFERENCES = {
    "hyper-rustls": "outbound HTTP/2; a release speaks HTTP/1.1 to remote services",
    "hyper-util": "outbound HTTP/2; a release speaks HTTP/1.1 to remote services",
    "reqwest": "outbound HTTP/2 as above; `form` and `json` build requests",
    "libc": ONLY_API,
    "object": ONLY_API,
    "phf_shared": ONLY_API,
    "rand": ONLY_API,
    "rustix": ONLY_API,
    "semver": ONLY_API,
    "serde_json": "`alloc` is implied by `std`",
    "tokio": "adds functions; `parking_lot` is the type of its inner locks",
    "whoami": "the wasm back ends, not compiled on this platform",
    "x509-cert": ONLY_API,
}
SERVER = ("--features", "full,ast-extended,source-duckdb,dataframe")


def _linked_features(tree: Path, *artifact: str) -> dict[str, dict[str, set[str]]]:
    """``{crate: {version: features}}`` of every crate linked into one artifact."""
    out = subprocess.run(
        [
            *("cargo", "tree", "--locked", "-e", "normal,no-proc-macro"),
            *("--prefix", "none", "--format", "{p}|{f}"),
            *("--target", "x86_64-unknown-linux-gnu", *artifact),
        ],
        cwd=tree,
        capture_output=True,
        text=True,
    )
    assert out.returncode == 0, out.stderr
    found: dict[str, dict[str, set[str]]] = {}
    for line in out.stdout.splitlines():
        package, _, enabled = line.partition("|")
        fields = package.split()
        if len(fields) < 2:
            continue
        features = found.setdefault(fields[0], {}).setdefault(fields[1], set())
        features.update(filter(None, enabled.removesuffix(" (*)").split(",")))
    return found


def _linked_tree(dest: Path) -> Path:
    """The source tree as links, with its own manifest and lock for the reduction."""
    skipped = shutil.ignore_patterns(".git", "target*", "node_modules", ".venv")
    shutil.copytree(ROOT, dest, ignore=skipped, copy_function=os.symlink, symlinks=True)
    for path in (HACK_MANIFEST, Path("Cargo.lock")):
        (dest / path).unlink()
        shutil.copyfile(ROOT / path, dest / path)
    return dest


# spec: MEDULLA-CONTRACT-R069.5
@pytest.mark.spec("MEDULLA-CONTRACT-R069.5")
def test_the_tested_server_has_the_features_of_the_released_one(tmp_path: Path) -> None:
    if not shutil.which("cargo"):
        pytest.skip("cargo is unavailable here; this test runs on a build host")
    tested = _linked_features(ROOT, *SERVER)
    tree = _linked_tree(tmp_path / "release")
    assert closure.reduce_tree(tree) is True
    released = _linked_features(tree, *SERVER)

    assert len(released) > 500, "the server closure must not be empty"
    assert "preserve_order" not in set().union(
        *tested["serde_json"].values(), *released["serde_json"].values()
    )
    assert not released.keys() - tested.keys()
    differing = {
        name
        for name, versions in released.items()
        for version, features in versions.items()
        if tested[name].get(version) != features
    }
    assert differing == SERVER_DIFFERENCES.keys()
