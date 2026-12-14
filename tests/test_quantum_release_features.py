"""The released engine carries quantum (MEDULLA-QUANTUM-WISDOM-R010).

Static-assertion checks over the root package manifest and the ONE release
build script every release target consumes (``scripts/build_release_server.sh``,
used by the ``server-binary`` action for the standalone server and by the
``folded-wheel`` action for every wheel target's embedded server). They do not
replace the native ``--features full`` build evidence.
"""

from pathlib import Path

import pytest
import tomllib

pytestmark = pytest.mark.no_engine

REPO = Path(__file__).resolve().parents[1]
RELEASE_BUILD = REPO / "scripts" / "build_release_server.sh"
HARDWARE_CRATE = REPO / "crates" / "medulla-quantum-hardware" / "Cargo.toml"

# The four quantum features the released engine must carry, in one place: the
# root ``full`` list that the release server build consumes.
RELEASE_QUANTUM_FEATURES = (
    "quantum-sim",
    "quantum-jobs",
    "quantum-agent-api",
    "quantum-hardware",
)


def _root_features() -> dict:
    manifest = tomllib.loads((REPO / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["features"]


@pytest.mark.spec("MEDULLA-QUANTUM-WISDOM-R010")
def test_full_feature_carries_the_quantum_features() -> None:
    features = _root_features()
    full = features["full"]

    # (1) Each quantum feature is declared at the root and carried by `full`,
    # so the ONE release feature list ships all of them together.
    for feature in RELEASE_QUANTUM_FEATURES:
        assert feature in features, f"{feature} must be declared at the root"
        assert feature in full, (
            f"full must carry {feature} (MEDULLA-QUANTUM-WISDOM-R010)"
        )

    # (2) Every carried feature implies the base `quantum` contracts feature,
    # so `full` never enables a quantum facade without its contracts. Bare
    # children are root features; `dep:`/`crate/feature` children are
    # dependency edges and carry no root-feature implication.
    def implies_quantum(feature: str, seen: frozenset[str] = frozenset()) -> bool:
        if feature in seen:
            return False
        children = features.get(feature, [])
        if "quantum" in children:
            return True
        return any(
            implies_quantum(child, seen | {feature})
            for child in children
            if "/" not in child and child in features
        )

    for feature in RELEASE_QUANTUM_FEATURES:
        assert implies_quantum(feature), (
            f"{feature} must imply the base quantum feature"
        )

    # (3) No release target may silently drop quantum: the hardware crate's
    # dependencies are pure Rust and carry no per-platform [target.*] gating,
    # so `full` compiles the same quantum surface on every release target.
    hardware = tomllib.loads(HARDWARE_CRATE.read_text(encoding="utf-8"))
    assert not [key for key in hardware if key.startswith("target")], (
        "the hardware crate must not platform-gate its dependencies; "
        "a gated provider would be silently dropped from a release target"
    )


@pytest.mark.spec("MEDULLA-QUANTUM-WISDOM-R010")
def test_the_release_server_build_consumes_full() -> None:
    # The release server build is the ONE feature line every release target
    # consumes: the server-binary action (standalone server) and the folded-wheel
    # action (every wheel's embedded server) both run this script.
    script = RELEASE_BUILD.read_text(encoding="utf-8")
    builds = [
        line
        for line in script.splitlines()
        if line.strip().startswith("cargo build") and "--features" in line
    ]
    assert len(builds) == 1, (
        "the release build must hold exactly one cargo build feature line"
    )
    tokens = builds[0].split()
    if "--features" in tokens:
        features = tokens[tokens.index("--features") + 1]
    else:
        features = next(t for t in tokens if t.startswith("--features=")).split("=", 1)[
            1
        ]
    assert "full" in features.split(","), (
        "the release server build must consume the root `full` feature set"
    )

    # Both consuming actions reference this one script, so the quantum surface
    # rides every wheel target and the standalone server alike.
    for action in ("folded-wheel", "server-binary"):
        action_file = (REPO / ".github" / "actions" / action / "action.yml").read_text(
            encoding="utf-8"
        )
        assert "scripts/build_release_server.sh" in action_file, (
            f"the {action} action must build through the release build script"
        )
