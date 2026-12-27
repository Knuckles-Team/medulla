"""The workspace-hack crate, its gate, and its effect on single-crate builds.

MEDULLA-CONTRACT-R069 (rollup), R069.1 (the crate), R069.2 (the gate) and R069.3 (the
proof). The gate is `cargo xtask workspace-hack`. The gate tests drive it against a
fixture workspace so they do not depend on the real crate set: two members that use
one outside dependency with different feature sets, a generated hack crate, then a
stale one. They need cargo and the pinned `cargo-hakari` and skip where either is
missing; the gate runs on a build host.
"""

from __future__ import annotations

import os
import shutil
import subprocess
from pathlib import Path

import pytest
import tomllib

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
PINNED = "0.9.39"


def _tool(
    *args: str, cwd: Path, check: bool = True
) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(args, cwd=cwd, capture_output=True, text=True)
    if check:
        assert proc.returncode == 0, f"{args}: {proc.stdout}{proc.stderr}"
    return proc


def _need_hakari() -> None:
    if not shutil.which("cargo"):
        pytest.skip("cargo is unavailable here; this gate runs on a build host")
    probe = subprocess.run(
        ["cargo", "hakari", "--version"], capture_output=True, text=True
    )
    if probe.returncode != 0:
        pytest.skip("cargo-hakari is unavailable here; this gate runs on a build host")


def _gate(fixture: Path) -> subprocess.CompletedProcess[str]:
    return _tool(
        "cargo", "run", "-q", "-p", "medulla-xtask", "--",
        "workspace-hack", "--root", str(fixture),
        cwd=ROOT, check=False,
    )  # fmt: skip


def _member(ws: Path, name: str, features: str) -> None:
    crate = ws / "crates" / name
    (crate / "src").mkdir(parents=True)
    (crate / "src" / "lib.rs").write_text("", encoding="utf-8")
    (crate / "Cargo.toml").write_text(
        f'[package]\nname = "{name}"\nversion = "0.0.0"\nedition = "2021"\n'
        "publish = false\n\n"
        f'[dependencies]\nshared = {{ path = "../../../shared", {features} }}\n',
        encoding="utf-8",
    )


@pytest.fixture
def fixture_workspace(tmp_path: Path) -> Path:
    """Two members share one outside dependency with differing features."""
    _need_hakari()
    shared = tmp_path / "shared"
    (shared / "src").mkdir(parents=True)
    (shared / "src" / "lib.rs").write_text("", encoding="utf-8")
    (shared / "Cargo.toml").write_text(
        '[package]\nname = "shared"\nversion = "0.1.0"\nedition = "2021"\n\n'
        "[features]\nf = []\ng = []\n",
        encoding="utf-8",
    )
    ws = tmp_path / "ws"
    ws.mkdir()
    (ws / "Cargo.toml").write_text(
        '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n', encoding="utf-8"
    )
    _member(ws, "left", "features = []")
    _member(ws, "right", 'features = ["f"]')
    _tool("cargo", "hakari", "init", "crates/fixture-hack", "--yes", cwd=ws)
    _tool("cargo", "hakari", "generate", cwd=ws)
    _tool("cargo", "hakari", "manage-deps", "--yes", cwd=ws)
    return ws


# spec: MEDULLA-CONTRACT-R069
# spec: MEDULLA-CONTRACT-R069.2
@pytest.mark.spec("MEDULLA-CONTRACT-R069")
@pytest.mark.spec("MEDULLA-CONTRACT-R069.2")
def test_generated_crate_matches_a_fresh_generation(fixture_workspace: Path) -> None:
    fresh = _gate(fixture_workspace)
    assert fresh.returncode == 0, fresh.stdout + fresh.stderr

    # A member asks for a feature the checked-in crate lacks: the gate must fail
    # and show the diff.
    right = fixture_workspace / "crates" / "right" / "Cargo.toml"
    right.write_text(
        right.read_text(encoding="utf-8").replace(
            'features = ["f"]', 'features = ["f", "g"]'
        ),
        encoding="utf-8",
    )
    stale = _gate(fixture_workspace)
    assert stale.returncode != 0
    assert "stale" in stale.stderr
    assert '"g"' in stale.stderr, stale.stderr


# spec: MEDULLA-CONTRACT-R069.2
def test_a_different_tool_version_is_refused(tmp_path: Path, monkeypatch) -> None:
    """The tool that stands first on the path names another version than the pin."""
    _need_hakari()
    other = tmp_path / "cargo-hakari"
    other.write_text("#!/bin/sh\necho cargo-hakari 0.0.1\n", encoding="utf-8")
    other.chmod(0o755)
    monkeypatch.setenv("PATH", f"{tmp_path}{os.pathsep}{os.environ['PATH']}")
    named = _tool("cargo", "hakari", "--version", cwd=tmp_path).stdout.split()[-1]
    assert named not in ("", PINNED), named
    gate = _gate(ROOT)
    assert gate.returncode != 0
    assert "HAKARI_VERSION_MISMATCH" in gate.stderr, gate.stderr


