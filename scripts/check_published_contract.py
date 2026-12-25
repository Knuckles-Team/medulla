#!/usr/bin/env python3
"""The published contract differs from the last release only where the record says so.

The record ``scripts/published_contract.json`` pins the wheel of the last release by its
digest and lists every difference that can break a client of that release: under
``accepted`` with the call it belongs to, under ``model_only`` with the reason why the
wire did not change. The check reads the wire models of the wheel and of this tree from
their source text; it runs neither. It fails on a difference that is not listed, on a
listed difference that no longer exists, and on a call that the notes do not name.

``request`` differences break what an older client sends, ``answer`` differences what it
reads. An added answer field or enum value is not listed: the notes say once that
the closed models of the older client refuse them (MEDULLA-CONTRACT-R081.4).
"""

from __future__ import annotations

import argparse
import ast
import hashlib
import json
import os
import re
import sys
import urllib.request
import zipfile
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RECORD = ROOT / "scripts" / "published_contract.json"
MODELS = "medulla/generated/"
NOTES_HEADING = "## Upgrading to "


Node = tuple
"""A wire type: (kind, detail). Kinds: name, prim, list, dict, literal, union."""


@dataclass
class Model:
    """One class or type alias of the wire models."""

    fields: dict[str, tuple[ast.expr, bool]] = field(default_factory=dict)
    members: set[str] = field(default_factory=set)
    alias: ast.expr | None = None
    bases: tuple[str, ...] = ()


def _keyword(value: ast.expr | None, *names: str) -> ast.expr | None:
    if not isinstance(value, ast.Call):
        return None
    return next((k.value for k in value.keywords if k.arg in names), None)


def _is_required(value: ast.expr | None) -> bool:
    if value is None:
        return True
    if not isinstance(value, ast.Call):
        return False
    if any(
        not (isinstance(a, ast.Constant) and a.value is Ellipsis) for a in value.args
    ):
        return False
    return _keyword(value, "default", "default_factory") is None


def _model_of_class(node: ast.ClassDef) -> Model:
    model = Model(bases=tuple(ast.unparse(base) for base in node.bases))
    for item in node.body:
        if isinstance(item, ast.AnnAssign) and isinstance(item.target, ast.Name):
            if item.target.id == "model_config":
                continue
            renamed = _keyword(item.value, "alias", "validation_alias")
            wire = item.target.id
            if isinstance(renamed, ast.Constant):
                wire = str(renamed.value)
            model.fields[wire] = (item.annotation, _is_required(item.value))
        elif isinstance(item, ast.Assign) and isinstance(item.value, ast.Constant):
            model.members.add(str(item.value.value))
    return model


def _is_model_source(path: str) -> bool:
    """Whether a file is the models module, or a module of the models package."""
    return path == f"{MODELS}models.py" or path.startswith(f"{MODELS}models/")


def models_of(sources: dict[str, str]) -> dict[str, Model]:
    """All classes and type aliases of the sources; the models win a name twice."""
    found: dict[str, Model] = {}
    for path in sorted(sources, key=lambda p: (_is_model_source(p), p)):
        for node in ast.parse(sources[path]).body:
            if isinstance(node, ast.ClassDef):
                found[node.name] = _model_of_class(node)
            elif isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
                name = node.targets[0].id
                if name[:1].isupper() and not name.isupper():
                    found[name] = Model(alias=node.value)
    return found


def _items(node: ast.expr) -> list[ast.expr]:
    return list(node.elts) if isinstance(node, ast.Tuple) else [node]


def _union(nodes: list[Node]) -> Node:
    flat: list[Node] = []
    for node in nodes:
        flat.extend(node[1] if node[0] == "union" else [node])
    return flat[0] if len(flat) == 1 else ("union", tuple(flat))


def _node(expr: ast.expr) -> Node:
    """The wire type of an annotation; validators and constraints are not part of it."""
    if isinstance(expr, ast.Constant):
        if expr.value is None:
            return ("prim", "None")
        return _node(ast.parse(str(expr.value), mode="eval").body)
    if isinstance(expr, ast.BinOp) and isinstance(expr.op, ast.BitOr):
        return _union([_node(expr.left), _node(expr.right)])
    if isinstance(expr, ast.Subscript) and isinstance(expr.value, ast.Name):
        kind, args = expr.value.id, _items(expr.slice)
        if kind == "Literal":
            values = [ast.literal_eval(a) for a in args]
            return _union([("literal", str(v)) for v in values])
        if kind == "Annotated":
            return _node(args[0])
        if kind == "Optional":
            return _union([_node(args[0]), ("prim", "None")])
        if kind == "Union":
            return _union([_node(a) for a in args])
        if kind in ("list", "set", "tuple"):
            return ("list", _union([_node(a) for a in args]))
        if kind == "dict":
            return ("dict", _node(args[1]))
    name = ast.unparse(expr)
    return ("name", name) if name[:1].isupper() and name != "Any" else ("prim", name)


