#!/usr/bin/env python3
"""Results of the Python suite when it runs in parts (MEDULLA-SDLC-R033.4).

Each part runs pytest with ``MEDULLA_SUITE_RESULTS`` naming a directory. Then
``tests/conftest.py`` registers ``Recorder``, which prints every failure when it happens
and keeps three files:

* ``collected.json``: every collected test, and the tests this part selected
* ``verdicts.jsonl``: one line for each start and each verdict, written at once
* ``finished.json``: the exit status; it is absent when the part was cut off

``suite_results.py part DIR`` names a part that was cut off. ``suite_results.py join
DIR --parts N`` reads ``DIR/part-1`` to ``DIR/part-N`` and fails unless the parts
together hold one verdict for each collected test and no test failed. Only the standard
library is used.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from collections import Counter
from pathlib import Path

ENVIRONMENT = "MEDULLA_SUITE_RESULTS"
COLLECTED = "collected.json"
VERDICTS = "verdicts.jsonl"
FINISHED = "finished.json"
BAD = ("failed", "error")
SHOWN = 20
LINE_LIMIT = 400
TEXT_LIMIT = 12_000
LOG_SECTION = "server output"
LOG_TAIL = 40
LOG_MARKS = ("panicked", "ERROR")


def _ends(text: str) -> str:
    """The first and the last line that hold something, in one line."""

    lines = [line.strip() for line in text.splitlines() if line.strip()]
    return " ... ".join(dict.fromkeys(lines[:1] + lines[-1:]))[:LINE_LIMIT]


def reason(report) -> str:
    """Where and why a report is not a pass, in one line."""

    longrepr = report.longrepr
    if isinstance(longrepr, tuple):
        return _ends(str(longrepr[2]))
    crash = getattr(longrepr, "reprcrash", None)
    if crash is None:
        return _ends(str(longrepr or ""))
    return f"{Path(crash.path).name}:{crash.lineno}: {_ends(crash.message)}"


def verdict(report) -> str | None:
    """The verdict one phase of a test gives, or None when it gives none."""

    if report.failed:
        return "error" if report.when in ("setup", "teardown") else "failed"
    if report.skipped:
        return "xfailed" if hasattr(report, "wasxfail") else "skipped"
    return "passed" if report.when == "call" else None


def server_output(root: Path, since: float) -> str:
    """What the servers under `root` wrote, of those that wrote after `since`.

    Each log: the lines of a panic or an error, each with the next two, then the tail.
    """

    told = []
    for log in sorted(root.rglob("*.log")):
        try:
            if log.stat().st_mtime < since:
                continue
            lines = log.read_text("utf-8", "replace").splitlines()
        except OSError:
            continue
        end = max(0, len(lines) - LOG_TAIL)
        marked = {
            near
            for at, line in enumerate(lines[:end])
            if any(mark in line for mark in LOG_MARKS)
            for near in range(at, min(at + 3, end))
        }
        body = "\n".join([*(lines[at] for at in sorted(marked)), *lines[end:]])
        told.append(f"{log.relative_to(root)}:\n{body[-TEXT_LIMIT:]}")
    return "\n".join(told)


class Recorder:
    """The pytest plugin of one part. Under xdist the workers collect and the
    controller receives the reports, so each of the two writes its own files."""

    def __init__(self, config, directory: Path, shard: str) -> None:
        self._config = config
        self._directory = directory
        self._shard = shard
        self._collected: dict[str, bool] = {}
        directory.mkdir(parents=True, exist_ok=True)

    def _is_worker(self) -> bool:
        return hasattr(self._config, "workerinput")

    def collected(self, items) -> None:
        """Keep the whole collection; True: for a build without a feature."""

        self._collected = {
            item.nodeid: any(
                not mark.kwargs.get("present", True)
                for mark in item.iter_markers("engine_feature")
            )
            for item in items
        }

    def selected(self, items) -> None:
        """Write the collection and what this part runs of it, once for all workers."""

        if getattr(self._config, "workerinput", {}).get("workerid", "gw0") != "gw0":
            return
        needs_feature = [
            item.nodeid
            for item in items
            if any(
                mark.kwargs.get("present", True)
                for mark in item.iter_markers("engine_feature")
            )
        ]
        told = {
            "shard": self._shard,
            "collected": self._collected,
            "selected": [item.nodeid for item in items],
            "needs_feature": needs_feature,
        }
        (self._directory / COLLECTED).write_text(json.dumps(told))

    def _write(self, record: dict) -> None:
        with open(self._directory / VERDICTS, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(record) + "\n")

    def _show(self, outcome: str, nodeid: str, why: str) -> None:
        reporter = self._config.pluginmanager.get_plugin("terminalreporter")
        if reporter is not None:
            reporter.ensure_newline()
            reporter.write(f"{outcome.upper()} {nodeid} - {why}\n", flush=True)

    def _record(self, outcome: str, report, seconds: float) -> None:
        record = {"nodeid": report.nodeid, "outcome": outcome, "seconds": seconds}
        if outcome != "passed":
            record["reason"] = reason(report)
        if outcome in BAD:
            record["text"] = str(report.longrepr)[-TEXT_LIMIT:]
            kept = dict(getattr(report, "sections", ()))
            if LOG_SECTION in kept:
                record["server"] = kept[LOG_SECTION]
            self._show(outcome, report.nodeid, record["reason"])
        self._write(record)

    def pytest_runtest_logstart(self, nodeid) -> None:
        if not self._is_worker():
            self._write({"nodeid": nodeid, "outcome": "started"})

    def pytest_runtest_logreport(self, report) -> None:
        outcome = verdict(report)
        if outcome is not None and not self._is_worker():
            self._record(outcome, report, round(report.duration, 3))

    def pytest_collectreport(self, report) -> None:
        if report.failed and not self._is_worker():
            self._record("error", report, 0.0)

    def pytest_sessionfinish(self, exitstatus) -> None:
        if not self._is_worker():
            told = {"exitstatus": int(exitstatus)}
            (self._directory / FINISHED).write_text(json.dumps(told))


class Part:
    """What one part left in its directory."""

    def __init__(self, directory: Path) -> None:
        self.name = directory.name
        told = self._load(directory / COLLECTED)
        self.started = told is not None
        told = told or {}
        self.shard: str = told.get("shard", "")
        self.collected: dict[str, bool] = told.get("collected", {})
        self.selected: list[str] = told.get("selected", [])
        self.needs_feature: list[str] = told.get("needs_feature", [])
        finished = self._load(directory / FINISHED)
        self.exitstatus = None if finished is None else finished["exitstatus"]
        self.verdicts: dict[str, dict] = {}
        self.running: list[str] = []
        self._read_verdicts(directory / VERDICTS)

    @staticmethod
    def _load(path: Path) -> dict | None:
        try:
            return json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return None

    def _read_verdicts(self, path: Path) -> None:
        if not path.is_file():
            return
        began: dict[str, None] = {}
        for line in path.read_text(encoding="utf-8").splitlines():
            try:
                record = json.loads(line)
            except json.JSONDecodeError:
                continue  # the last line of a part that was killed while writing
            nodeid = record["nodeid"]
            if record["outcome"] == "started":
                began[nodeid] = None
            elif self.verdicts.get(nodeid, {}).get("outcome") not in BAD:
                # One test has up to three phases: a failed one decides.
                self.verdicts[nodeid] = record
        self.running = [nodeid for nodeid in began if nodeid not in self.verdicts]

    def failures(self) -> list[dict]:
        return [told for told in self.verdicts.values() if told["outcome"] in BAD]

    def problem(self) -> str | None:
        """Why this part is no complete run, or None."""

        if not self.started:
            return f"{self.name} left no result: it did not get as far as its tests"
        if self.exitstatus is None:
            running = ", ".join(self.running[:SHOWN]) or "none"
            return (
                f"{self.name} was cut off after {len(self.verdicts)} of "
                f"{len(self.selected)} tests; running at that time: {running}"
            )
        if self.exitstatus != 0 and not self.failures():
            return f"{self.name} ended with pytest exit status {self.exitstatus}"
        return None


def _some(nodeids) -> str:
    nodeids = sorted(nodeids)
    more = f" and {len(nodeids) - SHOWN} more" if len(nodeids) > SHOWN else ""
    return ", ".join(nodeids[:SHOWN]) + more


def coverage_problems(parts: list[Part]) -> list[str]:
    """Where the parts together are not one verdict for each collected test."""

    started = [part for part in parts if part.started]
    if not started:
        return []
    problems = []
    for index, part in enumerate(parts, 1):
        if part.started and part.shard != f"{index}/{len(parts)}":
            problems.append(f"{part.name} ran shard {part.shard!r}")
    collected = started[0].collected
    for part in started[1:]:
        if part.collected != collected:
            odd = set(collected.items()) ^ set(part.collected.items())
            problems.append(
                f"{part.name} collected other tests than {started[0].name}: "
                + _some({nodeid for nodeid, _ in odd})
            )
    chosen = Counter(nodeid for part in started for nodeid in part.selected)
    twice = [nodeid for nodeid, count in chosen.items() if count > 1]
    if twice:
        problems.append(f"more than one part holds {_some(twice)}")
    if len(started) == len(parts):
        # Only a test for a build without a feature may be in no part: the tested
        # server has all features of the suite.
        lost = [n for n, absent in collected.items() if n not in chosen and not absent]
        if lost:
            problems.append(f"no part holds {_some(lost)}")
    for part in started:
        silent = [n for n in part.selected if n not in part.verdicts]
        if silent and part.exitstatus is not None:
            problems.append(f"{part.name} gave no verdict for {_some(silent)}")
        idle = [
            n
            for n in part.needs_feature
            if part.verdicts.get(n, {}).get("outcome") == "skipped"
        ]
        if idle:
            problems.append(
                f"{part.name} has the server with the feature and skipped {_some(idle)}"
            )
    return problems


def _error(title: str, text: str) -> None:
    print(f"::error title={title}::{text}", flush=True)


def check_part(directory: Path) -> int:
    """Say in the part's own log that it was cut off."""

    problem = Part(directory).problem()
    if problem is None:
        return 0
    _error("Python suite incomplete", f"SUITE_INCOMPLETE: {problem}")
    return 1


