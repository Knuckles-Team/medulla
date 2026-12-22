"""The table of ignored settings holds what the release build does not read.

MEDULLA-ENGINE-PARITY-R016.1. ``src/ignored_settings.rs`` refuses or names a set
variable whose code is behind a feature that the release server does not have. This test
derives those variables from the sources, with the features of the release build, and
compares.

Limit of the scan: it sees a variable where the code names it, as a literal, as a
``&str`` constant of the same crate, or as a knob field. It does not see a name that is
built at run time, and not a value that code of the release build reads but only code
behind a feature uses.
"""

from __future__ import annotations

import re
import sys
from collections import defaultdict
from collections.abc import Container
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import check_release_features as release

TABLE = Path("src/ignored_settings.rs")
KNOBS = Path("crates/medulla-server-api-knob-config/src/knob_config.rs")
NAME = re.compile(r'"(MEDULLA_[A-Z0-9_]+)"')
CONSTANT = re.compile(r'const\s+(\w+)\s*:\s*&(?:\'static\s+)?str\s*=\s*"(MEDULLA_\w+)"')
KNOB = re.compile(r'(\w+)\s*:\s*\w+\s*=\s*"([a-z0-9_]+\.[a-z0-9_.]+)"')
MODULE = re.compile(
    r'^[ \t]*(?:#\[path\s*=\s*"([^"]+)"\]\s*)?(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;',
    re.MULTILINE,
)
#: Code that no server runs: tests, their helpers and developer programs.
NOT_SERVED = re.compile(
    r"(/tests?/|_tests?\.rs$|/tests?\.rs$|-tests/|/test_support|tools/)"
)


class _Every:
    """The features of a build with everything on that an operator can turn on."""

    def __contains__(self, feature: object) -> bool:
        return feature not in release.TEST_ONLY


def _holds(expression: str, features: Container[str]) -> bool:
    """Whether a ``cfg`` expression is true in a release build with ``features``."""
    expression = expression.strip()
    combined = re.match(r"(all|any|not)\s*\((.*)\)$", expression, re.DOTALL)
    if combined:
        parts, depth, current = [], 0, ""
        for char in combined[2]:
            depth += (char == "(") - (char == ")")
            if char == "," and depth == 0:
                parts.append(current)
                current = ""
            else:
                current += char
        values = [_holds(part, features) for part in [*parts, current] if part.strip()]
        if combined[1] == "not":
            return not values[0]
        return all(values) if combined[1] == "all" else any(values)
    feature = re.match(r'feature\s*=\s*"([^"]+)"', expression)
    if feature:
        return feature[1] in features
    return expression != "test"


def _closing(text: str, start: int) -> int:
    """The end of the item or statement that starts at ``start``."""
    depth, braced, index = 0, False, start
    while index < len(text):
        char = text[index]
        if char == '"':
            index += 1
            while index < len(text) and text[index] != '"':
                index += 2 if text[index] == "\\" else 1
        elif char in "{([":
            depth += 1
            braced = braced or char == "{"
        elif char in "})]":
            depth -= 1
            if depth < 0 or (depth == 0 and braced and char == "}"):
                break
        elif depth == 0 and not braced and char in ";,":
            break
        index += 1
    return index + 1


def _compiled_out(text: str, features: Container[str]) -> list[tuple[int, int]]:
    """The spans that a ``cfg`` attribute removes from a release build."""
    spans = []
    for attribute in re.finditer(r"#(!?)\[cfg\(", text):
        depth, index = 1, attribute.end()
        while depth and index < len(text):
            depth += (text[index] == "(") - (text[index] == ")")
            index += 1
        if not _holds(text[attribute.end() : index - 1], features):
            end = len(text) if attribute[1] else _closing(text, index + 1)
            spans.append((attribute.start(), end))
    return spans


def _inside(position: int, spans: list[tuple[int, int]]) -> bool:
    return any(start <= position < end for start, end in spans)


