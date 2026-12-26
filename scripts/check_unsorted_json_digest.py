#!/usr/bin/env python3
"""Refuse a digest taken over unsorted JSON.

A build of `serde_json` with `preserve_order` keeps a `serde_json::Map`, a `Value`
object or a `json!{}` literal in INSERTION order, and one dependency that asks for the
feature turns it on for every crate. In such a build, hashing its `serde_json::to_vec` /
`to_string` / `.to_string()` / `rmp_serde::to_vec*` bytes yields a digest that follows
the order a client wrote its keys in, which no independent client can reproduce.

A second rule refuses a `DefaultHasher` result rendered into text (`format!` of
`finish()`): such a hash is a stored or sent id, and std does not promise the algorithm
across Rust versions. Use `Digest256::short_id`.

The gate scans non-test Rust under `crates/`. In each function that feeds a hash sink
(`Sha256::digest`, `Digest256::sha256`/`framed`, `sha256_hex`, `.update(`), it flags a
serialization of a value the function itself names as a `Value`, a `Map`, a collection
of `Value`, or a `json!` literal, when that serialization is inside the sink arguments
or bound to a variable the sink uses. A function that routes through `canonical_json`,
`canonical_value_of` or `sorted_value` (medulla_method_contract::contract) is clean.
There is no allowlist: a typed struct that holds no `Value` is never named as one, so
it never matches.

Limit, stated: the gate sees only types the function spells out. A typed struct that
embeds a `Value` field is not seen; keep those digests behind
`sorted_value`/`canonical_value_of`.
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEST_PATH = re.compile(
    r"/tests/|-tests/|_tests|tests\.rs|/test_support|/benches/|/examples/"
)

SINK = re.compile(
    r"(Sha256::digest|Sha256::new|Digest256::sha256|Digest256::framed|sha256_hex|sha256_label|hex_sha256|\.update\s*\()"
)
OK = re.compile(r"canonical_json|canonical_value_of|sorted_value")
VALTY = r"(?:&\s*)?(?:serde_json::)?(?:Value|Map<[^>]*>|serde_json::Map<[^>]*>)"


def fns(t):
    for m in re.finditer(r"\bfn\s+\w+", t):
        i = t.find("{", m.end())
        semi = t.find(";", m.end())
        if i < 0 or (0 <= semi < i):
            continue
        d = 0
        j = i
        while j < len(t):
            if t[j] == "{":
                d += 1
            elif t[j] == "}":
                d -= 1
                if d == 0:
                    break
            j += 1
        yield m.group(0), t[m.start() : j + 1], t.count("\n", 0, m.start()) + 1


def valuey(body):
    ids = set(re.findall(r"\b(\w+)\s*:\s*" + VALTY + r"(?![\w<])", body))
    ids |= set(
        re.findall(
            r"let\s+(?:mut\s+)?(\w+)\s*(?::\s*"
            + VALTY
            + r")?\s*=\s*(?:serde_json::)?(?:json!|Value::|Map::new|serde_json::Map)",
            body,
        )
    )
    ids |= set(
        re.findall(
            r"let\s+(?:mut\s+)?(\w+)\s*:\s*(?:serde_json::)?(?:Value|Map<)", body
        )
    )
    ids |= set(
        re.findall(
            r"\b(\w+)\s*:\s*&?\s*(?:\[|Vec<|BTreeMap<|Option<|&)*"
            r"[\w:, <>\[\]]*\bValue\b",
            body,
        )
    )
    return ids


def sink_args(body):
    out = []
    for m in re.finditer(SINK, body):
        k = body.find("(", m.start())
        if k < 0:
            continue
        d = 0
        j = k
        while j < len(body):
            if body[j] == "(":
                d += 1
            elif body[j] == ")":
                d -= 1
                if d == 0:
                    break
            j += 1
        out.append(body[k : j + 1])
    return out


SER = re.compile(
    r"(serde_json::to_(?:vec|string)(?:_pretty)?|rmp_serde::to_vec(?:_named)?)\s*\(\s*&?\s*\*?\s*((?:serde_json::)?json!|[A-Za-z_]\w*)"
)


def _default_hasher_ids(path: str, body: str, line: int) -> list[tuple[str, int, str]]:
    """A `DefaultHasher` result rendered into a string (`format!(.. finish() ..)`).

    A hash rendered as text is an id that is stored or sent; std does not promise the
    algorithm across Rust versions. A `finish()` kept as a number (a lock stripe, a
    process-local cache key) is not flagged.
    """
    if "DefaultHasher" not in body:
        return []
    found: list[tuple[str, int, str]] = []
    for match in re.finditer(r"format!\s*\(", body):
        depth = 0
        end = match.end() - 1
        while end < len(body):
            if body[end] == "(":
                depth += 1
            elif body[end] == ")":
                depth -= 1
                if depth == 0:
                    break
            end += 1
        if "finish()" in body[match.start() : end]:
            at = line + body.count("\n", 0, match.start())
            found.append((path, at, "DefaultHasher rendered into an id"))
    return found


def scan(f, t):
    out = []
    k = t.find("#[cfg(test)]")
    if k >= 0:
        t = t[:k]
    for _name, body, line in fns(t):
        out.extend(_default_hasher_ids(f, body, line))
        if not SINK.search(body) or OK.search(body):
            continue
        v = valuey(body)
        args = sink_args(body)
        joined = "\n".join(args)
        calls = [
            (m.start(), m.group(1) + " of " + m.group(2), m.group(2))
            for m in SER.finditer(body)
            if "json!" in m.group(2) or m.group(2) in v
        ]
        calls += [
            (m.start(), m.group(1) + ".to_string()", m.group(1))
            for m in re.finditer(r"\b(\w+)\s*\.to_string\(\)", body)
            if m.group(1) in v
        ]
        for pos, what, _ident in calls:
            stmt_start = body.rfind("\n", 0, pos) + 1
            stmt = body[stmt_start : pos + 120]
            bound = re.match(r"\s*let\s+(?:mut\s+)?(\w+)", stmt)
            inline = any(
                pos >= body.find(a) and pos <= body.find(a) + len(a)
                for a in args
                if body.find(a) >= 0
            )
            via = bound and re.search(r"\b" + bound.group(1) + r"\b", joined)
            if inline or via:
                out.append((f, line + body.count("\n", 0, pos), what))
    return out


def scan_source(path: str, text: str) -> list[tuple[str, int, str]]:
    """The findings for one Rust source text."""
    return scan(path, text)


def scan_tree(root: Path = ROOT) -> list[tuple[str, int, str]]:
    files = subprocess.check_output(
        ["git", "ls-files", "crates"], cwd=root, text=True
    ).split()
    findings: list[tuple[str, int, str]] = []
    for name in files:
        if not name.endswith(".rs") or TEST_PATH.search(name):
            continue
        findings.extend(scan(name, (root / name).read_text(errors="ignore")))
    return findings


def main() -> int:
    findings = scan_tree()
    for path, line, what in findings:
        print(
            f"{path}:{line}: digest over unsorted JSON ({what}); hash "
            "medulla_method_contract::contract::canonical_json instead"
        )
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