def test_the_pin_is_one_value_everywhere() -> None:
    boot = (ROOT / "scripts" / "bootstrap.sh").read_text(encoding="utf-8")
    gate = (ROOT / "tools" / "xtask" / "src" / "workspace_hack.rs").read_text(
        encoding="utf-8"
    )
    assert f"hakari_version={PINNED}" in boot
    assert f'PINNED_VERSION: &str = "{PINNED}"' in gate
    assert "HAKARI_VERSION_MISMATCH" in gate


HACK = "medulla-workspace-hack"
RELEASE_TRIPLES = {
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
}


def _members() -> dict[str, Path]:
    """Every workspace crate manifest: the facade, `tools/*` and every `crates/*`."""
    manifests = [ROOT / "Cargo.toml", *sorted((ROOT / "tools").glob("*/Cargo.toml"))]
    manifests += sorted((ROOT / "crates").glob("*/Cargo.toml"))
    found: dict[str, Path] = {}
    for manifest in manifests:
        package = tomllib.loads(manifest.read_text(encoding="utf-8")).get("package")
        if package:
            found[package["name"]] = manifest
    return found


# spec: MEDULLA-CONTRACT-R069.1
@pytest.mark.spec("MEDULLA-CONTRACT-R069.1")
def test_every_member_depends_on_the_workspace_hack() -> None:
    config = tomllib.loads(
        (ROOT / ".config" / "hakari.toml").read_text(encoding="utf-8")
    )
    assert config["hakari-package"] == HACK
    assert config["dep-format-version"] == "4"
    assert config["resolver"] == "2"
    assert config["exact-versions"] is True
    assert set(config["platforms"]) == RELEASE_TRIPLES
    boot = (ROOT / "scripts" / "bootstrap.sh").read_text(encoding="utf-8")
    assert f"hakari_version={PINNED}" in boot

    members = _members()
    assert HACK in members, "the generated crate is a workspace member"
    assert len(members) > 100, "the member universe must not be empty"
    hack = tomllib.loads(members[HACK].read_text(encoding="utf-8"))
    assert hack["package"]["publish"] is False
    assert (members[HACK].parent / "src" / "lib.rs").is_file()
    # `cargo hakari manage-deps` defines its universe the same way: a crate is
    # managed if it is not the hack itself and is not excluded from traversal or
    # the final output — excluded crates carry no hack line by design (e.g.
    # medulla-xtask stays off the generated crate so CI's first build is fast).
    excluded = set(
        config.get("traversal-excludes", {}).get("workspace-members", [])
    ) | set(config.get("final-excludes", {}).get("workspace-members", []))
    missing = [
        name
        for name, manifest_path in members.items()
        if name != HACK
        and name not in excluded
        and not _hack_dep_sections(
            tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        )
    ]
    assert not missing, f"members without the workspace-hack dependency: {missing}"


def _hack_dep_sections(manifest: dict) -> list[str]:
    """The manifest sections whose lines declare the workspace-hack dependency.

    Mirrors `cargo hakari manage-deps` (the pinned 0.9.39): an unconditional
    `[dependencies]` line counts as present; a line under any `[target.*]`
    section counts as present and is never rewritten — "crates that
    deliberately gate the workspace-hack (for example, to keep it out of builds
    on certain platforms) are left alone" (MEDULLA-CONTRACT-R069.4).
    """
    sections = []
    if HACK in manifest.get("dependencies", {}):
        sections.append("dependencies")
    for cfg, section in manifest.get("target", {}).items():
        for kind in ("dependencies", "build-dependencies"):
            if HACK in section.get(kind, {}):
                sections.append(f"target[{cfg}][{kind}]")
    return sections


# spec: MEDULLA-CONTRACT-R069.4
@pytest.mark.spec("MEDULLA-CONTRACT-R069.4")
def test_the_wasm_closure_members_gate_the_hack_dep() -> None:
    """Every member that gates the hack dep gates it against wasm32 only.

    The unified feature set turns on tokio "full", whose `net` feature compiles
    mio, and mio does not build for wasm32-unknown-unknown. The members of the
    method-codec WASM closure therefore carry the hack dependency under
    `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]` (MEDULLA-CONTRACT-
    R069.4). A gate that does not name wasm32 under a negation could still apply
    to a wasm32 build and is refused here; a member carrying both a gated and an
    unconditional line is refused too. The end-to-end proof that the closure
    itself links no hack (hence no tokio, hence no mio) is the build test below.
    """
    members = _members()
    bad = []
    for name, manifest_path in members.items():
        if name == HACK:
            continue
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        gated_cfgs = [
            cfg
            for cfg, section in manifest.get("target", {}).items()
            if any(
                HACK in section.get(kind, {})
                for kind in ("dependencies", "build-dependencies")
            )
        ]
        for cfg in gated_cfgs:
            compact = "".join(cfg.split())
            if "wasm32" not in compact or "not(" not in compact:
                bad.append(f"{name}: gate {cfg} does not exclude wasm32")
        if gated_cfgs and HACK in manifest.get("dependencies", {}):
            bad.append(f"{name}: carries both a gated and an unconditional hack dep")
    assert not bad, f"members whose wasm32 gate is unsound: {bad}"
    # The stable core of the defect the gate fixes: the codec and the three
    # direct type crates it links must all gate the dep out of wasm32.
    for name in (
        "medulla-method-codec",
        "medulla-types",
        "medulla-query-types",
        "medulla-protocol-types",
    ):
        sections = _hack_dep_sections(
            tomllib.loads(members[name].read_text(encoding="utf-8"))
        )
        assert sections and all(s.startswith("target[") for s in sections), (
            f"{name} must gate the workspace-hack dep out of wasm32, found {sections}"
        )