def _report(parts: list[Part], failures: list[dict], problems: list[str]) -> list[str]:
    lines = []
    for part in parts:
        counts = Counter(told["outcome"] for told in part.verdicts.values())
        told = ", ".join(f"{count} {name}" for name, count in sorted(counts.items()))
        seconds = sum(told.get("seconds", 0) for told in part.verdicts.values())
        lines.append(f"{part.name}: {told or 'no verdict'} ({seconds:.0f} s of tests)")
    featured = [
        f"{nodeid}: {part.verdicts.get(nodeid, {}).get('outcome', 'no verdict')}"
        for part in parts
        for nodeid in part.needs_feature
    ]
    absent = {n for part in parts for n, without in part.collected.items() if without}
    for title, entries in (
        ("Tests that need an optional feature of the server", sorted(featured)),
        ("Left out: tests for a server without that feature", sorted(absent)),
        ("Incomplete", problems),
        (
            "Failures",
            [
                f"{told['outcome'].upper()} {told['nodeid']} - {told['reason']}"
                for told in sorted(failures, key=lambda told: told["nodeid"])
            ],
        ),
    ):
        lines.append(f"{title}: {len(entries)}")
        lines.extend(f"  {entry}" for entry in entries)
    return lines


def join(directory: Path, count: int) -> int:
    """One verdict over all parts: 0 only for a complete run without a failure."""

    parts = [Part(directory / f"part-{index}") for index in range(1, count + 1)]
    problems = [told for told in (part.problem() for part in parts) if told]
    problems += coverage_problems(parts)
    failures = [told for part in parts for told in part.failures()]
    lines = _report(parts, failures, problems)
    print("\n".join(lines))
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write("```\n" + "\n".join(lines)[:900_000] + "\n```\n")
    for problem in problems:
        _error("Python suite incomplete", f"SUITE_INCOMPLETE: {problem}")
    if failures:
        _error("Python suite failed", f"{len(failures)} tests failed, listed above")
    return 1 if problems or failures else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("part", "join"):
        command = commands.add_parser(name)
        command.add_argument("directory", type=Path)
        if name == "join":
            command.add_argument("--parts", type=int, required=True)
    args = parser.parse_args(argv)
    if args.command == "part":
        return check_part(args.directory)
    return join(args.directory, args.parts)


if __name__ == "__main__":
    sys.exit(main())
