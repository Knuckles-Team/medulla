"""CI entry point and known-bad perturbations for the current-only ban gate."""

from __future__ import annotations

import importlib.util
import json
import re
import shutil
from pathlib import Path

import pytest

# Pure/static test -- never needs the shared native engine (see
# conftest.py's session-scoped `start_medulla_server` fixture,
# which this marker exempts this module from triggering).
pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]


def _gate_module():
    gate_path = ROOT / "scripts" / "check_current_only_architecture.py"
    spec = importlib.util.spec_from_file_location("current_only_test_gate", gate_path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope="module")
def gate():
    return _gate_module()


def test_current_only_architecture_gate(gate) -> None:
    gate.main()


@pytest.mark.parametrize(
    ("relative", "old", "new"),
    [
        (
            "crates/medulla-exec/src/exec/dispatch.rs",
            'None => Err("FOREIGN requires a bound foreign-source registry"'
            ".to_string()),",
            "None => Ok(input),",
        ),
        (
            "crates/medulla-federation/src/federation_opt/run.rs",
            "return Ok(fuse_foreign(\n"
            "            input,\n"
            "            super::foreign_source_rows(source, registry, allow)?,\n"
            "            join,\n"
            "        ));",
            "return match registry {\n"
            "    Some(registry) => Ok(fuse_foreign(\n"
            "        input,\n"
            "        super::foreign_source_rows(source, Some(registry), allow)?,\n"
            "        join,\n"
            "    )),\n"
            "    None => Ok(input),\n"
            "};",
        ),
    ],
    ids=["foreign-dispatch", "foreign-scan-missing-registry"],
)
# spec: MEDULLA-CONTRACT-R019
@pytest.mark.spec("MEDULLA-CONTRACT-R019")
def test_live_foreign_pass_through_is_rejected(
    tmp_path: Path, monkeypatch, relative: str, old: str, new: str
) -> None:
    module = _gate_module()
    families = (Path("crates/medulla-exec/src"), Path("crates/medulla-federation/src"))
    for family in families:
        shutil.copytree(ROOT / family, tmp_path / family)
    read_tree = module.read_module_tree

    def isolated_tree(path, *, root_dir):
        # Keep main()'s real entry points and compiler traversal. Only the exec and
        # federation families read private copies; no tracked Rust source is ever
        # mutated.
        private = any(Path(path).is_relative_to(family) for family in families)
        return read_tree(path, root_dir=tmp_path if private else root_dir)

    monkeypatch.setattr(module, "read_module_tree", isolated_tree)
    child = tmp_path / relative
    original = child.read_text(encoding="utf-8")
    assert original.count(old) == 1, "live FOREIGN mutation anchor drifted"
    module.main()

    child.write_text(original.replace(old, new, 1), encoding="utf-8")
    module.tree.cache_clear()
    with pytest.raises(SystemExit, match="FOREIGN retains an input pass-through"):
        module.main()

    child.write_text(original, encoding="utf-8")
    module.tree.cache_clear()
    module.main()
    assert (ROOT / relative).read_text(encoding="utf-8") == original


_PROTOCOL = """\
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(deserialize_with = "deserialize_required_option")]
    pub agent_id: Option<String>,
}
#[derive(Debug, Clone)]
pub enum CausalQueryModeWire { Intervene }
enum Method {
    DsSoftmax {
        logits: Vec<f64>,
        temperature: f64,
    },
}
fn uses(m: Method) {
    match m {
        Method::DsSoftmax { .. } => {}
    }
}
"""


def _check_fixture(gate, protocol: str) -> None:
    body = gate.variant_body(protocol, "DsSoftmax")
    gate.require_explicit_field(body, "DsSoftmax", "temperature")
    attrs, request = gate.item(protocol, "struct", "Request")
    assert "deny_unknown_fields" in attrs
    gate.require_explicit_field(request, "Request", "agent_id")
    causal, _ = gate.item(protocol, "enum", "CausalQueryModeWire")
    assert not gate.derives(causal, "Default")


def test_required_field_fixture_passes_and_ignores_match_patterns(gate) -> None:
    _check_fixture(gate, _PROTOCOL)


