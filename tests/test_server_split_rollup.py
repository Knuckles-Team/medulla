"""Server-split crate backbone, downward-only layering (MEDULLA-CONTRACT-R056)."""

from __future__ import annotations

import re
from pathlib import Path

import pytest
import tomllib

REPO = Path(__file__).resolve().parents[1]
pytestmark = pytest.mark.no_engine

# Rollup layer order: a crate may depend only on crates earlier in this list.
BACKBONE = (
    "medulla-kernel",
    "medulla-store",
    "medulla-server-api",
    "medulla-persistence",
    "medulla-raft",
    "medulla-wire",
    "medulla-server",
)


# Step 6 handler crates: one per domain, depending on server-api and leaf crates only.
HANDLERS = (
    "medulla-handler-compute",
    "medulla-handler-ingest",
    "medulla-handler-graph",
    "medulla-handler-jobs",
)
HANDLER_FORBIDDEN = {
    "medulla-server",
    "medulla-server-router",
    "medulla-server-router-arms",
    "medulla-wire",
    *HANDLERS,
}


def _members() -> set[str]:
    workspace = tomllib.loads((REPO / "Cargo.toml").read_text())["workspace"]
    return {Path(member).name for member in workspace["members"]}


def _path_deps(crate: str) -> set[str]:
    manifest = tomllib.loads((REPO / "crates" / crate / "Cargo.toml").read_text())
    names: set[str] = set()
    for table in ("dependencies", "build-dependencies"):
        for name, spec in manifest.get(table, {}).items():
            if isinstance(spec, dict) and ("path" in spec or spec.get("workspace")):
                names.add(spec.get("package", name))
    return names


# The four handler crates whose seam traits (`DecideApi`, `QueryApi`, `AdminApi`,
# `TxnApi`) replace direct cross-handler calls (MEDULLA-CONTRACT-R056.8).
SEAM_HANDLERS = (
    "medulla-handler-decide",
    "medulla-handler-query",
    "medulla-handler-admin",
    "medulla-handler-txn",
)
# Crates above the kernel that the store (R056.2) and the kernel (R056.3) must not name.
UPPER_LAYER = tuple(
    crate for crate in BACKBONE if crate not in ("medulla-kernel", "medulla-store")
)


# Crates a lower layer must never name (R056.4, R056.6).
_FACADE_AND_ROUTER = {
    "medulla-server",
    "medulla-server-router",
    "medulla-server-router-arms",
    "medulla-wire",
}
_ABOVE_RAFT = _FACADE_AND_ROUTER
_ABOVE_PERSISTENCE = _FACADE_AND_ROUTER | {"medulla-raft"}


def _declares_module(crate: str, module: str) -> bool:
    pattern = re.compile(rf"^\s*(pub(\([a-z:]+\))?\s+)?mod\s+{module}\b", re.MULTILINE)
    return any(
        pattern.search(path.read_text())
        for path in (REPO / "crates" / crate / "src").rglob("*.rs")
    )


# Verifies MEDULLA-CONTRACT-R056.13: Lane order and parallel groups.
@pytest.mark.spec("MEDULLA-CONTRACT-R056")
@pytest.mark.spec("MEDULLA-CONTRACT-R056.13")
@pytest.mark.spec("MEDULLA-CONTRACT-R056.2")
@pytest.mark.spec("MEDULLA-CONTRACT-R056.3")
@pytest.mark.spec("MEDULLA-CONTRACT-R056.4")
@pytest.mark.spec("MEDULLA-CONTRACT-R056.6")
@pytest.mark.spec("MEDULLA-CONTRACT-R056.8")
def test_backbone_crates_exist_and_depend_only_downward() -> None:
    members = _members()
    missing = [crate for crate in BACKBONE if crate not in members]
    assert not missing, f"split backbone crates missing from the workspace: {missing}"
    upward = [
        f"{crate} -> {dep}"
        for index, crate in enumerate(BACKBONE)
        for dep in _path_deps(crate)
        if dep in BACKBONE[index + 1 :]
    ]
    assert not upward, f"backbone crates depend upward: {upward}"
    # R056.2: the store depends on the kernel and leaf crates only.
    store_deps = _path_deps("medulla-store")
    assert "medulla-kernel" in store_deps
    assert not store_deps & set(UPPER_LAYER), store_deps & set(UPPER_LAYER)
    assert not {d for d in store_deps if d.startswith(("medulla-handler-", "medulla-server"))}
    # R056.3: only the kernel declares `persist` and `store_authority`.
    for module in ("persist", "store_authority"):
        assert _declares_module("medulla-kernel", module), module
    assert not _declares_module("medulla-store", "store_authority")
    assert not _declares_module("medulla-server-api", "store_authority")
    assert not _declares_module("medulla-persistence", "store_authority")
    # R056.6: persistence sits on kernel, store and server-api; it names no replication,
    # wire, server facade, router or handler crate.
    persistence_deps = _path_deps("medulla-persistence")
    assert {"medulla-kernel", "medulla-store", "medulla-server-api"} <= persistence_deps
    assert not persistence_deps & _ABOVE_PERSISTENCE, (
        persistence_deps & _ABOVE_PERSISTENCE
    )
    assert not {d for d in persistence_deps if d.startswith("medulla-handler-")}
    # R056.4: replication sits above server-api and persistence; it names no wire,
    # server facade, router or handler crate.
    raft_deps = _path_deps("medulla-raft")
    assert {
        "medulla-kernel",
        "medulla-store",
        "medulla-server-api",
        "medulla-persistence",
    } <= raft_deps
    assert not raft_deps & _ABOVE_RAFT, raft_deps & _ABOVE_RAFT
    assert not {d for d in raft_deps if d.startswith("medulla-handler-")}
    # R056.8: the four seam handler crates hold no edge to each other.
    for crate in SEAM_HANDLERS:
        assert crate in members, crate
        edges = _path_deps(crate) & set(SEAM_HANDLERS)
        assert not edges, f"{crate} depends on {sorted(edges)}"


