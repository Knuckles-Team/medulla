"""How the answers of this release differ from the answers of the previous one.

`tests/fixtures/previous_release/answers.json` holds one JSON schema for each answer
that the generated client of the previous release decodes. After a release, install
its client into an empty environment and write the file again:

    python tests/_previous_answers.py <release> <path of answers.json>
"""

from __future__ import annotations

import importlib
import inspect
import json
import pkgutil
import sys
import typing
from collections.abc import Iterator
from typing import Any

Schema = dict[str, Any]


def installed_answers() -> dict[str, Schema]:
    """The schema of every answer the importable `medulla.generated` client decodes."""
    from pydantic import TypeAdapter

    import medulla.generated as generated
    from medulla.generated import _runtime, models

    every_model = {name: getattr(models, name) for name in dir(models)}
    answers: dict[str, Schema] = {}
    for module_info in pkgutil.iter_modules(generated.__path__):
        if module_info.name == "models":
            continue
        module = importlib.import_module(f"medulla.generated.{module_info.name}")
        names = {**every_model, "_models": models, **vars(module)}
        for name, function in vars(module).items():
            if not inspect.isfunction(function) or not name.startswith(
                ("send_", "decode_")
            ):
                continue
            hint = typing.get_type_hints(function, globalns=names).get("return")
            if hint in (None, type(None), Any, _runtime.OpaqueResult):
                # Untyped: only that the call exists is recorded.
                answers[name] = {}
            else:
                schema = TypeAdapter(hint).json_schema(mode="validation")
                answers[name] = _shape(schema)
    return answers


def _shape(schema: Schema) -> Schema:
    """The schema without the texts that say nothing about what is admitted."""
    short = {
        key: value
        for key, value in schema.items()
        if key != "description" and (key != "title" or "properties" in schema)
    }
    for key in ("items", "additionalProperties"):
        if isinstance(schema.get(key), dict):
            short[key] = _shape(schema[key])
    for key in ("$defs", "properties"):
        if key in schema:
            short[key] = {name: _shape(row) for name, row in schema[key].items()}
    for key in ("anyOf", "oneOf"):
        if key in schema:
            short[key] = [_shape(row) for row in schema[key]]
    return short


def _resolved(schema: Schema, root: Schema) -> Schema:
    while "$ref" in schema:
        schema = root["$defs"][schema["$ref"].rsplit("/", 1)[-1]]
    return schema


def _variants(schema: Schema, root: Schema) -> list[Schema]:
    schema = _resolved(schema, root)
    for key in ("anyOf", "oneOf"):
        if key in schema:
            return [v for part in schema[key] for v in _variants(part, root)]
    return [schema]


def _open(schema: Schema) -> bool:
    """Whether the schema admits every value."""
    return not set(schema) - {"title", "default", "description"}


def _tags(schema: Schema) -> dict[str, Any]:
    fields = schema.get("properties", {})
    return {key: value["const"] for key, value in fields.items() if "const" in value}


def _values(schema: Schema) -> set[Any] | None:
    if "const" in schema:
        return {schema["const"]}
    return set(schema["enum"]) if "enum" in schema else None