@pytest.mark.parametrize(
    ("old", "new", "message"),
    [
        (
            "        temperature: f64,",
            '        #[serde(default = "one")]\n        temperature: f64,',
            "accepts an omitted legacy value",
        ),
        (
            "        temperature: f64,",
            '        #[serde(skip_serializing_if = "is_one")]\n'
            "        temperature: f64,",
            "can disappear from the canonical encoding",
        ),
        (
            '    #[serde(deserialize_with = "deserialize_required_option")]\n',
            "",
            "conflates an omitted field with explicit null",
        ),
        ("        temperature: f64,", "        temp: f64,", "is missing"),
    ],
)
def test_required_field_bans_fail_closed(gate, old, new, message) -> None:
    broken = _PROTOCOL.replace(old, new, 1)
    assert broken != _PROTOCOL
    with pytest.raises(SystemExit, match=message):
        _check_fixture(gate, broken)


def test_required_field_ban_is_not_fooled_by_a_commented_attribute(gate) -> None:
    commented = _PROTOCOL.replace(
        "        temperature: f64,",
        "        // #[serde(default)]\n        temperature: f64,",
        1,
    )
    _check_fixture(gate, commented)


def test_live_protocol_rejects_a_new_serde_default(gate) -> None:
    protocol = gate.protocol_source()
    wire = gate.tree("crates/medulla-query-types/src/wire.rs")
    gate.check_protocol(protocol, wire)
    broken, count = re.subn(
        r"(?m)^(\s*CreateNodeIfAbsent\s*\{\s*)node_id:",
        r"\1#[serde(default)] node_id:",
        protocol,
        count=1,
    )
    assert count == 1
    with pytest.raises(SystemExit, match="CreateNodeIfAbsent.node_id accepts"):
        gate.check_protocol(broken, wire)


@pytest.mark.spec("MEDULLA-CONTRACT-R081.3")
def test_one_field_is_left_out_as_the_previous_release_does(gate) -> None:
    """The acknowledgement without a clock, as the released client signs it."""
    assert gate.OMITTED_BY_THE_PREVIOUS_RELEASE == {
        ("BrokerAckTag", "now_ms"): "MEDULLA-CONTRACT-R081.3"
    }
    recorded = json.loads(
        (ROOT / "tests/fixtures/previous_release/requests.json").read_text("utf-8")
    )
    assert (
        '"method": "BrokerAckTag", "params": {"consumer": "", "delivery_tag": 0}'
        in (json.dumps(recorded, sort_keys=True))
    )
    protocol = gate.protocol_source()
    wire = gate.tree("crates/medulla-query-types/src/wire.rs")
    start = protocol.index("BrokerAckTag {\n        delivery_tag: i64")
    head, body = protocol[:start], protocol[start:]
    for old, new in (
        ("default, skip_serializing_if", 'default = "now", skip_serializing_if'),
        ('#[serde(default, skip_serializing_if = "Option::is_none")]', ""),
        ("now_ms: Option<u64>", "now_ms: u64"),
    ):
        broken = head + body.replace(old, new, 1)
        assert broken != protocol
        with pytest.raises(SystemExit, match="BrokerAckTag.now_ms is not left out"):
            gate.check_protocol(broken, wire)


def test_causal_mode_default_derive_is_rejected(gate) -> None:
    protocol = gate.protocol_source()
    wire = gate.tree("crates/medulla-query-types/src/wire.rs")
    broken = protocol.replace(
        "pub enum CausalQueryModeWire",
        "#[derive(Default)]\npub enum CausalQueryModeWire",
        1,
    )
    with pytest.raises(SystemExit, match="implicit historical default"):
        gate.check_protocol(broken, wire)


def test_legacy_default_helper_is_rejected_but_not_in_a_comment(gate) -> None:
    protocol = gate.protocol_source()
    wire = gate.tree("crates/medulla-query-types/src/wire.rs")
    gate.check_protocol(protocol + "\n// fn default_temperature() {}\n", wire)
    with pytest.raises(SystemExit, match="default_temperature"):
        gate.check_protocol(protocol + "\nfn default_temperature() {}\n", wire)


