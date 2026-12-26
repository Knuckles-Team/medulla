"""MEDULLA-CONTRACT-R083.3: `affected` never under-selects.

The bound tests plant a change in a leaf crate and in a core crate of a
fixture workspace and check the selected sets against the reverse-dependency
closure of `cargo metadata` shape, then plant every unmappable change the
row names (a lock file, a build script, the toolchain, a workflow, the
conftest, a stale map) and check each one selects full. The metadata is a
fixture: no cargo process runs here.
"""

from __future__ import annotations

import pytest
import validate

pytestmark = pytest.mark.no_engine

# A fixture workspace in the shape `cargo metadata` reports: a leaf crate
# (`medulla-types`) under a core crate (`medulla-kernel`) under a handler
# crate (`medulla-handler-graph`), a dependent of the leaf (`medulla-geo`), and the
# root package. `medulla-orphan` depends on nothing and nothing depends on
# it: it is the crate no selection may reach through these changes.
METADATA = {
    "workspace_root": "/repo",
    "packages": [
        {
            "name": "medulla",
            "package_id": "root",
            "manifest_path": "/repo/Cargo.toml",
            "deps": [{"pkg": "h-graph"}],
        },
        {
            "name": "medulla-types",
            "package_id": "types",
            "manifest_path": "/repo/crates/medulla-types/Cargo.toml",
            "deps": [],
        },
        {
            "name": "medulla-kernel",
            "package_id": "kernel",
            "manifest_path": "/repo/crates/medulla-kernel/Cargo.toml",
            "deps": [{"pkg": "types"}],
        },
        {
            "name": "medulla-handler-graph",
            "package_id": "h-graph",
            "manifest_path": "/repo/crates/medulla-handler-graph/Cargo.toml",
            "deps": [{"pkg": "kernel"}, {"pkg": "types"}],
        },
        {
            "name": "medulla-geo",
            "package_id": "geo",
            "manifest_path": "/repo/crates/medulla-geo/Cargo.toml",
            "deps": [{"pkg": "types"}],
        },
        {
            "name": "medulla-orphan",
            "package_id": "orphan",
            "manifest_path": "/repo/crates/medulla-orphan/Cargo.toml",
            "deps": [],
        },
    ],
}

FRESH_MAP = {
    "tree_sha": "tree-1",
    "captured": True,
    "tests": {
        "tests/test_graph.py::test_served": ["CreateGraph"],
        "tests/test_graph.py::test_unattributed": ["SomeMethod"],
        "tests/test_geo.py::test_geo": ["GeoThing"],
        "tests/test_orphan.py::test_orphan": ["OrphanMethod"],
    },
    "method_crates": {
        "CreateGraph": ["medulla-handler-graph"],
        "GeoThing": ["medulla-geo"],
        "OrphanMethod": ["medulla-orphan"],
    },
}


@pytest.mark.spec("MEDULLA-CONTRACT-R083.3")
def test_a_leaf_change_selects_its_reverse_dependencies_and_no_other_crate():
    # A change planted in the leaf crate selects the leaf and every crate that
    # depends on it, transitively -- and no other crate.
    plan = validate.plan_affected(
        ["crates/medulla-types/src/lib.rs"],
        METADATA,
        {**FRESH_MAP, "tree_sha": "tree-1"},
        "tree-1",
    )
    assert plan["mode"] == "affected"
    assert plan["packages"] == [
        "medulla",
        "medulla-geo",
        "medulla-handler-graph",
        "medulla-kernel",
        "medulla-types",
    ]
    # The served test of a selected crate, the unattributed-method test and
    # the dependent's test are selected; the orphan crate's test is not.
    assert plan["pytest_args"] == [
        "tests/test_geo.py::test_geo",
        "tests/test_graph.py::test_served",
        "tests/test_graph.py::test_unattributed",
    ]


@pytest.mark.spec("MEDULLA-CONTRACT-R083.3")
def test_a_core_crate_change_selects_every_crate_that_depends_on_it():
    # A change planted in the core crate selects the core crate and every
    # crate that depends on it, transitively (the root package links the
    # handler crate, so it is in the closure too).
    plan = validate.plan_affected(
        ["crates/medulla-kernel/src/lib.rs"],
        METADATA,
        {**FRESH_MAP, "tree_sha": "tree-1"},
        "tree-1",
    )
    assert plan["mode"] == "affected"
    assert plan["packages"] == ["medulla", "medulla-handler-graph", "medulla-kernel"]
    # The orphan crate stays out of every closure built from these changes.
    assert "medulla-orphan" not in plan["packages"]
    # A change in the leaf still reaches the handler crate through the core.
    plan = validate.plan_affected(
        ["crates/medulla-types/src/lib.rs"], METADATA, {**FRESH_MAP}, "tree-1"
    )
    assert set(plan["packages"]) >= {"medulla-kernel", "medulla-handler-graph", "medulla-geo"}


@pytest.mark.spec("MEDULLA-CONTRACT-R083.3")
def test_an_unmappable_change_selects_full():
    stale = {"tree_sha": "older", "captured": True, "tests": {}, "method_crates": {}}
    unmappable = [
        "Cargo.lock",
        "crates/medulla-types/build.rs",
        "rust-toolchain.toml",
        ".github/workflows/ci.yml",
        "tests/conftest.py",
        "docs/architecture/graph-backends.md",
        "medulla/client.py",
        "scripts/validate.py",
    ]
    for path in unmappable:
        plan = validate.plan_affected([path], METADATA, {**FRESH_MAP}, "tree-1")
        assert plan["mode"] == "full", path
        assert plan["reasons"], path

    # A rust change with a map stale against the tree selects full, too.
    plan = validate.plan_affected(
        ["crates/medulla-types/src/lib.rs"], METADATA, stale, "tree-1"
    )
    assert plan["mode"] == "full"
    # And a rust change with no map at all selects full.
    plan = validate.plan_affected(
        ["crates/medulla-types/src/lib.rs"], METADATA, None, "tree-1"
    )
    assert plan["mode"] == "full"


@pytest.mark.spec("MEDULLA-CONTRACT-R083.3")
def test_a_test_only_change_selects_its_changed_files_without_a_map():
    # A change confined to test files needs no engine map: the changed test
    # files run, and nothing else is selected.
    plan = validate.plan_affected(
        ["tests/test_graph.py", "tests/sub/test_new.py"], METADATA, None, "tree-1"
    )
    assert plan == {
        "mode": "affected",
        "packages": [],
        "pytest_args": ["tests/sub/test_new.py", "tests/test_graph.py"],
    }

    # A non-test file under tests/ (a helper) is unmappable: full.
    plan = validate.plan_affected(["tests/helpers.py"], METADATA, None, "tree-1")
    assert plan["mode"] == "full"


@pytest.mark.spec("MEDULLA-CONTRACT-R083.3")
def test_the_join_maps_every_recorded_method_to_its_test():
    joined = validate.join_method_log(
        [
            '{"nodeid": "tests/test_a.py::x", "method": "CreateGraph"}',
            '{"nodeid": "tests/test_a.py::x", "method": "ListGraphs"}',
            '{"nodeid": "tests/test_a.py::x", "method": "CreateGraph"}',
            '{"nodeid": "tests/test_b.py::y", "method": "Decide"}',
            "not json",
            "",
        ]
    )
    assert joined == {
        "tests/test_a.py::x": ["CreateGraph", "ListGraphs"],
        "tests/test_b.py::y": ["Decide"],
    }
