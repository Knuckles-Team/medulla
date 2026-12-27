"""Requests of every form a method has, each of them one the engine decodes.

The smallest request of a method shows only the first form of an operation and no field
that may be left out. The door of a right is asked about all of them, so the walk over
the methods sends one request for each form, and one with every field.
"""

from __future__ import annotations

import json
import re
from collections.abc import Iterator
from pathlib import Path as File
from typing import Any

from medulla.client import _engine_method_body, _method_sends_params

Schema = dict[str, Any]
Path = tuple[str, ...]

REQUESTS = File(__file__).parents[1] / "fixtures/previous_release/requests.json"
# The unions this many keys below the parameters are walked form by form.
NEAR = 3
# A union further down whose forms name a graph.
DEEPER = "source_selector"
MISSING = re.compile(r"missing field `(\w+)`")
VARIANT = re.compile(
    r"unknown variant `(text\d+)`, expected one of `([^`]+)`(?:.*`([^`]+)`)?"
)
NAMED = re.compile(r"text\d+")
# What a text has to look like where the engine reads it as something else, by the
# words of its refusal, which name the text.
SHAPES = (
    ("scope kind", "graph"),
    ("ingress surface", "workflow"),
    ("canonical decimal", "1"),
    ("application name", "app"),
    ("unknown variant", "known"),
)
# The same for the texts under a key of a digest; these refusals do not name the text.
HEX = "0" * 64
DIGESTS = (
    ("must start with 'sha256:'", "sha256:" + HEX),
    ("32 bytes encoded as lowercase hex", HEX),
    ("invalid digit found in string", HEX),
)
DIGEST_KEY = re.compile(r"(digest|sha256|hash|nonce|key|signature)(_hex)?$")
# A union of more forms than this is a request inside a request, with a walk of its own.
MANY_FORMS = 300

# Requests whose schema says less than the engine reads.
_ENTITY = {"application": "app", "entity_id": "one"}
_SESSIONS = {
    "tenant_id": "one",
    "manifest_id": "one",
    "manifest_revision": 1,
    "manifest_digest": HEX,
    "declared_total": 0,
    "sync_receipt_id": "one",
    "sync_receipt_digest": HEX,
    "source_cursor": "one",
    "records": [],
    "unavailable": [],
}
# Values of a type the engine checks as a whole, by the title of its schema.
VALUES: dict[str, Any] = {
    "ShareGrant": {"node_id": "one", "scope": "private", "grantees": []},
}
GIVEN: dict[str, list[dict[str, Any]]] = {
    "ApproveEntityLink": [{"left": _ENTITY, "right": {**_ENTITY, "entity_id": "two"}}],
    "CodeNavigation": [{"request": {"action": "nav", "symbol": "one"}}],
    "IndexHarnessSessionBatch": [{"batch": _SESSIONS}],
    "ProcessDocumentExport": [
        {"source": {"kind": "model", "model_iri": "urn:one"}, "format": "bpmn20"}
    ],
    "ProcessDocumentImport": [
        {"document": {"format": "bpmn20", "document": b"<a/>"}, "model_iri": "urn:one"}
    ],
    "ProcessModelImport": [
        {
            "workflow": {
                "schema": "one",
                "name": "one",
                "steps": [],
                "flows": [],
                "digest": HEX,
                "source": {"system": "bpmn20", "model_id": "one"},
            },
            "workflow_id": "one",
        }
    ],
    "RunMetrics": [{"request": {"tenant": "one", "query": "cost"}}],
}
RECORDED = ("ApplyChangeEnvelope", "Solve", "SourceIngest", "SqlSourceBatch")


def recorded() -> dict[str, list[dict[str, Any]]]:
    """The requests of the recorded traffic for methods the generator cannot make."""
    rows = json.loads(REQUESTS.read_text())["rows"]
    found = {
        method: [row["params"] for row in rows if row["method"] == method]
        for method in RECORDED
    }
    changes = [params["envelope"] for params in found["ApplyChangeEnvelope"]]
    for change in changes:
        # The authority of a batch names the digest of its events since then.
        change["mutation"]["envelope"]["operation"].setdefault("outbox_digest", HEX)
    VALUES["MutationScopeIdentity"] = changes[0]["mutation"]["identity"]
    return {**found, "ApplyChangeEnvelopes": [{"envelopes": changes}]}