# spec: MEDULLA-CONTRACT-R069.4
@pytest.mark.spec("MEDULLA-CONTRACT-R069.4")
def test_the_method_codec_builds_for_wasm32() -> None:
    """The exact command the release `method-codec` job runs (build host).

    The regression proof for the defect MEDULLA-CONTRACT-R069.4 fixes: before
    the gate, `cargo build --locked -p medulla-method-codec --lib --profile
    method-codec --target wasm32-unknown-unknown` died inside mio 1.2.4 (the
    workspace-hack's tokio "full" pulls tokio `net`, which compiles mio, which
    does not build for wasm32). Skips where cargo or the toolchain's wasm32
    target is unavailable; CI runs the same command in `.github/workflows/
    release.yml` job `method-codec` and `.github/workflows/ci.yml` job
    `language-clients`.
    """
    if not shutil.which("cargo") or not shutil.which("rustup"):
        pytest.skip("cargo/rustup are unavailable here; this gate runs on a build host")
    installed = subprocess.run(
        ["rustup", "target", "list", "--installed"],
        capture_output=True,
        text=True,
    ).stdout
    if "wasm32-unknown-unknown" not in installed:
        pytest.skip("the wasm32 target is not installed here; CI installs it")
    proc = subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "-p",
            "medulla-method-codec",
            "--lib",
            "--profile",
            "method-codec",
            "--target",
            "wasm32-unknown-unknown",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr


def _features(
    *cargo_tree_args: str, edges: str = "normal,build"
) -> dict[str, frozenset[str]]:
    """Enabled features of every third-party dependency in one `cargo tree` closure.

    Keyed `name vX`. Dev-dependency edges are left out (the workspace-hack crate
    unifies normal and build dependencies), and so are workspace crates (their own
    features are not unified by it).

    `cargo tree` lists a package once per edge and `{f}` shows the features that
    edge activated, so the features a package actually carries in the closure is
    the UNION over its edges: a proc-macro dependency reached by dozens of edges
    shows its full set on most lines and an empty or reduced set on the few
    edges that need none of it. Reading the last line would therefore record the
    reduced set and compare it against the unified `--workspace` set; the union
    is what the build activates, so that is what the proof compares.
    """
    out = _tool(
        "cargo", "tree", "--locked", "-e", edges, "--prefix", "none",
        "--format", "{p}|{f}", *cargo_tree_args,
        cwd=ROOT,
    ).stdout  # fmt: skip
    found: dict[str, set[str]] = {}
    for line in out.splitlines():
        package, _, enabled = line.partition("|")
        fields = package.split()
        if len(fields) < 2 or "(/" in package:
            continue
        name, version = fields[:2]
        enabled = enabled.removesuffix(" (*)").removesuffix(" (proc-macro)")
        found.setdefault(f"{name} {version}", set()).update(
            filter(None, enabled.split(","))
        )
    return {key: frozenset(value) for key, value in found.items()}


# spec: MEDULLA-CONTRACT-R069.3
@pytest.mark.spec("MEDULLA-CONTRACT-R069.3")
def test_single_crate_build_uses_the_workspace_feature_set() -> None:
    _need_hakari()
    closures = [("-p", "medulla-types"), ("-p", "medulla-h-graph"), ("--workspace",)]
    low, high, workspace = (_features(*closure) for closure in closures)
    # The build script of tree-sitter has its own `serde_json` with `preserve_order`,
    # which is never unified (`.config/hakari.toml`), so this one crate is compared on
    # the normal edges, the ones that end up in a shipped binary.
    normal = [_features(*closure, edges="normal") for closure in closures]
    for found, linked in zip((low, high, workspace), normal, strict=True):
        name = next(key for key in linked if key.startswith("serde_json "))
        assert "preserve_order" not in linked[name]
        found[name] = linked[name]
    shared = sorted(
        dep for dep in low.keys() & high.keys() if dep not in {f"{HACK} v0.1.0"}
    )
    assert len(shared) > 20, "the two closures must share dependencies"
    differing = [
        dep for dep in shared if not low[dep] == high[dep] == workspace.get(dep)
    ]
    assert not differing, f"feature sets differ for: {differing}"
