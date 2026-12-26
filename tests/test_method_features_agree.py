"""A crate built alone knows the same optional methods as the lists over them.

A method behind a feature is a variant of ``Method`` in one crate and an arm of a match
in others. A crate that switches on one side only does not compile, and a build of the
whole workspace does not show it, because there every feature is on. This check resolves
the features of each crate alone, as cargo does, and compares the two sides.
"""

from __future__ import annotations

import json
import re
import subprocess
from functools import cache
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
PROTOCOL = "medulla-protocol-types"
VARIANTS = ROOT / "crates" / PROTOCOL / "src/protocol/method"
#: The matches without a default: a new method does not compile without an arm.
EXHAUSTIVE = {
    "medulla-capabilities": "src/rows.rs",
    "medulla-server-request-context": "src/batch_compile/canonical.rs",
}

GATE = re.compile(r'^\s*#\[cfg\(feature = "([\w-]+)"\)\]$')
VARIANT = re.compile(r"^    ([A-Z]\w*)\s*(?:\{|\(|,|$)")
ARM = re.compile(r"^\s*\|?\s*(?:[\w:]*::)?Method::([A-Z]\w*)\b")


def gated(text: str, item: re.Pattern[str]) -> dict[str, str]:
    """The items of ``text`` that stand behind one feature, with that feature."""
    found, gate = {}, None
    for line in text.splitlines():
        if match := GATE.match(line):
            gate = match[1]
        elif match := item.match(line):
            if gate:
                found[match[1]] = gate
            gate = None
        elif line.strip() and not line.lstrip().startswith(("//", "#[")):
            gate = None
    return found


@cache
def packages() -> dict[str, dict]:
    command = ["cargo", "metadata", "--no-deps", "--offline", "--locked"]
    out = subprocess.run(
        [*command, "--format-version", "1"], cwd=ROOT, capture_output=True, check=True
    )
    return {package["name"]: package for package in json.loads(out.stdout)["packages"]}


def resolved(
    root: str, tests: bool = False, features: tuple[str, ...] | None = None
) -> dict[str, set[str]]:
    """The features of each workspace crate in a build of ``root`` alone.

    ``features`` are those of ``root``; without them it is every feature it has.
    """
    known = packages()
    on: dict[str, set[str]] = {root: set()}
    brought: set[tuple[str, str]] = set()
    waiting: set[tuple[str, str, str]] = set()
    open_: list[tuple[str, str]] = [(root, "")]

    def uses(crate: str, key: str = "") -> list[dict]:
        """The dependencies of ``crate`` in this build, or those it calls ``key``."""
        return [
            d
            for d in known[crate]["dependencies"]
            if (d["kind"] != "dev" or (tests and crate == root))
            and key in ("", d["rename"] or d["name"])
        ]

    def switch(crate: str, feature: str) -> None:
        if feature not in on[crate]:
            on[crate].add(feature)
            open_.append((crate, feature))

    def enter(dependency: dict) -> None:
        name = dependency["name"]
        if name not in known:
            return
        if name not in on:
            on[name] = set()
            open_.append((name, ""))
        for feature in dependency["features"]:
            switch(name, feature)
        if dependency["uses_default_features"] and "default" in known[name]["features"]:
            switch(name, "default")

    def pass_on(crate: str, key: str, feature: str) -> None:
        for dependency in uses(crate, key):
            if dependency["name"] in known:
                enter(dependency)
                switch(dependency["name"], feature)

    def bring(crate: str, key: str) -> None:
        brought.add((crate, key))
        for dependency in uses(crate, key):
            enter(dependency)
        for held in [w for w in waiting if w[:2] == (crate, key)]:
            waiting.discard(held)
            pass_on(*held)

    for feature in features or known[root]["features"]:
        switch(root, feature)
    while open_:
        crate, feature = open_.pop()
        if not feature:
            for dependency in uses(crate):
                if not dependency["optional"]:
                    enter(dependency)
            continue
        for value in known[crate]["features"].get(feature, []):
            if value.startswith("dep:"):
                bring(crate, value[4:])
            elif "/" not in value:
                switch(crate, value)
            else:
                key, wanted = value.split("/")
                weak, key = key.endswith("?"), key.removesuffix("?")
                present = any(not d["optional"] for d in uses(crate, key))
                if not present and (crate, key) not in brought:
                    if weak:
                        waiting.add((crate, key, wanted))
                        continue
                    bring(crate, key)
                pass_on(crate, key, wanted)
    return on


