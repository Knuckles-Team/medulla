"""The unsorted-JSON digest gate refuses the bad pattern and passes the tree."""

from __future__ import annotations

import importlib.util
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]


def _gate():
    path = ROOT / "scripts" / "check_unsorted_json_digest.py"
    spec = importlib.util.spec_from_file_location("unsorted_json_digest_gate", path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# The shape of `registration_config_digest` before it was fixed: the digest was taken
# over `serde_json::to_vec` of a `json!` literal, which keeps insertion order.
BAD_INLINE = """
pub fn registration_config_digest(r: &View) -> Digest256 {
    Digest256::sha256(&serde_json::to_vec(&serde_json::json!({
        "url": r.url, "resources": r.resources,
    })).unwrap())
}
"""

BAD_VIA_VARIABLE = """
fn digest(props: &serde_json::Map<String, serde_json::Value>) -> String {
    let bytes = serde_json::to_vec(props).unwrap_or_default();
    sha256_hex(&bytes)
}
"""

BAD_VALUE_TO_STRING = """
fn digest(body: &serde_json::Value) -> String {
    hex::encode(Sha256::digest(body.to_string().as_bytes()))
}
"""

GOOD_CANONICAL = """
fn digest(props: &serde_json::Map<String, serde_json::Value>) -> String {
    let text = medulla_method_contract::contract::canonical_json(
        &serde_json::Value::Object(props.clone()),
    );
    sha256_hex(text.as_bytes())
}
"""

GOOD_TYPED = """
fn digest(edit: &OntologyEdit) -> Digest256 {
    let canonical = serde_json::to_vec(edit).unwrap_or_default();
    Digest256::sha256(&canonical)
}
"""

GOOD_SERIALIZED_BUT_NOT_HASHED = """
fn blob(props: &serde_json::Map<String, serde_json::Value>) -> Vec<u8> {
    let bytes = rmp_serde::to_vec_named(props).unwrap();
    store(&bytes);
    sha256_hex(b"fixed")
}
"""


BAD_DEFAULT_HASHER_ID = """
fn derive_id(parts: &[String]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for part in parts { part.hash(&mut h); }
    format!("semantic:{:016x}", h.finish())
}
"""

GOOD_DEFAULT_HASHER_STRIPE = """
fn stripe(tenant: &str) -> usize {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tenant.hash(&mut h);
    (h.finish() as usize) % 64
}
"""


def test_the_gate_refuses_a_default_hasher_rendered_into_an_id() -> None:
    gate = _gate()
    assert gate.scan_source("crates/x/src/lib.rs", BAD_DEFAULT_HASHER_ID)
    assert gate.scan_source("crates/x/src/lib.rs", GOOD_DEFAULT_HASHER_STRIPE) == []


@pytest.mark.parametrize("source", [BAD_INLINE, BAD_VIA_VARIABLE, BAD_VALUE_TO_STRING])
def test_the_gate_refuses_the_bad_pattern(source: str) -> None:
    assert _gate().scan_source("crates/x/src/lib.rs", source)


@pytest.mark.parametrize(
    "source", [GOOD_CANONICAL, GOOD_TYPED, GOOD_SERIALIZED_BUT_NOT_HASHED]
)
def test_the_gate_passes_sorted_typed_and_unhashed_code(source: str) -> None:
    assert _gate().scan_source("crates/x/src/lib.rs", source) == []


def test_the_tree_has_no_digest_over_unsorted_json() -> None:
    assert _gate().scan_tree(ROOT) == []