def test_create_if_absent_toctou_and_prepublish_bans(gate) -> None:
    graph = "impl G { pub fn create_node_if_absent(&self) -> bool { self.txn() } }"
    prepublish = "fn prepublish_success(m: &Method) { match m { _ => None } }"
    gate.check_graph_fencing(graph, prepublish)
    with pytest.raises(SystemExit, match="TOCTOU"):
        gate.check_graph_fencing(
            graph.replace("self.txn()", "self.has_node(id)"), prepublish
        )
    with pytest.raises(SystemExit, match="predicted before"):
        gate.check_graph_fencing(
            graph, prepublish.replace("_ =>", "Method::BrokerAckTag { .. } =>")
        )


def test_raft_snapshot_rejects_a_retired_plaintext_field(gate) -> None:
    store = gate.raft_store_source()
    gate.check_raft_snapshot(store)
    broken = store.replace(
        "struct GraphSnapshot {", "struct GraphSnapshot {\n    nodes: Vec<u8>,", 1
    )
    with pytest.raises(SystemExit, match=r"duplicate decoded/plaintext.*nodes"):
        gate.check_raft_snapshot(broken)


def test_served_index_rejects_the_version_only_coverage_check(gate) -> None:
    pregel = gate.read("crates/medulla-raft-xshard/src/pregel.rs")
    served = gate.tree("crates/medulla-handler-retrieve/src/secondary_indexes.rs")
    gate.check_read_authority(pregel, served)
    broken = served.replace("covers_source(", "covers_version(", 1)
    with pytest.raises(SystemExit, match="covers_version"):
        gate.check_read_authority(pregel, broken)


def test_rdf_update_check_follows_compiler_declared_children(
    tmp_path: Path, monkeypatch
) -> None:
    module = _gate_module()
    update_dir = tmp_path / "crates/medulla-rdf-update/src/update"
    update_dir.mkdir(parents=True)
    (update_dir.parent / "update.rs").write_text("mod engine;\n", encoding="utf-8")
    child = update_dir / "engine.rs"
    child.write_text("fn guarded_update_marker() {}\n", encoding="utf-8")
    monkeypatch.setattr(module, "ROOT", tmp_path)

    assert "guarded_update_marker" in module.rdf_update_source()
    child.unlink()
    with pytest.raises(SystemExit, match="resolve to exactly one file"):
        module.rdf_update_source()


def test_raft_store_family_rejects_orphan_children(tmp_path: Path, monkeypatch) -> None:
    module = _gate_module()
    store_dir = tmp_path / "crates/medulla-raft/src/raft"
    child_dir = store_dir / "store"
    child_dir.mkdir(parents=True)
    (store_dir / "store.rs").write_text(
        "struct GraphSnapshot {\n    durable: RawGraphRows,\n}\nmod snapshot;\n",
        encoding="utf-8",
    )
    (child_dir / "snapshot.rs").write_text("fn list() {}\n", encoding="utf-8")
    monkeypatch.setattr(module, "ROOT", tmp_path)

    module.check_raft_snapshot(module.raft_store_source())
    (store_dir / "store.rs").write_text(
        "struct GraphSnapshot {\n    durable: RawGraphRows,\n}\n", encoding="utf-8"
    )
    with pytest.raises(SystemExit, match="orphan Rust module files"):
        module.raft_store_source()


# spec: MEDULLA-CONTRACT-R076.2
def test_environment_mutations_are_found(gate) -> None:
    source = (
        "// std::env::set_var is only named here\n"
        'const NOTE: &str = "remove_var in prose";\n'
        "fn f() {\n"
        '    std::env::set_var("K", "v");\n'
        "    let _g = EnvVarGuard::set(K, v);\n"
        "    let _a = AuthEnvGuard::new();\n"
        '    unsafe { std::env::remove_var("K") };\n'
        '    let _read = std::env::var("K");\n'
        "}\n"
    )
    assert gate.environment_mutations("crates/x/src/a.rs", source) == [
        "crates/x/src/a.rs:4",
        "crates/x/src/a.rs:5",
        "crates/x/src/a.rs:6",
        "crates/x/src/a.rs:7",
    ]
    assert (
        gate.environment_mutations("crates/x/src/b.rs", "fn g() { std::env::var(K); }")
        == []
    )


def test_environment_mutation_scan_fails_closed(gate, monkeypatch) -> None:
    class Listing:
        returncode = 0
        stdout = ""
        stderr = ""

    monkeypatch.setattr(gate.subprocess, "run", lambda *args, **kwargs: Listing())
    with pytest.raises(SystemExit, match="found no Rust files"):
        gate.check_test_environment_hygiene()