def read_in(files: dict[str, str], features: Container[str]) -> set[str]:
    """The variables that a build with ``features`` reads in one crate.

    ``files`` maps the path of each source file of the crate to its text.
    """
    texts = {path: re.sub(r"//[^\n]*", "", text) for path, text in files.items()}
    spans = {path: _compiled_out(text, features) for path, text in texts.items()}
    removed: set[str] = set()
    changed = True
    while changed:
        changed = False
        for path, text in texts.items():
            file = Path(path)
            base = (
                file.parent
                if file.stem in ("lib", "mod", "main")
                else file.with_suffix("")
            )
            for module in MODULE.finditer(text):
                if path not in removed and not _inside(module.start(2), spans[path]):
                    continue
                targets = (
                    [file.parent / module[1]]
                    if module[1]
                    else [base / f"{module[2]}.rs", base / module[2] / "mod.rs"]
                )
                for target in map(str, targets):
                    if target in texts and target not in removed:
                        removed.add(target)
                        changed = True
    constants = dict(
        found for text in texts.values() for found in CONSTANT.findall(text)
    )
    uses = re.compile(rf"\b({'|'.join(constants)})\b") if constants else None
    read: set[str] = set()
    for path, text in texts.items():
        if NOT_SERVED.search(path) or path in removed:
            continue
        sites = [
            (found[1], found.start())
            for found in NAME.finditer(text)
            if not re.search(r"const\s+\w+\s*:[^=;]*=\s*$", text[: found.start()][-80:])
        ]
        for found in uses.finditer(text) if uses else ():
            if not re.search(r"\b(const|use)\s+[^;]*$", text[: found.start()][-80:]):
                sites.append((constants[found[1]], found.start()))
        read |= {name for name, position in sites if not _inside(position, spans[path])}
    return read


def _derived() -> set[str]:
    """The variables that some build reads and the release server does not."""
    build = release.shipped_builds(ROOT)[0]
    enabled = release.Workspace(ROOT).resolve(build)
    anywhere: set[str] = set()
    released: set[str] = set()
    sources: dict[str, tuple[bool, str]] = {}
    for manifest in [ROOT / "Cargo.toml", *sorted(ROOT.glob("crates/*/Cargo.toml"))]:
        crate = release.tomllib.loads(manifest.read_text())["package"]["name"]
        files = {
            str(path.relative_to(ROOT)): path.read_text()
            for path in (manifest.parent / "src").rglob("*.rs")
            if path.relative_to(ROOT) != TABLE
        }
        anywhere |= read_in(files, _Every())
        if crate in enabled:
            released |= read_in(files, enabled[crate])
        sources |= {path: (crate in enabled, text) for path, text in files.items()}
    knobs = defaultdict(set)
    for field, knob in KNOB.findall((ROOT / KNOBS).read_text()):
        knobs[field].add("MEDULLA_" + knob.upper().replace(".", "_"))
    fields = re.compile(rf"\.({'|'.join(knobs)})\b")
    features = set().union(*enabled.values())
    for path, (in_release, text) in sources.items():
        if path == str(KNOBS) or NOT_SERVED.search(path) or not fields.search(text):
            continue
        for condition, found in ((_Every(), anywhere), (features, released)):
            if condition is features and not in_release:
                continue
            spans = _compiled_out(text, condition)
            for use in fields.finditer(text):
                if not _inside(use.start(), spans):
                    found |= knobs[use[1]]
    return anywhere - released


def test_the_table_holds_every_setting_the_release_build_does_not_read() -> None:
    table = (ROOT / TABLE).read_text()
    rows = table[table.index("const IGNORED") : table.index("pub(crate) struct")]
    listed = set(NAME.findall(rows))
    derived = _derived()
    assert listed == derived, (
        f"add to {TABLE}: {sorted(derived - listed)}; "
        f"remove from it: {sorted(listed - derived)}"
    )


def test_a_new_variable_behind_a_missing_feature_is_derived() -> None:
    files = {
        "crates/x/src/lib.rs": '#[cfg(feature = "off")]\nmod behind;\n'
        'fn served() { var("MEDULLA_SERVED"); }\n',
        "crates/x/src/behind.rs": 'fn f() { var("MEDULLA_NEW_ONE"); }\n',
    }
    every = read_in(files, _Every())
    assert every - read_in(files, set()) == {"MEDULLA_NEW_ONE"}
    assert read_in(files, {"off"}) == every