class Builder:
    """Builds one value of a schema from a choice of forms and of optional fields."""

    def __init__(
        self, defs: Schema, forms: dict[Path, int], optional: bool, only: Path = ()
    ) -> None:
        self.defs = defs
        self.forms = forms
        self.optional = optional
        # The one optional field to build, with all that is in it.
        self.only = only
        # The optional fields that were left out.
        self.left_out: set[Path] = set()
        self.wanted: set[str] = set()
        self.texts: dict[Path, str] = {}
        self.given: dict[str, Path] = {}
        self.bytes: Any = b"\x00"
        self.digest = ""
        self.structs = False
        # Where a word was written, and the last word that could stand there.
        self.unit: tuple[Path, str] | None = None
        self.met: dict[Path, int] = {}

    def resolved(self, schema: Schema) -> Schema:
        while "$ref" in schema:
            schema = self.defs[schema["$ref"].rsplit("/", 1)[1]]
        return schema

    def value(self, schema: Schema, path: Path, depth: int = 0) -> Any:
        schema = self.resolved(schema)
        if schema.get("title") in VALUES:
            return VALUES[schema["title"]]
        if "const" in schema or "enum" in schema:
            word = schema["const"] if "const" in schema else schema["enum"][0]
            return {word: {}} if self.structs and path in self.forms else word
        for key in ("anyOf", "oneOf", "allOf"):
            if key in schema:
                parts = [p for p in schema[key] if p.get("type") != "null"]
                self.met[path] = len(parts)
                part = parts[self.forms.get(path, 0) % len(parts)]
                return self.value(part, path, depth + 1)
        kind = schema.get("type")
        if kind == "object" and schema.get("additionalProperties") is True:
            return dict.fromkeys(self.wanted, "text")
        if kind == "object":
            return self.fields(schema, path, depth)
        if kind == "array":
            return self.entries(schema, path, depth)
        if kind == "string":
            return self.text(schema, path)
        if kind in ("integer", "number"):
            return max(schema.get("minimum", 0), 1)
        return True if kind == "boolean" else {}

    def fields(self, schema: Schema, path: Path, depth: int) -> dict[str, Any]:
        required = schema.get("required", [])
        built = {}
        for name, field in schema.get("properties", {}).items():
            here = (*path, name)
            wanted = name in required or name in self.wanted
            if wanted or self.takes(here, depth):
                built[name] = self.value(field, here, depth + 1)
            else:
                self.left_out.add(here)
        return built

    def takes(self, path: Path, depth: int) -> bool:
        """Whether the optional field at `path` is built."""
        near = min(len(path), len(self.only))
        inside = near > 0 and path[:near] == self.only[:near]
        return depth < 8 and (self.optional or inside)

    def entries(self, schema: Schema, path: Path, depth: int) -> list[Any]:
        if "prefixItems" in schema:
            return [self.value(p, path, depth + 1) for p in schema["prefixItems"]]
        count = max(schema.get("minItems", 0), 1)
        return [
            self.value(schema.get("items", {}), path, depth + 1) for _ in range(count)
        ]

    def text(self, schema: Schema, path: Path) -> Any:
        if schema.get("format") == "binary":
            return self.bytes
        if path in self.texts:
            return self.texts[path]
        digits = max(schema.get("minLength", 0), 64 if "pattern" in schema else 0)
        if self.digest and DIGEST_KEY.search(path[-1]):
            return self.digest
        if digits:
            return "0" * digits
        name = f"text{len(self.given)}"
        self.given[name] = path
        return name

    def repair(self, said: str) -> bool:
        """Whether something was changed after the engine's refusal `said`."""
        if (needs := MISSING.search(said)) and needs[1] not in self.wanted:
            self.wanted.add(needs[1])
            return True
        if (variant := VARIANT.search(said)) and variant[1] in self.given:
            self.unit = (self.given[variant[1]], variant[3] or variant[2])
            return self.write(self.given[variant[1]], variant[2])
        if "byte array, expected" in said and self.bytes == b"\x00":
            self.bytes = [0] * (32 if "length 32" in said else 1)
            return True
        if "unit variant, expected" in said and self.unit and self.write(*self.unit):
            return True
        if "unit variant, expected struct" in said and not self.structs:
            self.structs = True
            return True
        for words, digest in DIGESTS:
            if words in said and self.digest != digest:
                self.digest = digest
                return True
        named = NAMED.search(said)
        path = self.given.get(named[0]) if named else None
        for words, text in SHAPES:
            if path is not None and words in said:
                return self.write(path, HEX if DIGEST_KEY.search(path[-1]) else text)
        return False

    def write(self, path: Path, text: str) -> bool:
        changed = self.texts.get(path) != text
        self.texts[path] = text
        return changed


def _choices(schema: Schema) -> list[dict[Path, int]]:
    """The choice of each form of each union near the top of a request."""
    found: list[dict[Path, int]] = [{}]
    seen: set[Path] = set()
    for chosen in found:
        builder = Builder(schema.get("$defs", {}), chosen, True)
        builder.value(schema, ())
        for path, count in sorted(builder.met.items()):
            near = len(path) <= NEAR or path[-1] == DEEPER
            if path in seen or not near or count > MANY_FORMS:
                continue
            seen.add(path)
            found += [{**chosen, path: index} for index in range(1, count)]
    return found


def _decodable(method: str, builder: Builder, schema: Schema) -> tuple[Any, str]:
    """The request `builder` makes, repaired until the engine decodes it."""
    while True:
        builder.given.clear()
        params = builder.value(schema, ())
        params = params if _method_sends_params(method) else params or None
        try:
            _engine_method_body(method, params)
        except (ValueError, TypeError) as refused:
            if not builder.repair(str(refused)):
                return None, str(refused)
        else:
            return params, ""


def requests_of(method: str, model: Any) -> Iterator[tuple[dict[Path, int], Any, str]]:
    """Each form of `method`: the choice, the request, and why it has none."""
    given = {**GIVEN, **recorded()}.get(method, [])
    for params in given:
        yield {}, params, ""
    empty: dict[str, Any] = {"type": "object"}
    schema: dict[str, Any] = model.model_json_schema() if model else empty
    defs = schema.get("$defs", {})
    for chosen in _choices(schema):
        whole, whole_why = _decodable(method, Builder(defs, chosen, True), schema)
        if not whole_why:
            yield chosen, whole, ""
            if chosen:
                continue
        required = Builder(defs, chosen, False)
        small, why = _decodable(method, required, schema)
        if not why:
            yield chosen, small, ""
        elif whole_why and not given:
            yield chosen, None, why
        # A field that may be left out stands alone when all together cannot be sent.
        for field in sorted(required.left_out) if whole_why and not chosen else ():
            one, why = _decodable(method, Builder(defs, chosen, False, field), schema)
            if not why:
                yield {}, one, ""
