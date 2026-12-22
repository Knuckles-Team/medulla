"""A crate split out of another keeps every feature its parent had.

The moved modules keep their ``cfg(feature = ...)`` gates, so a feature the parent
does not forward compiles those gates out of the release build without an error: the
served UQL report lost its remote fragments, its budget hint and its proofs this way.
"""

from __future__ import annotations

from pathlib import Path

import pytest
import tomllib

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]

#: The parent crate and the crate split out of it.
SPLITS = [
    ("medulla-plan", "medulla-plan-uql"),
    ("medulla-exec", "medulla-exec-incremental"),
    ("medulla-h-query-read", "medulla-h-query-read-explain-handlers"),
]


def _features(crate: str) -> dict[str, list[str]]:
    manifest = ROOT / "crates" / crate / "Cargo.toml"
    return tomllib.loads(manifest.read_text(encoding="utf-8"))["features"]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R091.5")
@pytest.mark.parametrize(("parent", "split"), SPLITS)
def test_the_parent_forwards_every_shared_feature(parent: str, split: str) -> None:
    parent_features, split_features = _features(parent), _features(split)
    shared = (parent_features.keys() & split_features.keys()) - {"default"}
    assert shared, f"{parent} and {split} share no feature: the pair is stale"
    missing = sorted(
        name for name in shared if f"{split}/{name}" not in parent_features[name]
    )
    assert not missing, f"{parent} does not forward {missing} to {split}"
