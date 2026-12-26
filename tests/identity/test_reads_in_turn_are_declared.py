"""A read that is answered in the turn of a writer says so (MEDULLA-IDENTITY-R760.29).

The store takes a request into that turn only when its admission says so, and the admission
follows the capability row of its method. The check reads the source: from each function that
sends the writer a command of its own, back to the methods that call it. This check is not complete:

- It follows a function by its name and ends at a name that several functions have. So it finds
  no method for the commands of the views and of the outbox.
- It leaves out the commands that every changing method shares.

The other half is a running test: the store of a test build ends the test at once when a read
reaches the turn of a writer undeclared, or writes there.
"""

from __future__ import annotations

import re
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-IDENTITY-R760.29")]

ROOT = Path(__file__).resolve().parents[2]
BACKEND = "crates/medulla-persistence/src/redb_backend/"
#: What every changing method shares. The rights rule of a write refuses a read there.
SHARED = {
    "Mutation",
    "RegisterGraph",
    "CrossModalCommit",
    "CrossModalBatchCommit",
    "MutationBatchCommit",
    "ChangeEnvelopeCommit",
    "ChangeEnvelopesCommit",
}
TOKEN = re.compile(r"\bfn (\w+)|(?<!contract::)\bMethod::(\w+)|\b(\w+)\s*\(")
ROW = re.compile(
    r'\("(\w+)",\s*spec\(make_policy\((true|false),\s*DurabilityDomain::(\w+)'
)


def _sources() -> dict[str, str]:
    listed = subprocess.run(
        ["git", "ls-files", "crates/*/src/*.rs", "src/*.rs"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split()
    return {
        name: (ROOT / name).read_text(encoding="utf-8")
        for name in listed
        if "test" not in name
    }


def _own_commands(commands: str) -> set[str]:
    """The commands of the writer that are held to the rights of a caller, but the shared ones."""
    listed = commands.split("let sent_by_the_caller = match &self {")[1]
    named = set(re.findall(r"Self::(\w+) \{ \.\. \}", listed.split("_ => false")[0]))
    assert SHARED <= named, "a shared command has another name now"
    return named - SHARED


def _calls(sources: dict[str, str]) -> dict[str, set[tuple[str, str | None]]]:
    """By function: who calls it, and for which method."""
    calls: dict[str, set[tuple[str, str | None]]] = defaultdict(set)
    for path, text in sources.items():
        # The store routes no method: one it names is an example of a write.
        routes = not path.startswith("crates/medulla-persistence/")
        inside, method = "", None
        for token in TOKEN.finditer(text):
            defined, arm, called = token.groups()
            if defined:
                inside, method = defined, None
            elif arm:
                method = arm if routes else None
            elif inside and called != inside:
                calls[called].add((inside, method))
    return calls


def test_every_method_that_reads_in_the_turn_of_a_writer_is_declared() -> None:
    sources = _sources()
    rows = {
        name: (changes == "true", domain)
        for path, text in sources.items()
        if path.startswith("crates/medulla-capabilities/src/domains/")
        for name, changes, domain in ROW.findall(text)
    }
    assert len(rows) > 700
    calls, reached = _calls(sources), {}
    defined = Counter(
        name for text in sources.values() for name in re.findall(r"\bfn (\w+)", text)
    )
    for command in _own_commands(sources[f"{BACKEND}commands.rs"]):
        sent = [
            re.findall(r"\bfn (\w+)", text[: use.start()])[-1]
            for path, text in sources.items()
            if path.startswith(BACKEND)
            and not path.endswith(("/commands.rs", "/writer_commands.rs"))
            for use in re.finditer(rf"\bCmd::{command}\b", text)
        ]
        assert sent, f"nothing sends {command}"
        seen, open_calls = set(sent), list(sent)
        while open_calls:
            for caller, method in calls[open_calls.pop()]:
                if method in rows:
                    reached.setdefault(method, command)
                elif defined[caller] == 1 and caller not in seen:
                    seen.add(caller)
                    open_calls.append(caller)
    reads = {name: command for name, command in reached.items() if not rows[name][0]}
    assert "VerifyWorkItemClaimCapability" in reads, "the check found no route"
    undeclared = {name for name in reads if rows[name][1] == "None"}
    assert not undeclared, {name: reads[name] for name in undeclared}