class Comparison:
    """Walks the two model sets together, along wire names, not class names."""

    def __init__(self, old: dict[str, Model], new: dict[str, Model]) -> None:
        self.old, self.new = old, new
        self.changes: set[str] = set()
        self.seen: set[tuple[str, str, str]] = set()

    @staticmethod
    def _expand(models: dict[str, Model], node: Node) -> list[Node]:
        """The alternatives of a type: aliases followed, enums as their values."""
        if node[0] == "union":
            return [a for part in node[1] for a in Comparison._expand(models, part)]
        if node[0] != "name" or node[1] not in models:
            return [node]
        model = models[node[1]]
        if model.alias is not None:
            return Comparison._expand(models, _node(model.alias))
        if model.members:
            return [("literal", v) for v in model.members]
        return [node]

    @staticmethod
    def _tag(models: dict[str, Model], name: str) -> str:
        """What tells a variant apart: tag values, else only field, else name."""
        tags = []
        for key, (annotation, _) in models[name].fields.items():
            node = _node(annotation)
            if node[0] == "literal":
                tags.append(f"{key}={node[1]}")
        if tags:
            return ",".join(sorted(tags))
        return (
            next(iter(models[name].fields)) if len(models[name].fields) == 1 else name
        )

    def compare(self, way: str, at: str, was: Node, now: Node) -> None:
        """Record what breaks: a ``request`` must take every old value, an ``answer``
        must give only values the old client reads. Added values are not recorded."""
        old, new = self._expand(self.old, was), self._expand(self.new, now)
        giver, taker = (old, new) if way == "request" else (new, old)
        if ("prim", "Any") in taker:
            return
        if ("prim", "None") in giver and ("prim", "None") not in taker:
            self.changes.add(
                f"{way} {at} {'not null' if way == 'request' else 'optional'}"
            )
        old = [a for a in old if a != ("prim", "None")]
        new = [a for a in new if a != ("prim", "None")]
        texts = [{a[1] for a in side if a[0] == "literal"} for side in (old, new)]
        if texts[0] or texts[1]:
            plain = [("prim", "str") in side for side in (old, new)]
            if way == "request" and not plain[1]:
                if plain[0]:
                    self.changes.add(f"request {at} closed")
                for value in texts[0] - texts[1]:
                    self.changes.add(f"request {at} value {value} removed")
            if way == "answer" and not plain[0] and plain[1]:
                self.changes.add(f"answer {at} open")
            old = [a for a in old if a[0] != "literal" and a != ("prim", "str")]
            new = [a for a in new if a[0] != "literal" and a != ("prim", "str")]
        self._compare_shaped(way, at, old, new)

    def _compare_shaped(
        self, way: str, at: str, old: list[Node], new: list[Node]
    ) -> None:
        objects = [
            {self._tag(m, a[1]): a[1] for a in side if a[0] == "name" and a[1] in m}
            for m, side in ((self.old, old), (self.new, new))
        ]
        if len(objects[0]) == 1 and len(objects[1]) == 1:
            self.compare_models(way, *objects[0].values(), *objects[1].values())
        else:
            for tag in objects[0].keys() & objects[1].keys():
                self.compare_models(way, objects[0][tag], objects[1][tag])
            if way == "request":
                for tag in objects[0].keys() - objects[1].keys():
                    self.changes.add(f"request {at} variant {tag} removed")
            elif all(objects) and not objects[0].keys() & objects[1].keys():
                self.changes.add(f"answer {at} type")
        rest = [
            {
                a[0] if a[0] != "prim" else a[1]: a[1]
                for a in side
                if a[0] != "name" or a[1] not in m
            }
            for m, side in ((self.old, old), (self.new, new))
        ]
        for side, objs in zip(rest, objects, strict=True):
            if objs:
                side["object"] = None
        giver, taker = rest if way == "request" else rest[::-1]
        if giver.keys() - taker.keys() - ({"int"} if "float" in taker else set()):
            self.changes.add(f"{way} {at} type")
        for kind in ("list", "dict"):
            if kind in rest[0] and kind in rest[1]:
                self.compare(way, at, rest[0][kind], rest[1][kind])

    def compare_models(self, way: str, was: str, now: str) -> None:
        """Compare two classes field by field under their wire names.

        A class that took the place of another one is named too: the old class can be in
        use at another call, where the same change would go unseen under its name alone.
        """
        if (way, was, now) in self.seen:
            return
        self.seen.add((way, was, now))
        old, new = self.old[was], self.new[now]
        was = was if was == now else f"{was} as {now}"
        for key in old.fields.keys() - new.fields.keys():
            self.changes.add(f"{way} {was}.{key} removed")
        for key, (annotation, required) in new.fields.items():
            before = old.fields.get(key)
            if way == "request" and required and (before is None or not before[1]):
                self.changes.add(f"request {was}.{key} required")
            if before is None:
                continue
            if way == "answer" and before[1] and not required:
                self.changes.add(f"answer {was}.{key} optional")
            self.compare(way, f"{was}.{key}", _node(before[0]), _node(annotation))