@cache
def optional_methods() -> dict[str, str]:
    gates: dict[str, str] = {}
    for source in sorted(VARIANTS.glob("*.rs")):
        gates |= gated(source.read_text(encoding="utf-8"), VARIANT)
    assert gates, "no method stands behind a feature: the pattern is stale"
    return gates


def differences(tests: bool) -> list[str]:
    gates = optional_methods()
    arms = {}
    for crate, source in EXHAUSTIVE.items():
        text = (ROOT / "crates" / crate / source).read_text(encoding="utf-8")
        arms[crate] = {v: f for v, f in gated(text, ARM).items() if v in gates}
        assert arms[crate], f"{crate} names no optional method: the pattern is stale"
    wrong = []
    for root in sorted(packages()):
        on = resolved(root, tests)
        for crate, named in arms.items():
            if crate not in on:
                continue
            for variant, gate in sorted(gates.items()):
                exists = gate in on[PROTOCOL]
                arm = named[variant] in on[crate] if variant in named else True
                if exists != arm:
                    on_in, off_in = (PROTOCOL, crate) if exists else (crate, PROTOCOL)
                    wrong.append(
                        f"{root}: Method::{variant} ({gate}) is on in {on_in}"
                        f" and off in {off_in}"
                    )
    return wrong


@pytest.mark.spec("MEDULLA-CONTRACT-R056.16")
@pytest.mark.parametrize("tests", [False, True], ids=["library", "tests"])
def test_each_crate_alone_knows_the_same_optional_methods(tests: bool) -> None:
    wrong = differences(tests)
    assert not wrong, "\n".join(wrong)


def shipped() -> tuple[str, ...]:
    """The features the release builds the server with."""
    script = (ROOT / "scripts/build_release_server.sh").read_text(encoding="utf-8")
    sets = re.findall(r"cargo build .*--features ([\w,-]+)", script)
    found = {tuple(names.split(",")) for names in sets}
    assert len(found) == 1, f"one set of features ships: {found}"
    return ("default", *found.pop())


def places() -> dict[str, dict[str, dict[str, str]]]:
    """The optional methods each crate and file names behind a feature of its own."""
    found: dict[str, dict[str, dict[str, str]]] = {}
    for crate, package in packages().items():
        source = Path(package["manifest_path"]).parent / "src"
        for path in sorted(source.rglob("*.rs")):
            named = gated(path.read_text(encoding="utf-8"), ARM)
            if named := {v: f for v, f in named.items() if v in optional_methods()}:
                found.setdefault(crate, {})[str(path.relative_to(ROOT))] = named
    return found


@pytest.mark.spec("MEDULLA-CONTRACT-R056.16")
@pytest.mark.parametrize("build", ["shipped", "every feature"])
def test_a_method_the_server_carries_out_is_in_each_of_its_lists(build: str) -> None:
    """An optional method is named everywhere in the server or nowhere.

    A list without its arm lets the method fall to the default, and the compiler is
    silent: the method would be carried out and passed over by that list.
    """
    on = resolved("medulla-engine", features=shipped() if build == "shipped" else None)
    stands: dict[str, dict[bool, list[str]]] = {}
    for crate, files in places().items():
        for path, named in files.items() if crate in on else ():
            for variant, feature in named.items():
                sides = stands.setdefault(variant, {True: [], False: []})
                sides[feature in on[crate]].append(f"{path} ({feature})")
                if feature in on["medulla-engine"]:
                    sides[True].append(f"the server ({feature})")
    assert stands, "the server names no optional method: the pattern is stale"
    wrong = [
        f"Method::{variant} is on in {sides[True]} and off in {sides[False]}"
        for variant, sides in sorted(stands.items())
        if sides[True] and sides[False]
    ]
    assert not wrong, "\n".join(wrong)
