#!/usr/bin/env python3
"""Report which implementation-ready elements each requirement row still lacks.

The checklist is the section "Implementation-ready rows" of `specs/README.md`.
A row, together with its task card in `tasks.md` and its entry in `test-spec.md`,
must carry every element below. The check is a strict heuristic over text: it
finds labelled clauses, verifies paths against the tree and bans vague words.

Usage:
    scripts/check_row_readiness.py [--root DIR] [--scope open|all] [--spec DIR ...]
                                   [--format text|json|markdown] [--list-ready]

Exit status: 0 when every checked row is ready, 1 when at least one is not,
2 on a usage error. Standard library only.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from collections import defaultdict
from pathlib import Path
from typing import Any

ROW_LINE = re.compile(
    r"^\| `([A-Z][A-Z0-9-]*-R\d+(?:\.\d+)*)` \| (.*) \| ([^|]*) \|\s*$"
)
TASK_LINE = re.compile(
    r"^- \[[ xX]\] T\d+\s+(?:\[[^\]]*\]\s+)*([A-Z][A-Z0-9-]*-R\d+(?:\.\d+)*)\b"
)
ENTRY_LINE = re.compile(r"^- `([A-Z][A-Z0-9-]*-R\d+(?:\.\d+)*)`:")
ID_IN_TEXT = re.compile(r"\b([A-Z][A-Z0-9-]*-R\d+(?:\.\d+)*)\b")
PATH_ROOTS = (
    "crates/",
    "src/",
    "tools/",
    "scripts/",
    "tests/",
    "medulla/",
    "docs/",
    "proto/",
    "clients/",
    "examples/",
    "benches/",
    "conformance/",
    "docker/",
    "protocols/",
    "architecture/",
    ".config/",
)
_ROOTS_ALT = "|".join(re.escape(r) for r in PATH_ROOTS)
PATH_RE = re.compile(r"`((?:" + _ROOTS_ALT + r")[A-Za-z0-9_./<>{}*-]+)`")
TEST_RE = re.compile(
    r"`((?:"
    + _ROOTS_ALT
    + r")[A-Za-z0-9_./-]+\.(?:rs|py|toml|sh|ts))(?:::([A-Za-z0-9_:]+))?`"
)

# Banned vague phrases: a row states the chosen value instead.
VAGUE = (
    r"\bTBD\b",
    r"\bTBC\b",
    r"\be\.g\.",
    r"\bi\.e\. ",
    r"\bas appropriate\b",
    r"\bor similar\b",
    r"\betc\.?(?!\w)",
    r"\band so on\b",
    r"\bif needed\b",
    r"\bas needed\b",
    r"\bwhere applicable\b",
    r"\bto be decided\b",
    r"\bto be determined\b",
    r"\bsome kind of\b",
    r"\bsuitable\b",
    r"\breasonable\b",
    r"\bappropriate(ly)?\b",
    r"\bsimilar to\b",
    r"\bor so\b",
    r"\bfor example\b",
    r"\bfor instance\b",
    r"\bsuch as\b",
    r"\bperhaps\b",
    r"\bmaybe\b",
    r"\bpossibly\b",
    r"\bNEEDS CLARIFICATION\b",
    r"\bdecide later\b",
    r"\blater decision\b",
)
VAGUE_RE = re.compile("|".join(VAGUE), re.IGNORECASE)

# Element code -> (label regex, what is required, whether `n/a: <reason>` is accepted).
ELEMENTS = {
    "E01-files": (
        r"Files",
        "`Files:` with every crate and file path to change or create; an "
        "existing path must exist at head, a new one is written `new: <path>` "
        "under an existing directory",
        False,
    ),
    "E02-types": (
        r"Types",
        "`Types:` with each public type and function signature, with field "
        "names and types (or `n/a: <reason>`)",
        True,
    ),
    "E03-wire": (
        r"Wire",
        "`Wire:` with method name, request and response fields and serde "
        "names, and `Wire change: yes|no` (or `n/a: <reason>`)",
        True,
    ),
    "E04-refusals": (
        r"Refusal triggers",
        "`Refusal triggers:` giving, for every code of `Refuses:`, "
        "`CODE: <exact trigger> (declared in <path>)` (or none when "
        "`Refuses: none.`)",
        False,
    ),
    "E05-machine": (
        r"Machine",
        "`Machine:` with states, events, edges, guards and timeouts "
        "(or `n/a: <reason>`)",
        True,
    ),
    "E06-storage": (
        r"Storage",
        "`Storage:` with layout, key formats and `Migration:` (or `n/a: <reason>`)",
        True,
    ),
    "E07-flags": (
        r"Flags",
        "`Flags:` with the feature flags and the build profiles that "
        "include the row (or `n/a: <reason>`)",
        True,
    ),
    "E08-semantics": (
        r"Semantics",
        "`Semantics:` stating concurrency, idempotency and durability, each by name",
        False,
    ),
    "E09-limits": (
        r"Limits",
        "`Limits:` with numbers and units (or `n/a: <reason>`)",
        True,
    ),
    "E10-observability": (
        r"Observability",
        "`Observability:` naming each metric, log line and trace event "
        "(or `n/a: <reason>`)",
        True,
    ),
    "E11-security": (
        r"Security",
        "`Security:` naming the scope or role, and the tenant isolation rule",
        False,
    ),
    "E13-out-of-scope": (
        r"Out of scope",
        "`Out of scope:` listing what the row does not do",
        False,
    ),
    "E14-tests": (
        r"Tests",
        "`Tests:` in the test-spec entry with path::name, `Fixture:`, "
        "`Asserts:` and `Negative:`",
        False,
    ),
    "E15-accept": (
        r"Accept",
        "`Accept:` with the exact cargo or pytest commands and features",
        False,
    ),
    "E16-docs": (
        r"Docs",
        "`Docs:` with the document paths to change (or `n/a: <reason>`)",
        True,
    ),
}
LABEL_ANY = re.compile(
    r"(?:^|[\s.;(])("
    + "|".join(
        sorted(
            {v[0] for v in ELEMENTS.values()}
            | {
                "Fixture",
                "Asserts",
                "Negative",
                "Migration",
                "Wire change",
                "Depends",
                "Trigger",
                "Outcome",
                "Refuses",
                "Caller chain",
                "Shape",
            },
            key=len,
            reverse=True,
        )
    )
    + r"):"
)
MIN_NA_WORDS = 3


def clause(text: str, label: str) -> str | None:
    """Return the text of the clause `Label:` up to the next known label, or None."""
    m = re.search(r"(?:^|[\s.;(])" + label + r":\s*", text)
    if not m:
        return None
    rest = text[m.end() :]
    n = LABEL_ANY.search(rest)
    return (rest[: n.start()] if n else rest).strip()


def is_na(value: str) -> bool:
    m = re.match(r"n/a:\s*(.+)", value, re.IGNORECASE)
    return bool(m and len(m.group(1).split()) >= MIN_NA_WORDS)


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8") if path.exists() else ""


def load_rows(spec: Path):
    rows = {}
    for line in read(spec / "requirements.md").splitlines():
        m = ROW_LINE.match(line)
        if m:
            rows[m.group(1)] = {"req": m.group(2), "verify": m.group(3).strip()}
    cards: dict[str, list[str]] = defaultdict(list)
    cur = None
    for line in read(spec / "tasks.md").splitlines():
        t = TASK_LINE.match(line)
        if t:
            cur = t.group(1)
            cards[cur].append(line)
        elif cur and line[:1] in (" ", "\t"):
            cards[cur].append(line.strip())
        else:
            cur = None
    entries: dict[str, list[str]] = defaultdict(list)
    cur = None
    for line in read(spec / "test-spec.md").splitlines():
        e = ENTRY_LINE.match(line)
        if e:
            cur = e.group(1)
            entries[cur].append(line)
        elif cur and line[:1] in (" ", "\t"):
            entries[cur].append(line.strip())
        else:
            cur = None
    return rows, cards, entries


def status_of(spec: Path):
    p = spec / "status.json"
    if not p.exists():
        return None
    try:
        data = json.loads(p.read_text(encoding="utf-8"))
    except ValueError:
        return None
    return {r["id"]: r.get("delivery_state") for r in data.get("requirements", [])}


def path_state(root: Path, token: str, text: str) -> str:
    """ok | missing | new-ok | new-bad for one path token used in a Files clause."""
    p = token.rstrip("/")
    if "<" in p or "{" in p or "*" in p:
        return "bad"
    is_new = re.search(r"new:\s*`?" + re.escape(token), text) is not None
    if (root / p).exists():
        return "ok"
    if is_new:
        parent = (root / p).parent
        return (
            "new-ok" if parent.exists() or _parent_is_new(root, p, text) else "new-bad"
        )
    return "missing"


def _parent_is_new(root: Path, p: str, text: str) -> bool:
    parent = str(Path(p).parent)
    return re.search(r"new:\s*`?" + re.escape(parent), text) is not None


def check_row(
    root: Path,
    rid: str,
    row: dict,
    cards: list[str],
    entries: list[str],
    children: list[str],
) -> list[str]:
    miss: list[str] = []
    req = row["req"]
    all_text = " ".join([req, row["verify"], *cards, *entries])
    is_rollup = bool(children) or "(rollup)" in req.split("Trigger:")[0].lower()
    if is_rollup:
        return miss  # a rollup is ready when all children are; the caller derives it
    # Row shape of the spec standard.
    if clause(req, "Trigger") is None or not re.search(
        r"Trigger:\s*(When|While|If)\b", req
    ):
        miss.append("S01-trigger: a `Trigger: When|While|If ...` clause")
    if clause(req, "Outcome") is None:
        miss.append("S02-outcome: one `Outcome:` sentence")
    refuses = clause(req, "Refuses")
    if refuses is None:
        miss.append("S03-refuses: a `Refuses: CODE, ... .` or `Refuses: none.` clause")
    if clause(req, "Caller chain") is None:
        miss.append(
            "S04-caller-chain: a `Caller chain:` sentence from the entry point "
            "to the new code"
        )
    if clause(req, "Shape") is None:
        miss.append("S05-shape: a `Shape:` sentence")
    if clause(all_text, "Depends") is None:
        miss.append("E12-depends: a `Depends:` clause (or `Depends: none.`)")
    # Labelled elements.
    for code, (label, need, na_ok) in ELEMENTS.items():
        val = clause(all_text, label)
        if val is None or not val.strip(" .;"):
            miss.append(f"{code}: missing")
        elif is_na(val) and not na_ok:
            miss.append(f"{code}: `n/a` is not accepted here; {need}")
    # Files: paths must resolve.
    files = clause(all_text, "Files")
    if files:
        toks = PATH_RE.findall(files)
        if not toks:
            miss.append("E01-files: no backticked path under `Files:`")
        for t in toks:
            st = path_state(root, t, files)
            if st == "missing":
                miss.append(
                    f"E01-files: `{t}` does not exist at head; write `new: {t}` "
                    f"if the row creates it"
                )
            elif st == "new-bad":
                miss.append(
                    f"E01-files: the directory of new path `{t}` does not exist"
                )
            elif st == "bad":
                miss.append(f"E01-files: `{t}` is a pattern, not a path")
    # Refusals: every code of Refuses must be explained.
    if refuses is not None and not re.match(r"none\b", refuses, re.IGNORECASE):
        codes = re.findall(r"`?([A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+)`?", refuses)
        trig = clause(all_text, "Refusal triggers") or ""
        for c in dict.fromkeys(codes):
            if not re.search(re.escape(c) + r":\s*\S", trig):
                miss.append(
                    f"E04-refusals: code {c} has no "
                    f"`{c}: <trigger> (declared in <path>)`"
                )
            elif not re.search(
                re.escape(c) + r":[^;]*\(declared in `?(?:" + _ROOTS_ALT + r")",
                trig,
            ):
                miss.append(f"E04-refusals: code {c} names no declared code location")
    # Limits need a number.
    lim = clause(all_text, "Limits")
    if lim and not is_na(lim) and not re.search(r"\d", lim):
        miss.append("E09-limits: `Limits:` holds no number")
    # Observability names.
    obs = clause(all_text, "Observability")
    if obs and not is_na(obs) and not re.search(r"`[A-Za-z0-9_.:{}-]+`", obs):
        miss.append(
            "E10-observability: `Observability:` names no metric, log line "
            "or trace event in backticks"
        )
    # Wire flag.
    wire = clause(all_text, "Wire")
    if (
        wire
        and not is_na(wire)
        and clause(all_text, "Wire change") is None
        and "Wire change" not in wire
    ):
        miss.append("E03-wire: no `Wire change: yes|no` flag")
    # Storage migration.
    sto = clause(all_text, "Storage")
    if sto and not is_na(sto) and clause(all_text, "Migration") is None:
        miss.append(
            "E06-storage: no `Migration:` statement (`Migration: none.` is a statement)"
        )
    # Security names a scope or role and a tenant rule.
    sec = clause(all_text, "Security")
    if sec and not re.search(r"tenant", sec, re.IGNORECASE):
        miss.append("E11-security: `Security:` states no tenant isolation rule")
    # Tests: path::name resolves; fixture, asserts, negative.
    tests = clause(" ".join([*entries, row["verify"]]), "Tests") or ""
    tokens = TEST_RE.findall(" ".join([*entries, row["verify"]]))
    if not tokens or not any(n for _, n in tokens):
        miss.append("E14-tests: no bound test as `path::name`")
    else:
        for path, _name in tokens:
            if not (root / path).exists() and not re.search(
                r"new:\s*`?" + re.escape(path), " ".join(entries)
            ):
                miss.append(
                    f"E14-tests: test file `{path}` does not exist at head and "
                    f"is not written `new: {path}`"
                )
    for lab in ("Fixture", "Asserts", "Negative"):
        v = clause(" ".join(entries), lab)
        if v is None or not v.strip(" .;"):
            miss.append(f"E14-tests: the test-spec entry has no `{lab}:`")
    del tests
    # Accept commands.
    acc = clause(all_text, "Accept")
    if acc and not re.search(
        r"`(?:cargo|pytest|python3? -m pytest|uv run|scripts/)[^`]*`", acc
    ):
        miss.append(
            "E15-accept: `Accept:` holds no cargo or pytest command in backticks"
        )
    if (
        acc
        and re.search(r"cargo (?:test|nextest|clippy|check)", acc)
        and "-p " not in acc
        and "--workspace" not in acc
    ):
        miss.append(
            "E15-accept: a cargo command names no crate (`-p <crate>`) or `--workspace`"
        )
    # Vague phrases anywhere in the row, its card or its entry.
    seen = []
    for m in VAGUE_RE.finditer(all_text):
        w = m.group(0)
        if w.lower() not in seen:
            seen.append(w.lower())
    if seen:
        miss.append(
            "E17-vague: banned phrase "
            + ", ".join(f"`{w}`" for w in seen)
            + "; state the chosen value"
        )
    # Depends resolves is checked by the caller (needs the row index).
    return miss


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--root", default=".", help="repository root")
    ap.add_argument(
        "--scope",
        choices=("open", "all"),
        default="open",
        help=(
            "open: rows whose computed state is SPECIFIED or LANDED "
            "(reads specs/*/status.json); all: every row"
        ),
    )
    ap.add_argument(
        "--spec",
        action="append",
        default=[],
        help="limit to one spec directory name (repeatable)",
    )
    ap.add_argument("--format", choices=("text", "json", "markdown"), default="text")
    ap.add_argument(
        "--explain", action="store_true", help="print the element table and exit"
    )
    ap.add_argument("--list-ready", action="store_true", help="also list ready rows")
    args = ap.parse_args(argv)
    if args.explain:
        for code, (_label, need, _na) in ELEMENTS.items():
            print(f"{code}: {need}")
        return 0
    root = Path(args.root).resolve()
    specs = sorted(
        p for p in (root / "specs").iterdir() if (p / "requirements.md").exists()
    )
    if args.spec:
        specs = [p for p in specs if p.name in args.spec]
        if not specs:
            print("no such spec directory", file=sys.stderr)
            return 2
    index: dict[str, tuple[str, dict]] = {}
    per_spec = {}
    for sp in specs:
        rows, cards, entries = load_rows(sp)
        per_spec[sp] = (rows, cards, entries, status_of(sp))
        for rid, r in rows.items():
            index[rid] = (sp.name, r)
    report: dict[str, dict[str, dict[str, Any]]] = {}
    for sp, (rows, cards, entries, st) in per_spec.items():
        ids = list(rows)
        out: dict[str, dict[str, Any]] = {}
        for rid in ids:
            req = rows[rid]["req"]
            if req.lstrip("* ").upper().startswith("RETIRED"):
                continue
            if (
                args.scope == "open"
                and st is not None
                and st.get(rid) not in ("SPECIFIED", "LANDED", None)
            ):
                continue
            children = [c for c in ids if c.startswith(rid + ".")]
            miss = check_row(
                root, rid, rows[rid], cards.get(rid, []), entries.get(rid, []), children
            )
            for d in re.findall(
                r"\b([A-Z][A-Z0-9-]*-R\d+(?:\.\d+)*)\b",
                clause(" ".join([req, *cards.get(rid, [])]), "Depends") or "",
            ):
                if d not in index and not d.startswith(
                    (
                        "ARBORA-",
                        "SCION-",
                        "MERISTEM-",
                        "CONN-",
                        "PIPE-",
                        "OVERSTORY-",
                        "TUIG-",
                        "AXIL-",
                        "US-",
                        "CITY-",
                        "IDE-",
                        "RM-",
                        "UNDERSTORY-",
                    )
                ):
                    miss.append(f"E12-depends: `{d}` names no row")
            out[rid] = {"missing": miss, "rollup": bool(children)}
        # A rollup is ready when every child it owns is ready.
        for rid, v in out.items():
            if v["rollup"]:
                bad = [c for c in out if c.startswith(rid + ".") and out[c]["missing"]]
                if bad:
                    v["missing"].append(
                        f"E19-children: {len(bad)} child row(s) not ready"
                    )
        report[sp.name] = out
    total = sum(len(v) for v in report.values())
    ready = sum(1 for v in report.values() for r in v.values() if not r["missing"])
    if args.format == "json":
        json.dump(
            {"total": total, "ready": ready, "specs": report}, sys.stdout, indent=1
        )
        print()
    else:
        md = args.format == "markdown"
        print(
            f"{'# ' if md else ''}rows checked: {total}; ready: {ready}; "
            f"not ready: {total - ready}"
        )
        for name, out in report.items():
            nr = {k: v for k, v in out.items() if v["missing"]}
            rd = len(out) - len(nr)
            print(
                f"\n{'## ' if md else ''}{name}: {len(out)} rows, {rd} ready, "
                f"{len(nr)} not ready"
            )
            for rid, v in nr.items():
                print(f"- {rid}" if md else f"  {rid}")
                for m in v["missing"]:
                    print(f"    - {m}" if md else f"    {m}")
            if args.list_ready:
                for rid, v in out.items():
                    if not v["missing"]:
                        print(f"  ready {rid}")
    return 0 if ready == total else 1


if __name__ == "__main__":
    sys.exit(main())