def differences(old: Schema, new: Schema) -> set[str]:
    """What an answer of `new` can hold that a reader of `old` refuses or misses."""
    found: set[str] = set()
    seen: set[tuple[int, int]] = set()

    def compare(before: Schema, after: Schema, where: str) -> None:
        known = _variants(before, old)
        if any(_open(variant) for variant in known):
            return
        for variant in _variants(after, new):
            compare_variant(known, variant, where)

    def compare_variant(known: list[Schema], variant: Schema, where: str) -> None:
        values = _values(variant)
        if values is not None:
            allowed = [_values(row) for row in known]
            if any(
                row.get("type") == "string" and own is None
                for row, own in zip(known, allowed, strict=True)
            ):
                return
            missing = values.difference(*(own for own in allowed if own))
            found.update(f"{where} has the new value {value}" for value in missing)
            return
        kinds = {variant.get("type")} | (
            {"number"} if variant.get("type") == "integer" else set()
        )
        same = [
            row
            for row in known
            if row.get("type") in kinds
            and ("properties" in row) == ("properties" in variant)
        ]
        name = str(variant.get("title", variant.get("type")))
        if "properties" in variant:
            same = [row for row in same if _tags(row) == _tags(variant)]
        if not same:
            found.add(f"{where} can be {name}")
        elif "properties" in variant:
            compare_fields(same, variant, name)
        elif variant.get("type") == "array" and "items" in variant:
            compare(same[0].get("items", {}), variant["items"], where)
        elif isinstance(variant.get("additionalProperties"), dict):
            extra = same[0].get("additionalProperties")
            compare(
                extra if isinstance(extra, dict) else {},
                variant["additionalProperties"],
                where,
            )

    def compare_fields(same: list[Schema], variant: Schema, name: str) -> None:
        named = [row for row in same if row.get("title") == name] or same
        fields = variant["properties"]
        before = max(named, key=lambda row: len(row["properties"].keys() & fields))
        if (id(before), id(variant)) in seen:
            return
        seen.add((id(before), id(variant)))
        for field, schema in fields.items():
            if field in before["properties"]:
                compare(before["properties"][field], schema, f"{name}.{field}")
            elif before.get("additionalProperties") is False:
                found.add(f"{name}.{field} is new")
        for field in before.get("required", []):
            if field not in fields:
                found.add(f"{name}.{field} is gone")
            elif field not in variant.get("required", []):
                found.add(f"{name}.{field} can be absent")

    compare(old, new, "the answer")
    return found


def refusals(schema: Schema, value: Any) -> list[str]:
    """Why a reader of `schema` refuses `value`; empty when it reads it."""

    def check(part: Schema, value: Any, where: str) -> list[str]:
        reasons = [check_variant(row, value, where) for row in _variants(part, schema)]
        # The variant that comes nearest says most.
        return min(reasons, key=len)

    def check_variant(row: Schema, value: Any, where: str) -> list[str]:
        if _open(row):
            return []
        values = _values(row)
        if values is not None:
            return [] if value in values else [f"{where}: the value {value!r}"]
        if not _is_a(row.get("type"), value):
            return [f"{where}: {type(value).__name__} is not {row.get('type')}"]
        if isinstance(value, list):
            items = row.get("items", {})
            return [
                reason
                for index, item in enumerate(value)
                for reason in check(items, item, f"{where}[{index}]")
            ]
        if isinstance(value, dict):
            return list(check_fields(row, value, where))
        return []

    def check_fields(row: Schema, value: dict[str, Any], where: str) -> Iterator[str]:
        fields = row.get("properties", {})
        extra = row.get("additionalProperties", True)
        for field in row.get("required", []):
            if field not in value:
                yield f"{where}.{field}: missing"
        for field, item in value.items():
            if field in fields:
                yield from check(fields[field], item, f"{where}.{field}")
            elif extra is False:
                yield f"{where}.{field}: not known"
            elif isinstance(extra, dict):
                yield from check(extra, item, f"{where}.{field}")

    return check(schema, value, "answer")


def _is_a(kind: str | None, value: Any) -> bool:
    if isinstance(value, bool):
        return kind in (None, "boolean")
    kinds: dict[str | None, tuple[type, ...]] = {
        "null": (type(None),),
        "string": (str, bytes),
        "integer": (int,),
        "number": (int, float),
        "array": (list, tuple),
        "object": (dict,),
        "boolean": (),
    }
    return kind is None or isinstance(value, kinds[kind])


def main(release: str, target: str) -> None:
    answers = installed_answers()

    def compact(name: str) -> str:
        schema = json.dumps(answers[name], sort_keys=True, separators=(",", ":"))
        return f"{json.dumps(name)}:{schema}"

    rows = ",\n".join(compact(name) for name in sorted(answers))
    with open(target, "w", encoding="utf-8") as file:
        file.write(f'{{"release":{json.dumps(release)},"answers":{{\n{rows}\n}}}}\n')


if __name__ == "__main__":
    main(*sys.argv[1:])