# The wire protocols of `medulla-wire`: (Cargo feature, `src/lib.rs` module).
WIRE_PROTOCOLS = (
    ("pgwire", "pgwire"),
    ("mysql-wire", "mysql_wire"),
    ("mssql-wire", "mssql_wire"),
    ("sqlite-wire", "sqlite_wire"),
    ("bolt-wire", "bolt_wire"),
)


@pytest.mark.spec("MEDULLA-CONTRACT-R056.9")
def test_wire_crate_gates_one_feature_per_protocol() -> None:
    manifest = tomllib.loads(
        (REPO / "crates" / "medulla-wire" / "Cargo.toml").read_text()
    )
    features = manifest.get("features", {})
    lib = (REPO / "crates" / "medulla-wire" / "src" / "lib.rs").read_text().splitlines()
    for feature, module in WIRE_PROTOCOLS:
        assert feature in features, f"medulla-wire has no feature {feature}"
        declared = [
            i for i, line in enumerate(lib) if line.strip() == f"pub mod {module};"
        ]
        assert len(declared) == 1, (
            f"medulla-wire declares {module} {len(declared)} times"
        )
        gate = f'#[cfg(feature = "{feature}")]'
        preceding = [
            line.strip() for line in lib[max(0, declared[0] - 3) : declared[0]]
        ]
        assert gate in preceding, f"{module} is not gated behind feature {feature}"
    # The wire crate is a sibling of the handler crates: no handler crate depends on it.
    handlers = [
        p.name for p in (REPO / "crates").iterdir() if p.name.startswith("medulla-handler-")
    ]
    dependents = [crate for crate in handlers if "medulla-wire" in _path_deps(crate)]
    assert not dependents, f"handler crates depend on medulla-wire: {dependents}"


@pytest.mark.spec("MEDULLA-CONTRACT-R056.7")
def test_handler_crates_depend_on_server_api_and_leaves_only() -> None:
    members = _members()
    missing = [crate for crate in HANDLERS if crate not in members]
    assert not missing, f"handler crates missing from the workspace: {missing}"
    bad = [
        f"{crate} -> {dep}"
        for crate in HANDLERS
        for dep in _path_deps(crate) & HANDLER_FORBIDDEN
    ]
    assert not bad, f"handler crates depend on the router, server or each other: {bad}"
    assert all("medulla-server-api" in _path_deps(crate) for crate in HANDLERS)


def _dependency_tables(manifest: dict) -> list[tuple[str, dict]]:
    """Every dependency table of a parsed manifest, with its table path."""
    kinds = ("dependencies", "dev-dependencies", "build-dependencies")
    tables = [(kind, manifest[kind]) for kind in kinds if kind in manifest]
    for platform, body in manifest.get("target", {}).items():
        tables.extend(
            (f"target.{platform}.{kind}", body[kind]) for kind in kinds if kind in body
        )
    workspace = manifest.get("workspace", {})
    if "dependencies" in workspace:
        tables.append(("workspace.dependencies", workspace["dependencies"]))
    return tables


@pytest.mark.spec("MEDULLA-CONTRACT-R056.15")
def test_served_tests_live_in_the_served_tests_crate() -> None:
    # spec: MEDULLA-CONTRACT-R056.15
    failures: list[str] = []
    handlers = sorted(
        path for path in (REPO / "crates").glob("medulla-handler-*") if path.is_dir()
    )
    # Rule 1: no handler manifest names the router, in any dependency table.
    for crate in handlers:
        manifest_path = crate / "Cargo.toml"
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        for table, deps in _dependency_tables(manifest):
            if "medulla-server-router" in deps:
                failures.append(
                    f"{manifest_path.relative_to(REPO)}: [{table}] "
                    "names medulla-server-router"
                )
    # Rule 2: no handler source names the router crate.
    for crate in handlers:
        for source in sorted(crate.rglob("*.rs")):
            if "medulla_server_router" in source.read_text(encoding="utf-8"):
                failures.append(
                    f"{source.relative_to(REPO)}: names medulla_server_router"
                )
    # Rule 3: a served-test module of one handler crate is named for that crate.
    split_dirs = [
        REPO / "crates" / crate / "src" / "split_tests"
        for crate in (
            "medulla-server-served-tests",
            "medulla-server-served-handler-tests",
        )
    ]
    modules = sorted(
        module for directory in split_dirs for module in directory.glob("*.rs")
    )
    if not modules:
        failures.append("crates/medulla-server-served-tests: no served-test module")
    for module in modules:
        if not module.name.startswith("medulla_handler_"):
            continue
        handler = "-".join(module.stem.split("_")[:3])
        if not (REPO / "crates" / handler).is_dir():
            failures.append(
                f"{module.relative_to(REPO)}: names no handler crate "
                f"({handler} does not exist)"
            )
    assert not failures, "\n".join(failures)