def differences(old: dict[str, Model], new: dict[str, Model]) -> set[str]:
    """Every difference of ``new`` that a client of ``old`` can meet."""
    comparison = Comparison(old, new)
    used: set[str] = set()
    for model in old.values():
        exprs = [a for a, _ in model.fields.values()]
        exprs += [model.alias] if model.alias is not None else []
        for expr in exprs:
            used.update(re.findall(r"\b[A-Z]\w+", ast.unparse(expr)))
        used.update(model.bases)
    for name in sorted(old):
        request = name.startswith("Method") and name.endswith("Params")
        if not request and (name in used or name.startswith("Method")):
            continue
        way = "request" if request else "answer"
        if name not in new:
            comparison.changes.add(f"{way} {name} removed")
        else:
            comparison.compare(way, name, ("name", name), ("name", name))
    return comparison.changes


def wheel_sources(path: Path, sha256: str) -> dict[str, str]:
    """The model sources of the pinned wheel; a file with another digest is refused."""
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if digest != sha256:
        raise SystemExit(f"{path}: sha256 {digest} is not the recorded {sha256}")
    with zipfile.ZipFile(path) as wheel:
        return {
            name: wheel.read(name).decode("utf-8")
            for name in wheel.namelist()
            if name.startswith(MODELS) and name.endswith(".py")
        }


def tree_sources(root: Path) -> dict[str, str]:
    """The model sources of a checkout, those of the models package too."""
    return {
        path.relative_to(root).as_posix(): path.read_text(encoding="utf-8")
        for path in sorted((root / MODELS).rglob("*.py"))
    }


def fetched_wheel(record: dict) -> Path:
    """The pinned wheel in the user cache, downloaded once."""
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    target = cache / "medulla-published-contract" / record["file"]
    if not target.is_file():
        if not record["url"].startswith("https://"):
            raise SystemExit("the recorded url is not an https url")
        target.parent.mkdir(parents=True, exist_ok=True)
        partial = target.with_suffix(f".{os.getpid()}.part")
        urllib.request.urlretrieve(record["url"], partial)
        partial.replace(target)
    return target


def upgrade_notes(changelog: str) -> str:
    """The upgrade section of the changelog, or nothing."""
    start = changelog.find(NOTES_HEADING)
    if start < 0:
        return ""
    end = changelog.find("\n## ", start + len(NOTES_HEADING))
    return changelog[start : end if end > 0 else len(changelog)]


def findings(record: dict, found: set[str], notes: str) -> list[str]:
    """What is wrong between the record, the differences and the upgrade notes."""
    groups = record["accepted"] + record["model_only"]
    listed = [change for group in groups for change in group["changes"]]
    problems = [f"not recorded: {c}" for c in sorted(found - set(listed))]
    problems += [f"recorded but gone: {c}" for c in sorted(set(listed) - found)]
    problems += [
        f"recorded twice: {c}"
        for c in sorted({c for c in listed if listed.count(c) > 1})
    ]
    for group in record["accepted"]:
        if f"`{group['call']}`" not in notes:
            problems.append(f"the upgrade notes do not name `{group['call']}`")
    return problems


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--base", type=Path, help="the recorded wheel, already downloaded"
    )
    args = parser.parse_args(argv)
    record = json.loads(RECORD.read_text(encoding="utf-8"))
    base = args.base or fetched_wheel(record)
    found = differences(
        models_of(wheel_sources(base, record["sha256"])), models_of(tree_sources(ROOT))
    )
    notes = upgrade_notes((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"))
    problems = findings(record, found, notes)
    for problem in problems:
        print(problem, file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    raise SystemExit(main())
