#!/usr/bin/env python3
"""MEDULLA-CONTRACT-R083: the one entry point of the validation cycle.

    scripts/validate.py full      run everything, record it, archive nextest
    scripts/validate.py affected  run only what the change can reach
    scripts/validate.py targeted  rerun only the last recorded failures

Why one entry point: the ~3 h validation cycle is spent rediscovering what is
already known. Every mode reads and writes one results store,
``.validate/last-results.json`` (gitignored), keyed by the tree SHA of the run
(``git rev-parse HEAD``, suffixed ``-dirty`` while the worktree is dirty), so:

* ``targeted`` reruns only the failures of the last recorded run -- nextest
  tests by test id, pytest tests by node id -- and exits green only when all
  of them pass. It then prints the command of the one full run.
* ``affected`` maps the diff against the base ref of ``scripts/gate_base_ref.sh``
  to a nextest/clippy ``-p`` package set (changed crates closed under reverse
  dependencies from ``cargo metadata``) and a pytest node set (the recorded
  test-to-engine-method/crate map plus every changed test file). A change it
  cannot map -- ``Cargo.lock``, a build script, the toolchain, a workflow,
  ``tests/conftest.py``, a map stale against the tree, or anything else it
  does not know -- selects full. It never under-selects.
* ``full`` runs both suites, records their junit results, the pytest durations
  and fixture costs, the test-to-method map, and archives the nextest test
  build once per tree SHA (``cargo nextest archive``) so every later rerun and
  shard reuses it instead of rebuilding.

The store is a cache, never a gate: no mode consults it to skip work it must
do. The selection functions are pure (fixture metadata in, sets out) so the
planning is tested without cargo; only the runners shell out.

Environment the runners honour (set by the caller, never here):

* ``MEDULLA_TEST_BINARY`` -- the prebuilt server binary the pytest session
  fixture uses (the fixture Cargo-builds one when it is unset).
* ``CARGO_BUILD_JOBS`` -- the job count of every cargo step (the memory rule
  of ``scripts/cargo_jobs.sh`` sizes it on the host).

Bound tests: ``tests/test_validate_entry.py``,
``tests/test_validate_targeted.py``, ``tests/test_validate_affected.py``,
``tests/test_pytest_cycle.py``, ``tests/test_nextest_archive.py``.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET
from pathlib import Path

STORE_DIR = ".validate"
STORE_NAME = "last-results.json"
FULL_COMMAND = "scripts/validate.py full"
TARGETED_COMMAND = "scripts/validate.py targeted"
STORE_SCHEMA = 1

#: The marker file a shard's capture directory carries once the merge fetched
#: this lane run's captures into it: its content is the run id. Captures that
#: are not provably this run's are dropped and re-fetched — a 3-way apply
#: refuses a new-file hunk whose destination already holds another run's
#: bytes, and merging another run's junit would key this verdict's records
#: to the wrong run.
RUN_MARKER = "run-id"

#: The kernel lets one argv element carry at most MAX_ARG_STRLEN (128 KiB on
#: Linux) and the lane runner takes every ``--step`` as one element, so the
#: shard seed (the recorded durations, thousands of tests deep on a mature
#: store) cannot always ride the pytest step inline: above the inline limit it
#: is split into chunks, each its own step, appended into the host's durations
#: file before the pytest step reads it.
SEED_INLINE_LIMIT = 100_000
SEED_CHUNK_BYTES = 100_000
SEED_ARG_LIMIT = 128 * 1024

#: Exact paths that can never be mapped to a selection: they select full.
UNMAPPABLE_EXACT = frozenset({"Cargo.lock", "rust-toolchain.toml"})


# --------------------------------------------------------------------------
# tree identity and the results store
# --------------------------------------------------------------------------


def git_tree_sha(root: Path) -> str:
    """The tree SHA the store keys a run by: HEAD, suffixed while dirty."""

    def git(*args: str) -> str:
        return subprocess.run(
            ["git", *args], cwd=root, capture_output=True, text=True, check=True
        ).stdout.strip()

    sha = git("rev-parse", "HEAD")
    dirty = bool(git("status", "--porcelain"))
    return f"{sha}-dirty" if dirty else sha


def store_path(root: Path) -> Path:
    return root / STORE_DIR / STORE_NAME


def load_store(root: Path) -> dict:
    """The whole store; an absent or unreadable file is an empty store."""

    path = store_path(root)
    if not path.is_file():
        return {}
    try:
        data = json.loads(path.read_text())
    except (json.JSONDecodeError, OSError):
        return {}
    return data if isinstance(data, dict) else {}


def save_store(root: Path, store: dict) -> None:
    """Write the store atomically: a temporary file, then a rename.

    A concurrent reader sees the whole old or the whole new store, never a
    half-written entry (R083.1 failure mode).
    """

    path = store_path(root)
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=str(path.parent), suffix=".tmp")
    try:
        with os.fdopen(fd, "w") as handle:
            json.dump(store, handle, indent=1, sort_keys=True)
            handle.write("\n")
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


def latest_entry(store: dict) -> tuple[str, dict] | None:
    """The most recently updated store entry, as (key, entry) or None."""

    if not store:
        return None
    key = max(store, key=lambda k: str(store[k].get("updated", "")))
    return key, store[key]


# --------------------------------------------------------------------------
# targeted: rerun only the recorded failures (R083.2)
# --------------------------------------------------------------------------


def plan_targeted(entry: dict) -> dict:
    """The rerun plan of one recorded run: failed nextest names and node ids."""

    nextest_names = [
        record.get("name") or record["id"]
        for record in entry.get("nextest", {}).get("tests", [])
        if record.get("status") == "failed"
    ]
    pytest_nodeids = [
        record["nodeid"]
        for record in entry.get("pytest", {}).get("tests", [])
        if record.get("status") in ("failed", "error")
    ]
    return {"nextest_names": nextest_names, "pytest_nodeids": pytest_nodeids}


#: The regex metacharacters a nextest name filter must escape (R083.2).
_FILTER_ESCAPES = re.compile(r"[\\^$.|?*+(){}\[\]]")


def nextest_filter_expr(names: list[str]) -> str:
    """One filterset expression matching exactly the given nextest test names.

    Every name is regex-escaped and anchored, so a name that is also a regex
    metacharacter sequence matches itself and nothing else. The caller never
    passes an empty list: an empty expression would match every test.
    """

    alts = "|".join(
        "^" + _FILTER_ESCAPES.sub(lambda m: "\\" + m.group(0), name) + "$"
        for name in names
    )
    return f"test(/({alts})/)"


# --------------------------------------------------------------------------
# affected: selection from the diff (R083.3)
# --------------------------------------------------------------------------


def classify_change(path: str) -> str:
    """One category per changed path; anything unknown is ``unmappable``.

    Categories: ``rust`` (a path inside a package's source universe), ``test``
    (a pytest test file), ``unmappable`` (everything the selector cannot map
    to a crate or a test file: lock files, build scripts, the toolchain, the
    workflows, the conftest, client and script sources, docs, specs ...).
    An unmappable change selects full, never a subset.
    """

    if path in UNMAPPABLE_EXACT:
        return "unmappable"
    if path.startswith(".github/") or path.startswith(".gitignore"):
        return "unmappable"
    if path.endswith("build.rs") or path.startswith("build/"):
        return "unmappable"
    if path.startswith("tests/"):
        if path == "tests/conftest.py":
            return "unmappable"
        name = Path(path).name
        if name.startswith("test_") and name.endswith(".py"):
            return "test"
        return "unmappable"
    if path.startswith("crates/") or path.startswith("src/") or path == "Cargo.toml":
        return "rust"
    return "unmappable"


def _package_dirs(metadata: dict) -> list[tuple[str, Path]]:
    """(package name, package directory) for every workspace package."""

    return [
        (package["name"], Path(package["manifest_path"]).parent)
        for package in metadata.get("packages", [])
    ]


def _workspace_root(metadata: dict) -> Path:
    return Path(metadata.get("workspace_root", "."))


def crates_for_paths(paths: list[str], metadata: dict) -> set[str]:
    """The workspace packages whose source universe owns the given paths.

    Pure over fixture metadata: every package directory is made relative to
    the metadata's ``workspace_root``, and a path belongs to the package
    whose relative directory is a prefix of it. The root package (its
    directory is the workspace root) owns exactly what no other package
    owns -- the root manifest and the root ``src/``.
    """

    root_dir = _workspace_root(metadata)
    packages = _package_dirs(metadata)
    root_package = None
    rel_dirs: list[tuple[str, str]] = []
    for name, directory in packages:
        try:
            rel = directory.relative_to(root_dir).as_posix()
        except ValueError:
            rel = directory.as_posix()
        if rel == ".":
            root_package = name
            continue
        rel_dirs.append((name, rel))
    owners: set[str] = set()
    for path in paths:
        norm = path.lstrip("./")
        matched = False
        for name, rel in rel_dirs:
            if norm == rel or norm.startswith(rel + "/"):
                owners.add(name)
                matched = True
                break
        if not matched and root_package is not None:
            owners.add(root_package)
    return owners


def _reverse_edges(metadata: dict) -> dict[str, set[str]]:
    """package -> the packages that depend on it (every dep kind)."""

    by_id = {
        package["package_id"]: package["name"]
        for package in metadata.get("packages", [])
    }
    edges: dict[str, set[str]] = {}
    for package in metadata.get("packages", []):
        for dep in package.get("deps", []):
            target = by_id.get(dep.get("pkg"))
            if target is None:
                continue
            # dev and build deps still run or compile the package's tests;
            # every edge counts, so the closure never under-selects.
            edges.setdefault(target, set()).add(package["name"])
    return edges


def reverse_dependencies(seeds: set[str], metadata: dict) -> set[str]:
    """The seeds closed under reverse dependencies (transitive)."""

    edges = _reverse_edges(metadata)
    seen = set(seeds)
    frontier = list(seeds)
    while frontier:
        current = frontier.pop()
        for dependent in edges.get(current, ()):
            if dependent not in seen:
                seen.add(dependent)
                frontier.append(dependent)
    return seen


def plan_affected(
    changed_paths: list[str],
    metadata: dict,
    map_entry: dict | None,
    tree_sha: str,
) -> dict:
    """The affected plan of a change set: full, or the selected sets.

    ``map_entry`` is the recorded test-to-method map (``None`` when the tree
    has none). A test-only change selects its changed test files and needs no
    map. A Rust change needs the map: it is trusted only when its recorded
    SHA equals the tree SHA, else the plan is full. Within a fresh map, a
    test is selected when one of its methods is served by a package of the
    change closure, or when the method is unattributed (served by nothing
    known): the selection is a superset of what the change can reach, never
    a subset.
    """

    unmappable = [p for p in changed_paths if classify_change(p) == "unmappable"]
    if unmappable:
        return {"mode": "full", "reasons": unmappable}

    rust_paths = [p for p in changed_paths if classify_change(p) == "rust"]
    test_paths = [p for p in changed_paths if classify_change(p) == "test"]

    packages: list[str] = []
    if rust_paths:
        seeds = crates_for_paths(rust_paths, metadata)
        if not seeds:
            return {
                "mode": "full",
                "reasons": ["rust change owned by no workspace package"],
            }
        packages = sorted(reverse_dependencies(seeds, metadata))
        if map_entry is None or map_entry.get("tree_sha") != tree_sha:
            return {
                "mode": "full",
                "reasons": ["method map stale or absent for this tree"],
            }

    selected = sorted(set(test_paths))
    if rust_paths and map_entry is not None:
        methods = map_entry.get("tests", {})
        crates = map_entry.get("method_crates", {})
        package_set = set(packages)
        for nodeid, used in sorted(methods.items()):
            for method in used:
                serving = crates.get(method)
                if serving is None:
                    selected.append(nodeid)  # unattributed: reach it always
                    break
                serving_set = set(serving) if isinstance(serving, list) else {serving}
                if serving_set & package_set:
                    selected.append(nodeid)
                    break
    return {
        "mode": "affected",
        "packages": packages,
        "pytest_args": sorted(set(selected)),
    }


# --------------------------------------------------------------------------
# pytest speed: sharding and worker sizing (R083.4)
# --------------------------------------------------------------------------


def shard_refuses(index: int, total: int) -> bool:
    """True when ``--shard index/total`` is out of range."""

    return total < 1 or index < 1 or index > total


def shard_plan(
    durations: dict[str, float],
    index: int,
    total: int,
    fallback_nodes: list[str] | None = None,
) -> list[str]:
    """The node ids of shard ``index`` of ``total``, deterministic.

    Longest-processing-time over the recorded per-test durations (ties broken
    by node id, so the plan is stable across runs and hosts), each test going
    to the shard with the smallest recorded load. A test the durations do not
    name costs zero and still lands in the shard with the smallest load, so a
    partial seed -- the slowest tests of an earlier run -- never drops a test:
    every node of ``fallback_nodes`` (the collected node ids) lands in exactly
    one shard. With no durations at all the plan is a stable split of the
    sorted ``fallback_nodes``.
    """

    if shard_refuses(index, total):
        raise ValueError(f"SHARD_OUT_OF_RANGE: {index}/{total}")
    items = dict(durations)
    for nodeid in fallback_nodes or ():
        items.setdefault(nodeid, 0.0)
    ordered = sorted(items.items(), key=lambda kv: (-kv[1], kv[0]))
    loads = [0.0] * total
    shards: list[list[str]] = [[] for _ in range(total)]
    for nodeid, seconds in ordered:
        least = min(range(total), key=lambda i: (loads[i], shards[i]))
        shards[least].append(nodeid)
        loads[least] += seconds
    return sorted(shards[index - 1])


def xdist_workers(
    ram_gib: float,
    cpus: int,
    per_worker_gib: float = 3.0,
    reserve_gib: float = 3.0,
) -> int:
    """The xdist worker count that fits the machine memory.

    The same shape as ``scripts/cargo_jobs.sh``: workers = max(1, min(cpus,
    floor((ram - reserve) / per_worker))). Each pytest worker owns a session
    engine and a test process, so the per-worker estimate is deliberately
    generous; the memory rule of R074.6 sizes cargo jobs the same way.
    """

    if ram_gib <= 0 or cpus <= 0 or per_worker_gib <= 0:
        raise ValueError("xdist_workers: positive memory, cpus and per-worker cost")
    return max(1, min(cpus, int((ram_gib - reserve_gib) / per_worker_gib)))


def machine_memory_gib() -> float:
    """The smaller of the machine memory and a numeric cgroup memory.max."""

    ram_gib = 0.0
    meminfo = Path("/proc/meminfo")
    if meminfo.is_file():
        for line in meminfo.read_text().splitlines():
            if line.startswith("MemTotal:"):
                ram_gib = int(line.split()[1]) / 1048576
                break
    limit_file = Path("/sys/fs/cgroup/memory.max")
    if limit_file.is_file():
        text = limit_file.read_text().strip()
        if text.isdigit():
            limit_gib = int(text) / 1073741824
            ram_gib = min(ram_gib, limit_gib) if ram_gib else limit_gib
    return ram_gib


def machine_cpus() -> int:
    try:
        return len(os.sched_getaffinity(0))
    except AttributeError:
        return os.cpu_count() or 1


# --------------------------------------------------------------------------
# nextest archive reuse (R083.5)
# --------------------------------------------------------------------------


def archive_path_for_sha(sha: str) -> str:
    """The gitignored archive path one tree SHA's nextest build lives at."""

    return f"{STORE_DIR}/nextest-{_safe(sha)}.tar.zst"


def archive_is_reusable(root: Path, sha: str) -> bool:
    """True when the archive of ``sha`` exists and is a non-empty file."""

    path = root / archive_path_for_sha(sha)
    return path.is_file() and path.stat().st_size > 0


# --------------------------------------------------------------------------
# junit parsing (shared by nextest and pytest)
# --------------------------------------------------------------------------


def _junit_nodeid(classname: str, name: str) -> str:
    """The pytest nodeid a junit ``classname`` names.

    pytest writes the junit ``classname`` as a dotted module path (and only
    some versions write a ``file`` attribute); the nodeid pytest selects by
    uses the file path, so ``tests.test_x`` becomes ``tests/test_x.py`` and
    a trailing class segment becomes ``::Class``. A classname without a dot
    is not a module path and is kept as it stands.
    """

    parts = classname.split(".")
    if len(parts) < 2:
        return f"{classname}::{name}" if name else classname
    file_parts: list[str] = []
    classes: list[str] = []
    for part in parts:
        if part[:1].isupper():
            classes.append(part)
        else:
            file_parts.append(part)
    if not file_parts:
        return f"{classname}::{name}" if name else classname
    nodeid = "/".join(file_parts) + ".py"
    if classes:
        nodeid += "::" + "::".join(classes)
    if name:
        nodeid += f"::{name}"
    return nodeid


def parse_junit(text: str) -> list[dict]:
    """One record per ``<testcase>``: name/class/file/status/duration.

    Works on the junit XML both runners emit (nextest writes it from
    ``.config/nextest.toml``, pytest from ``--junitxml``). A testcase with a
    ``failure`` child is failed, an ``error`` child is error, a ``skipped``
    child is skipped, anything else passed; the ``time`` attribute is the
    duration in seconds.
    """

    root = ET.fromstring(text)
    records = []
    for testcase in root.iter("testcase"):
        name = testcase.get("name", "")
        classname = testcase.get("classname", "")
        file_attr = testcase.get("file", "")
        status = "passed"
        for child in testcase:
            if child.tag == "error":
                status = "error"
                break
            if child.tag == "failure":
                status = "failed"
                break
            if child.tag == "skipped":
                status = "skipped"
                break
        duration = None
        raw = testcase.get("time")
        if raw is not None:
            try:
                duration = float(raw)
            except ValueError:
                duration = None
        nodeid = ""
        if file_attr:
            nodeid = f"{file_attr}::{name}" if name else file_attr
        elif classname:
            nodeid = _junit_nodeid(classname, name)
        record = {
            "name": name,
            "classname": classname,
            "file": file_attr,
            "nodeid": nodeid,
            "status": status,
            "duration_s": duration,
        }
        if classname:
            record["id"] = f"{classname}::{name}" if name else classname
        records.append(record)
    return records


# --------------------------------------------------------------------------
# the method map: capture join and the method-to-crate table (R083.3)
# --------------------------------------------------------------------------


def join_method_log(lines: list[str]) -> dict[str, list[str]]:
    """nodeid -> the sorted engine methods it drove, from one method log.

    Each log line is one served method as the client send seam recorded it
    (``{"nodeid": ..., "method": ...}`` per line, one file per xdist worker).
    """

    joined: dict[str, set[str]] = {}
    for line in lines:
        line = line.strip()
        if not line:
            continue
        try:
            entry = json.loads(line)
        except json.JSONDecodeError:
            continue
        nodeid = entry.get("nodeid")
        method = entry.get("method")
        if not nodeid or not method:
            continue
        joined.setdefault(nodeid, set()).add(method)
    return {nodeid: sorted(methods) for nodeid, methods in joined.items()}


_METHOD_TOKEN = re.compile(r"\bMethod::(\w+)")
_HANDLER_PATH = re.compile(r"\b(medulla_[a-z0-9_]+|super)::[a-z0-9_]+")


def method_crate_table(
    root: Path, metadata: dict | None = None
) -> dict[str, list[str]]:
    """method -> the crate that serves it, when two scans agree.

    The dispatch router's match arms (the arm body between ``=>`` and the
    next arm names the handler module) give one candidate per method, and a
    reference scan of every package's sources (a package that mentions
    ``Method::X`` can serve X) confirms it. A method the router does not
    resolve, or resolves to a crate the reference scan does not list, is
    unattributed (absent from the table), and the affected selector treats an
    unattributed method as served by every crate. That is the
    never-under-select direction: a wrong or missing attribution over-selects,
    it never drops a test a change can reach.
    """

    if metadata is None:
        metadata = cargo_metadata(root)
    router_dir = (
        root / "crates" / "medulla-server-router" / "src" / "dispatch" / "router"
    )
    arms: dict[str, str | None] = {}
    if router_dir.is_dir():
        for source in sorted(router_dir.glob("*.rs")):
            _scan_router_arms(source, arms)

    references: dict[str, set[str]] = {}
    for _, directory in _package_dirs(metadata):
        src = directory / "src"
        if not src.is_dir():
            continue
        for source in sorted(src.rglob("*.rs")):
            try:
                text = source.read_text(errors="replace")
            except OSError:
                continue
            for match in _METHOD_TOKEN.finditer(text):
                references.setdefault(match.group(1), set()).add(directory.name)

    table: dict[str, list[str]] = {}
    for method, arm in arms.items():
        if arm is not None and arm in references.get(method, set()):
            table[method] = [arm]
    return table


def _scan_router_arms(source: Path, out: dict[str, str | None]) -> None:
    """Record one candidate handler crate per ``Method::`` arm of one file."""

    lines = source.read_text(errors="replace").splitlines()
    for i, line in enumerate(lines):
        for match in _METHOD_TOKEN.finditer(line):
            name = match.group(1)
            if name in out:
                continue
            out[name] = _arm_handler(lines, i)


def _arm_handler(lines: list[str], start: int, window: int = 80) -> str | None:
    """The first handler crate path in the arm body that begins at ``start``."""

    body = start
    arrow = lines[start].find("=>")
    if arrow == -1:
        for j in range(start + 1, min(start + window, len(lines))):
            arrow = lines[j].find("=>")
            if arrow != -1:
                body = j
                break
    limit = min(body + window, len(lines))
    for j in range(body, limit):
        match = _HANDLER_PATH.search(lines[j])
        if match:
            crate = match.group(1)
            if crate == "super":
                return "medulla-server-router"
            return crate.replace("_", "-")
        if j > body and _METHOD_TOKEN.search(lines[j]):
            return None  # the next arm began: this body names no handler crate
    return None


# --------------------------------------------------------------------------
# sharded full: one tree spread over the lane runner's hosts (R083.4)
# --------------------------------------------------------------------------

#: The default nextest archive flags: the workspace with every feature, the
#: shape the certified full run uses. The operator may override them.
DEFAULT_NEXTEST_ARCHIVE_FLAGS = ("--workspace", "--all-features")

_SHARD_SEED_PHASES = re.compile(r"([\d.]+)s\s+(?:call|setup|teardown)\s+(\S+)")


def load_durations_seed(path: Path) -> dict[str, float]:
    """The recorded durations a sharded run seeds its plan with.

    A JSON map of node id to seconds, or the text of a pytest ``--durations``
    block (``60.54s call tests/x.py::test_y``): every phase a node id names
    sums into its cost. An unreadable or unparseable file is an empty seed.
    """

    try:
        text = path.read_text()
    except OSError:
        return {}
    try:
        loaded = json.loads(text)
    except json.JSONDecodeError:
        loaded = None
    if isinstance(loaded, dict):
        seed: dict[str, float] = {}
        for nodeid, seconds in loaded.items():
            try:
                seed[str(nodeid)] = float(seconds)
            except (TypeError, ValueError):
                continue
        return seed
    seed = {}
    for match in _SHARD_SEED_PHASES.finditer(text):
        nodeid = match.group(2)
        try:
            seconds = float(match.group(1))
        except ValueError:
            continue
        seed[nodeid] = seed.get(nodeid, 0.0) + seconds
    return seed


def _seed_step(capture: str, chunk: str, first: bool) -> str:
    """One argv-safe step appending a seed chunk into the host's durations file."""

    head = f"mkdir -p {capture} && " if first else ""
    redirect = ">" if first else ">>"
    return (
        f"{head}printf '%s' {shlex.quote(chunk)} "
        f"{redirect} {capture}/shard-durations.json"
    )


def _seed_steps(capture: str, payload: str) -> list[str]:
    """The seed payload split into steps, each one argv element wide.

    A mature store's durations overflow one argv element (the kernel's
    MAX_ARG_STRLEN, 128 KiB), so the payload rides the shard steps as
    chunks appended in order: the first chunk creates the capture
    directory and truncates the file, the rest append. Each chunk shrinks
    until its whole step fits an argv element with margin, so a payload
    full of shell-quoting-expanding characters still lands.
    """

    steps: list[str] = []
    offset = 0
    part = 0
    while offset < len(payload):
        size = SEED_CHUNK_BYTES
        while True:
            chunk = payload[offset : offset + size]
            step = _seed_step(capture, chunk, part == 0)
            if len(step.encode()) <= SEED_ARG_LIMIT - 2048 or size == 1:
                break
            size //= 2
        steps.append(f"seed-{part}={step}")
        offset += len(chunk)
        part += 1
    return steps


def shard_step_plan(
    tree_sha: str,
    index: int,
    total: int,
    *,
    gate: list[str],
    setup: list[str],
    pytest_prep: list[str],
    pytest_bin: str,
    pytest_path: str,
    pytest_extra: list[str],
    workers: int | None,
    packages: list[str],
    archive_flags: list[str],
    test_threads: int,
    seed: dict[str, float] | None,
    skip_nextest: bool,
    skip_pytest: bool,
) -> list[str]:
    """The ``label=command`` steps one shard's host runs, in order.

    The first shard also runs the operator's gate steps; every shard runs the
    operator's setup steps. The nextest step archives the test build once per
    tree SHA (the archive lives in the lane directory, which survives the run
    tree being replaced) and runs only this shard's partition from it. The
    pytest step runs only this shard's tests (``MEDULLA_TEST_SHARD``) with
    the recorded durations as its plan seed -- inline while the payload
    fits one argv element, chunked into ``seed-N`` steps before it when a
    mature store's durations do not. Every result lands under the
    shard's capture directory inside ``.validate/`` so the run's return patch
    carries it home; the merge turns them into one verdict.
    """

    capture = f"{STORE_DIR}/capture-{_safe(tree_sha)}/shard-{index}-of-{total}"
    steps: list[str] = []
    if index == 1:
        steps.extend(gate)
    steps.extend(setup)
    if not skip_nextest:
        archive = f"../../nextest-{_safe(tree_sha)}.tar.zst"
        # The part name keeps the .tar.zst extension: nextest detects the
        # archive format from the file name, and a bare .part is refused.
        part = f"../../nextest-{_safe(tree_sha)}.part{index}.tar.zst"
        flags = "".join(f" {flag}" for flag in archive_flags)
        scope = "".join(f" -p {package}" for package in packages)
        steps.append(
            "nextest="
            + " && ".join(
                [
                    f'[ -s "{archive}" ] '
                    f'|| {{ cargo nextest archive --archive-file "{part}"'
                    f'{flags}{scope} && mv "{part}" "{archive}"; }}',
                    f"mkdir -p {capture}",
                    # The junit move keeps the run's exit code: a failed run
                    # still gets its (partial) junit home, and the step's
                    # verdict stays the run's own.
                    f'{{ cargo nextest run --archive-file "{archive}" '
                    f"--partition {index}/{total} --no-tests=error "
                    f"--test-threads={test_threads}"
                    f"; rc=$?; "
                    f"[ ! -f junit.xml ] || mv junit.xml {capture}/nextest-junit.xml; "
                    f"exit $rc; }}",
                ]
            )
        )
    if not skip_pytest:
        segments = [f"mkdir -p {capture}"]
        if seed is not None:
            payload = json.dumps(seed, sort_keys=True)
            if len(payload.encode()) <= SEED_INLINE_LIMIT:
                segments.append(
                    f"printf '%s' {shlex.quote(payload)} "
                    f"> {capture}/shard-durations.json"
                )
            else:
                # The payload is too deep to ride the pytest step: each
                # chunk is its own step, appended in order before the
                # pytest step reads the durations file (R083.4).
                steps.extend(_seed_steps(capture, payload))
        if pytest_prep:
            segments.append(" && ".join(pytest_prep))
        command = [
            pytest_bin,
            "-m",
            "pytest",
            *shlex.split(pytest_path),
            "-p",
            "no:cacheprovider",
        ]
        if workers and workers > 1:
            command += ["-n", str(workers)]
        command += ["--durations=100", f"--junitxml={capture}/pytest-junit.xml"]
        command += [shlex.quote(argument) for argument in pytest_extra]
        environment = (
            f"MEDULLA_TEST_SHARD={index}/{total} "
            f"MEDULLA_SHARD_DURATIONS={capture}/shard-durations.json "
            f"MEDULLA_METHOD_LOG_DIR={capture}/methods "
            f"MEDULLA_FIXTURE_COST_DIR={capture}/fixtures"
        )
        segments.append(f"{environment} " + " ".join(command))
        steps.append("pytest=" + " && ".join(segments))
    return steps


def plan_files(root: Path) -> list[Path]:
    """The recorded shard plans of the tree, newest first."""

    directory = root / STORE_DIR
    if not directory.is_dir():
        return []
    plans = list(directory.glob("shards-*.json"))
    # Newest first by the plan's own timestamp (the name's tail), never by
    # the tree SHA the name leads with: two plans of different trees sort
    # by SHA lexicographically, which is not when they were submitted.
    return sorted(
        plans,
        key=lambda path: (path.name.rpartition("-")[2], path.stat().st_mtime),
        reverse=True,
    )


def _load_json(path: Path) -> dict | None:
    try:
        loaded = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError):
        return None
    return loaded if isinstance(loaded, dict) else None


def capture_dir_for(root: Path, tree_sha: str, index: int, total: int) -> Path:
    """The returned capture directory one shard's results land in."""

    return root / f"{STORE_DIR}/capture-{_safe(tree_sha)}/shard-{index}-of-{total}"


def dirty_paths(root: Path) -> set[str]:
    """Every path git reports dirty: tracked changes plus untracked files.

    Both listings are NUL-separated, so a path with a space or a quote stays
    one record; an unreadable listing contributes nothing.
    """

    paths: set[str] = set()
    for command in (
        ["git", "diff", "--name-only", "-z", "HEAD"],
        ["git", "ls-files", "--others", "--exclude-standard", "-z"],
    ):
        result = subprocess.run(command, cwd=root, capture_output=True, text=True)
        if result.returncode == 0:
            paths.update(part for part in result.stdout.split("\0") if part)
    return paths


def restore_submitted_tree(
    root: Path, before: set[str], after: set[str]
) -> tuple[list[str], list[str]]:
    """Put everything the return patch touched outside the store back to HEAD.

    The lane runner's return patch carries every file of the submitted tree
    whose bytes changed on the host, not only the captures: a build host's
    cargo rewrote ``Cargo.lock`` and the generated workspace-hack manifest
    mid-run, and the fetch applied both. The verdict is keyed by the
    submitted tree SHA, so the worktree must stay byte-identical to it:
    everything the fetch touched outside the store goes back to HEAD. A path
    the submitted tree does not track stays on disk, out of the index, and is
    reported. The store's own paths are never touched. Returns
    ``(restored, notes)``.
    """

    store = f"{STORE_DIR}/"
    restored: list[str] = []
    notes: list[str] = []
    for path in sorted(after - before):
        if path.startswith(store):
            continue
        result = subprocess.run(
            ["git", "restore", "--source=HEAD", "--staged", "--worktree", "--", path],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if result.returncode == 0:
            restored.append(path)
            continue
        # Not in the submitted tree's HEAD: unstage it if the apply staged
        # it, and leave the file itself in place.
        subprocess.run(
            ["git", "rm", "--cached", "-q", "--", path],
            cwd=root,
            capture_output=True,
            text=True,
        )
        notes.append(
            f"the return patch touched {path}, which the submitted tree "
            "does not track; left on disk, out of the index"
        )
    return restored, notes


def merge_shard_results(
    tree_sha: str, total: int, shards: list[dict]
) -> tuple[int, dict]:
    """One verdict and one store entry from the returned shard results.

    ``shards`` carries, per shard: ``index``, the step ``results`` (each with
    ``label`` and ``exit``), the parsed pytest and nextest junit ``records``,
    the joined ``methods`` lines and the summed ``fixture_costs``, plus any
    ``problems`` the collection hit (a missing junit file, a failed fetch).
    Green (0) only when every step of every shard exited 0, every test passed
    or was skipped, no node id ran in two shards, and nothing is missing; a
    node id in two shards is refused with 2 (the split lied); anything else
    failing is 1.
    """

    problems: list[str] = []
    pytest_records: list[dict] = []
    nextest_records: list[dict] = []
    method_lines: list[str] = []
    costs: dict[str, dict] = {}
    seen_nodes: dict[str, int] = {}
    for shard in sorted(shards, key=lambda item: item.get("index", 0)):
        index = shard.get("index", 0)
        for problem in shard.get("problems", []):
            problems.append(f"shard {index}: {problem}")
        for result in shard.get("results", []):
            if result.get("exit", 0) != 0:
                step = result.get("label", "?")
                code = result.get("exit")
                problems.append(f"shard {index}: step {step} exited {code}")
        for record in shard.get("pytest_records", []):
            nodeid = record.get("nodeid") or record.get("id") or record.get("name", "")
            if nodeid in seen_nodes:
                problems.append(
                    f"shard {index}: {nodeid} also ran in shard {seen_nodes[nodeid]}"
                )
            else:
                seen_nodes[nodeid] = index
            pytest_records.append(record)
        nextest_records.extend(shard.get("nextest_records", []))
        method_lines.extend(shard.get("methods", []))
        for fixture, cost in shard.get("fixture_costs", {}).items():
            slot = costs.setdefault(fixture, {"seconds": 0.0, "count": 0})
            slot["seconds"] += cost.get("seconds", 0.0)
            slot["count"] += cost.get("count", 0)

    overlap = any("also ran in shard" in problem for problem in problems)
    verdict = 2 if overlap else (1 if problems else 0)
    failed = any(
        record.get("status") in ("failed", "error")
        for record in pytest_records + nextest_records
    )
    if failed and verdict == 0:
        verdict = 1
    methods = join_method_log(method_lines)
    entry: dict = {
        "schema": STORE_SCHEMA,
        "tree_sha": tree_sha,
        "updated": _utcnow(),
        "dirty": tree_sha.endswith("-dirty"),
        "sharded": {
            "total": total,
            "shards": [
                {
                    "index": shard.get("index"),
                    "results": shard.get("results", []),
                }
                for shard in sorted(shards, key=lambda item: item.get("index", 0))
            ],
        },
        "nextest": {
            "status": "failed"
            if any(
                record.get("status") in ("failed", "error")
                for record in nextest_records
            )
            else "passed"
            if nextest_records
            else "absent",
            "packages": [],
            "tests": nextest_records,
            "junit": None,
        },
        "pytest": {
            "status": "failed"
            if any(
                record.get("status") in ("failed", "error") for record in pytest_records
            )
            else "passed"
            if pytest_records
            else "absent",
            "tests": pytest_records,
            "workers": None,
            "wall_s": None,
            "shard": f"sharded 1..{total}",
            "junit": None,
        },
        "method_map": {
            "tree_sha": tree_sha,
            "captured": bool(methods),
            "tests": methods,
            # The crate attribution needs a cargo metadata read; a merge that
            # cannot run it leaves the methods unattributed, which the
            # affected selector treats as served by every crate (the
            # never-under-select direction).
            "method_crates": {},
        },
    }
    if costs:
        entry["pytest"]["fixture_costs"] = costs
    if pytest_records:
        entry["pytest"]["durations"] = [
            [record.get("duration_s"), record.get("nodeid")]
            for record in pytest_records
            if record.get("duration_s") is not None
        ]
    return verdict, entry


def _lane_tool(explicit: str | None) -> str:
    """The lane runner binary: the explicit path, else the environment, else PATH."""

    if explicit:
        return explicit
    from_environment = os.environ.get("MEDULLA_LANE_TOOL")
    if from_environment:
        return from_environment
    found = shutil.which("medulla-lane-run")
    if found is None:
        raise FileNotFoundError(
            "LANE_TOOL_NOT_FOUND: pass --lane-tool PATH or set MEDULLA_LANE_TOOL"
        )
    return found


def _lane_tool_json(tool: str, arguments: list[str]) -> dict | None:
    """One lane runner invocation, its stdout parsed as JSON."""

    result = subprocess.run([tool, *arguments], capture_output=True, text=True)
    if result.returncode != 0:
        return None
    try:
        loaded = json.loads(result.stdout)
    except json.JSONDecodeError:
        return None
    return loaded if isinstance(loaded, dict) else None


def _shard_problems_for_files(
    directory: Path, expect_pytest: bool, expect_nextest: bool
) -> list[str]:
    """The junit files a finished shard should have returned but did not."""

    problems = []
    if expect_pytest and not (directory / "pytest-junit.xml").is_file():
        problems.append("the pytest junit file was not returned")
    if expect_nextest and not (directory / "nextest-junit.xml").is_file():
        problems.append("the nextest junit file was not returned")
    return problems


def _shard_inputs(directory: Path, expect_pytest: bool, expect_nextest: bool) -> dict:
    """One shard's merge inputs, read from its returned capture directory."""

    inputs: dict = {
        "problems": _shard_problems_for_files(directory, expect_pytest, expect_nextest)
    }
    if expect_pytest and (directory / "pytest-junit.xml").is_file():
        inputs["pytest_records"] = parse_junit(
            (directory / "pytest-junit.xml").read_text()
        )
    if expect_nextest and (directory / "nextest-junit.xml").is_file():
        inputs["nextest_records"] = parse_junit(
            (directory / "nextest-junit.xml").read_text()
        )
    methods: list[str] = []
    methods_directory = directory / "methods"
    if methods_directory.is_dir():
        for path in sorted(methods_directory.glob("methods-*.jsonl")):
            methods.extend(path.read_text().splitlines())
    inputs["methods"] = methods
    costs: dict[str, dict] = {}
    fixtures_directory = directory / "fixtures"
    if fixtures_directory.is_dir():
        for path in sorted(fixtures_directory.glob("fixtures-*.json")):
            try:
                per_worker = json.loads(path.read_text())
            except (json.JSONDecodeError, OSError):
                continue
            for fixture, cost in per_worker.items():
                slot = costs.setdefault(fixture, {"seconds": 0.0, "count": 0})
                slot["seconds"] += cost.get("seconds", 0.0)
                slot["count"] += cost.get("count", 0)
    inputs["fixture_costs"] = costs
    return inputs


def _collect_local_coverage(
    root: Path, pytest_path: str, ran: set[str]
) -> tuple[list[str], list[str]]:
    """The coverage proof of a sharded run: local collection against the ran set.

    A module this host cannot import (a compiled kernel or dependency it did
    not build) does not fail the proof: the run's tests over such modules are
    excluded from the comparison and reported, so the proof covers every test
    the local collection reaches and says what it could not reach.
    """

    command = [
        sys.executable,
        "-m",
        "pytest",
        *shlex.split(pytest_path),
        "--collect-only",
        # -qq is the flat nodeid list on every pytest version: -q alone
        # grew a collection tree on pytest 9, whose lines carry no nodeids.
        "-qq",
        # A module this host cannot import must not interrupt the collection
        # the proof compares against.
        "--continue-on-collection-errors",
        "-p",
        "no:cacheprovider",
    ]
    result = subprocess.run(command, cwd=root, capture_output=True, text=True)
    collected = {
        line.strip()
        for line in result.stdout.splitlines()
        if "::" in line and not line.startswith(("=", "no tests ran"))
    }
    if not collected:
        lines = [line for line in result.stderr.splitlines() if line.strip()]
        errors = [line for line in lines if "rror" in line]
        tail = (errors or lines)[-1] if (errors or lines) else "unknown"
        return [f"the local collection failed: {tail.strip()}"], []
    uncollectable = {
        line.split("ERROR collecting", 1)[1].split()[0]
        for line in (result.stdout + result.stderr).splitlines()
        if "ERROR collecting" in line
    }
    problems = []
    for nodeid in sorted(collected - ran):
        problems.append(f"{nodeid} ran in no shard")
    skipped = 0
    for nodeid in sorted(ran - collected):
        file_part = nodeid.split("::", 1)[0]
        if file_part in uncollectable:
            skipped += 1
            continue
        problems.append(f"{nodeid} ran in a shard but is not collected")
    notes: list[str] = []
    if uncollectable:
        listed = ", ".join(sorted(uncollectable)[:5])
        if len(uncollectable) > 5:
            listed += ", ..."
        notes.append(
            f"{len(uncollectable)} test module(s) this host cannot import "
            f"({listed}); the {skipped} test(s) they hold ran on the shards "
            "and rest on the shard plan, not this proof"
        )
    return problems, notes


def run_sharded_full(
    root: Path,
    total: int,
    hosts: list[str],
    *,
    lane: str,
    lane_tool: str | None,
    gate: list[str],
    setup: list[str],
    pytest_prep: list[str],
    pytest_bin: str,
    pytest_path: str,
    pytest_extra: list[str],
    workers: int | None,
    packages: list[str],
    archive_flags: list[str],
    test_threads: int,
    durations_seed: str | None,
    warm: bool,
    include_uncommitted: bool,
    submit_only: bool,
    collect_only: bool,
    plan: str | None,
    poll: int,
    verify_coverage: bool,
    skip_nextest: bool,
    skip_pytest: bool,
) -> int:
    """Spread one tree's full validation over the lane runner's hosts."""

    if collect_only:
        return collect_shards(
            root,
            plan_path=Path(plan) if plan else None,
            lane_tool_path=lane_tool,
            pytest_path=pytest_path,
            verify_coverage=verify_coverage,
        )
    if total < 1:
        print("SHARDS_OUT_OF_RANGE: --shards wants a count >= 1", file=sys.stderr)
        return 2
    if not hosts:
        print("SHARDS_NEED_HOSTS: --shards wants --hosts h1,h2,...", file=sys.stderr)
        return 2
    tree_sha = git_tree_sha(root)
    if tree_sha.endswith("-dirty") and not include_uncommitted:
        print(
            "SHARDS_NEED_CLEAN_TREE: the worktree is dirty; commit it or pass "
            "--include-uncommitted so the shipped tree is what the results key",
            file=sys.stderr,
        )
        return 2
    try:
        tool = _lane_tool(lane_tool)
    except FileNotFoundError as error:
        print(str(error), file=sys.stderr)
        return 2
    store = load_store(root)
    seed: dict[str, float] | None = None
    seed_source = "none"
    same_tree = store.get(tree_sha)
    if isinstance(same_tree, dict) and _recorded_durations(same_tree):
        seed = _recorded_durations(same_tree)
        seed_source = f"the recorded durations of {tree_sha}"
    elif durations_seed:
        seed = load_durations_seed(Path(durations_seed))
        seed_source = f"the seed file {durations_seed}"
    else:
        latest = latest_entry(store)
        if latest is not None and _recorded_durations(latest[1]):
            seed = _recorded_durations(latest[1])
            seed_source = f"the recorded durations of {latest[0]}"
    if seed is not None:
        print(
            f"shards: seeding the plan with {len(seed)} recorded duration(s) "
            f"from {seed_source}"
        )
    else:
        print(
            "shards: no recorded durations; the plan splits the collected "
            "tests by node id"
        )

    runs = []
    for index in range(1, total + 1):
        host = hosts[(index - 1) % len(hosts)]
        steps = shard_step_plan(
            tree_sha,
            index,
            total,
            gate=gate,
            setup=setup,
            pytest_prep=pytest_prep,
            pytest_bin=pytest_bin,
            pytest_path=pytest_path,
            pytest_extra=pytest_extra,
            workers=workers,
            packages=packages,
            archive_flags=list(archive_flags),
            test_threads=test_threads,
            seed=seed,
            skip_nextest=skip_nextest,
            skip_pytest=skip_pytest,
        )
        command = [
            tool,
            "submit",
            "--lane",
            lane,
            "--host",
            host,
            "--worktree",
            str(root),
            "--return",
            ".validate",
        ]
        if warm:
            command.append("--warm")
        if include_uncommitted:
            command.append("--include-uncommitted")
        for step in steps:
            command += ["--step", step]
        print(f"shard {index}/{total} -> {host}", flush=True)
        result = subprocess.run(command, capture_output=True, text=True)
        if result.returncode != 0:
            print(
                f"shard {index}: the lane runner refused the submission:",
                file=sys.stderr,
            )
            print(result.stderr.strip(), file=sys.stderr)
            return 2
        record = json.loads(result.stdout)
        runs.append({"run_id": record["run_id"], "host": host, "index": index})
        print(f"  run {record['run_id']} (tree {record['tree'][:9]})", flush=True)

    stamp = time.strftime("%Y%m%d%H%M%S", time.gmtime())
    plan_file = root / STORE_DIR / f"shards-{_safe(tree_sha)}-{stamp}.json"
    plan_file.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "schema": STORE_SCHEMA,
        "tree_sha": tree_sha,
        "total": total,
        "hosts": hosts,
        "runs": runs,
        "skip_nextest": skip_nextest,
        "skip_pytest": skip_pytest,
        "pytest_path": pytest_path,
        "seed_source": seed_source,
        "submitted": _utcnow(),
    }
    fd, tmp = tempfile.mkstemp(dir=str(plan_file.parent), suffix=".tmp")
    with os.fdopen(fd, "w") as handle:
        json.dump(payload, handle, indent=1)
        handle.write("\n")
    os.replace(tmp, plan_file)
    print(f"shards: plan recorded at {plan_file.relative_to(root)}", flush=True)
    if submit_only:
        print("shards: submitted; merge later with --collect-only")
        return 0
    states = _wait_for_runs(tool, [run["run_id"] for run in runs], poll)
    return _merge_collected(
        root,
        payload,
        states,
        tool=tool,
        pytest_path=pytest_path,
        verify_coverage=verify_coverage,
    )


def _wait_for_runs(tool: str, run_ids: list[str], poll: int) -> dict[str, dict]:
    """Poll the lane runner's status until every run is finished."""

    states: dict[str, dict] = {}
    while len(states) < len(run_ids):
        for run_id in run_ids:
            if run_id in states:
                continue
            state = _lane_tool_json(tool, ["status", run_id])
            if state is None:
                print(f"  {run_id}: the lane runner cannot report it", flush=True)
                states[run_id] = {"state": "unknown"}
            elif state.get("state") == "finished":
                states[run_id] = state
                print(f"  {run_id}: finished", flush=True)
        if len(states) < len(run_ids):
            time.sleep(max(poll, 5))
    return states


def collect_shards(
    root: Path,
    *,
    plan_path: Path | None,
    lane_tool_path: str | None,
    pytest_path: str,
    verify_coverage: bool,
) -> int:
    """Merge the recorded shard plan's finished runs into one verdict."""

    chosen = plan_path
    if chosen is None:
        plans = plan_files(root)
        if not plans:
            print(
                "VALIDATE_NO_PLAN: no shard plan recorded; submit one first",
                file=sys.stderr,
            )
            return 2
        chosen = plans[0]
    payload = _load_json(chosen)
    if payload is None:
        print(f"VALIDATE_NO_PLAN: {chosen} is not a readable plan", file=sys.stderr)
        return 2
    try:
        tool = _lane_tool(lane_tool_path)
    except FileNotFoundError as error:
        print(str(error), file=sys.stderr)
        return 2
    states = {}
    for run in payload.get("runs", []):
        state = _lane_tool_json(tool, ["status", run["run_id"]])
        states[run["run_id"]] = state or {"state": "unknown"}
    return _merge_collected(
        root,
        payload,
        states,
        tool=tool,
        pytest_path=pytest_path,
        verify_coverage=verify_coverage,
    )


def _merge_collected(
    root: Path,
    payload: dict,
    states: dict[str, dict],
    *,
    tool: str,
    pytest_path: str,
    verify_coverage: bool,
) -> int:
    """Fetch the returned captures of the plan's runs and merge one verdict."""

    tree_sha = str(payload.get("tree_sha", ""))
    total = int(payload.get("total", 1))
    skip_nextest = bool(payload.get("skip_nextest", False))
    skip_pytest = bool(payload.get("skip_pytest", False))
    store = load_store(root)
    shards: list[dict] = []
    for run in payload.get("runs", []):
        run_id = run["run_id"]
        index = int(run["index"])
        state = states.get(run_id) or {}
        shard: dict = {"index": index, "results": [], "problems": []}
        if state.get("state") != "finished":
            shard["problems"].append(
                f"the run is not finished (state: {state.get('state', 'unknown')})"
            )
            shards.append(shard)
            continue
        shard["results"] = state.get("results", [])
        directory = capture_dir_for(root, tree_sha, index, total)
        expected = []
        if not skip_pytest:
            expected.append(directory / "pytest-junit.xml")
        if not skip_nextest:
            expected.append(directory / "nextest-junit.xml")
        missing = [path for path in expected if not path.is_file()]
        marker = directory / RUN_MARKER
        try:
            fresh = marker.read_text().strip() == run_id
        except OSError:
            fresh = False
        if not (fresh and not missing):
            # The captures on disk are not provably this run's: no marker,
            # another run's marker, or a file of this run missing. Drop the
            # shard's whole capture directory so the fetch applies this run's
            # return patch whole, then fetch the run's return patch.
            shutil.rmtree(directory, ignore_errors=True)
            before = dirty_paths(root)
            fetch = subprocess.run(
                [tool, "fetch", run_id], cwd=root, capture_output=True, text=True
            )
            if fetch.returncode != 0:
                lines = fetch.stderr.strip().splitlines()
                tail = lines[-1] if lines else "unknown"
                shard["problems"].append(f"the return patch did not apply: {tail}")
            else:
                # The return patch carries every tree file the run changed on
                # the host, not only the captures: the tree the verdict keys
                # is the one submitted, so everything the fetch touched
                # outside the store goes back to it.
                restored, notes = restore_submitted_tree(
                    root, before, dirty_paths(root)
                )
                for note in notes:
                    print(f"  fetch: {note}")
                if restored:
                    listed = ", ".join(restored[:5])
                    if len(restored) > 5:
                        listed += ", ..."
                    print(
                        f"  fetch: restored {len(restored)} file(s) the run "
                        f"changed on the host to the submitted tree: {listed}"
                    )
                # The 3-way apply stages the returned capture files; the
                # store stays out of the index (R083.1), so unstage them.
                subprocess.run(
                    ["git", "restore", "--staged", "--", f"{STORE_DIR}/"],
                    cwd=root,
                    capture_output=True,
                    text=True,
                )
                # Record which run's captures the directory now holds, so a
                # re-merge of this plan reuses them instead of re-fetching.
                directory.mkdir(parents=True, exist_ok=True)
                marker.write_text(f"{run_id}\n")
        shard.update(_shard_inputs(directory, not skip_pytest, not skip_nextest))
        shards.append(shard)
    verdict, entry = merge_shard_results(tree_sha, total, shards)
    if verify_coverage and verdict != 2:
        ran = {
            record.get("nodeid")
            for record in entry["pytest"]["tests"]
            if record.get("nodeid")
        }
        problems, notes = _collect_local_coverage(root, pytest_path, ran)
        for note in notes:
            print(f"  coverage: {note}")
        if problems:
            verdict = max(verdict, 1)
            for problem in problems[:20]:
                print(f"  coverage: {problem}", file=sys.stderr)
            if len(problems) > 20:
                print(
                    f"  coverage: ... and {len(problems) - 20} more",
                    file=sys.stderr,
                )
    entry["updated"] = _utcnow()
    store[tree_sha] = entry
    save_store(root, store)
    failures = [
        record
        for record in entry["pytest"]["tests"] + entry["nextest"]["tests"]
        if record.get("status") in ("failed", "error")
    ]
    if verdict == 0:
        print(f"sharded full run for {tree_sha}: PASSED ({total} shard(s) merged)")
    else:
        print(
            f"sharded full run for {tree_sha}: FAILED (verdict {verdict}; "
            f"{len(failures)} failing test record(s))",
            file=sys.stderr,
        )
        for record in failures[:20]:
            nodeid = record.get("nodeid") or record.get("name")
            print(f"  {record.get('status')}: {nodeid}", file=sys.stderr)
        if len(failures) > 20:
            print(f"  ... and {len(failures) - 20} more", file=sys.stderr)
        print(f"rerun only them: {TARGETED_COMMAND}", file=sys.stderr)
    return verdict


# --------------------------------------------------------------------------
# cargo metadata (read-only; never a build)
# --------------------------------------------------------------------------


def cargo_metadata(root: Path) -> dict:
    """The workspace metadata as one dict (``cargo metadata --no-deps``)."""

    result = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=root,
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(result.stdout)


# --------------------------------------------------------------------------
# the runners (the only functions that shell out to cargo / pytest)
# --------------------------------------------------------------------------


def _run(command: list[str], root: Path, env: dict | None = None) -> int:
    print("+ " + " ".join(command), flush=True)
    environ = dict(os.environ)
    if env:
        environ.update(env)
    return subprocess.run(command, cwd=root, env=environ).returncode


def _size_workers(root: Path, override: int | None) -> int:
    if override:
        return override
    ram = machine_memory_gib()
    if ram <= 0:
        return 1
    return xdist_workers(ram, machine_cpus())


def _pytest_command(
    args: list[str],
    workers: int | None,
    junit_path: Path | None,
    extra: list[str],
) -> list[str]:
    command = [sys.executable, "-m", "pytest", *args]
    if workers and workers > 1:
        command += ["-n", str(workers)]
    command += ["--durations=100"]
    if junit_path is not None:
        command += ["--junitxml", str(junit_path)]
    command += extra
    return command


def _utcnow() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def _safe(text: str) -> str:
    return re.sub(r"[^A-Za-z0-9._-]", "_", text)


def _recorded_durations(entry: dict) -> dict[str, float]:
    durations: dict[str, float] = {}
    for record in entry.get("pytest", {}).get("tests", []):
        nodeid = record.get("nodeid")
        seconds = record.get("duration_s")
        if nodeid and seconds is not None:
            durations[nodeid] = seconds
    return durations


def run_full(
    root: Path,
    packages: list[str],
    shard: str | None,
    workers: int | None,
    pytest_extra: list[str],
    skip_nextest: bool,
    skip_pytest: bool,
) -> int:
    """Run both suites, record everything, archive the nextest build."""

    tree_sha = git_tree_sha(root)
    store = load_store(root)
    previous = latest_entry(store)
    entry = store.setdefault(
        tree_sha,
        {"schema": STORE_SCHEMA, "tree_sha": tree_sha, "updated": _utcnow()},
    )
    entry["dirty"] = tree_sha.endswith("-dirty")
    validate_dir = root / STORE_DIR
    validate_dir.mkdir(parents=True, exist_ok=True)
    capture_dir = validate_dir / f"capture-{_safe(tree_sha)}"
    capture_dir.mkdir(parents=True, exist_ok=True)
    exit_code = 0

    if not skip_nextest:
        exit_code |= _run_nextest_full(root, tree_sha, entry, packages, capture_dir)
    if not skip_pytest:
        exit_code |= _run_pytest_full(
            root,
            tree_sha,
            entry,
            shard,
            workers,
            capture_dir,
            pytest_extra,
            previous,
        )

    entry["updated"] = _utcnow()
    store[tree_sha] = entry
    save_store(root, store)
    if exit_code == 0:
        print(f"full run recorded for {tree_sha}")
    else:
        print(
            f"full run recorded for {tree_sha} with failures; "
            f"rerun only them: {TARGETED_COMMAND}"
        )
    return exit_code


def _run_nextest_full(
    root: Path,
    tree_sha: str,
    entry: dict,
    packages: list[str],
    capture_dir: Path,
) -> int:
    archive = root / archive_path_for_sha(tree_sha)
    scope: list[str] = []
    for package in packages:
        scope += ["-p", package]
    if not archive_is_reusable(root, tree_sha):
        # Archive the test build once per tree SHA (R083.5): later reruns and
        # shards reuse it instead of rebuilding.
        code = _run(
            ["cargo", "nextest", "archive", "--archive-file", str(archive), *scope],
            root,
        )
        if code != 0:
            entry["nextest"] = {"status": "failed", "archive": None}
            return code
    code = _run(
        ["cargo", "nextest", "run", "--archive-file", str(archive), *scope], root
    )
    junit = capture_dir / "nextest-junit.xml"
    produced = root / "junit.xml"
    if produced.is_file():
        shutil.move(str(produced), str(junit))
    records = parse_junit(junit.read_text()) if junit.is_file() else []
    entry["nextest"] = {
        "status": "failed" if code != 0 else "passed",
        "archive": archive_path_for_sha(tree_sha) if archive.is_file() else None,
        "packages": packages,
        "tests": records,
        "junit": str(junit),
    }
    return code


def _run_pytest_full(
    root: Path,
    tree_sha: str,
    entry: dict,
    shard: str | None,
    workers: int | None,
    capture_dir: Path,
    pytest_extra: list[str],
    previous: tuple[str, dict] | None,
) -> int:
    env: dict[str, str] = {}
    methods_dir = capture_dir / "methods"
    fixtures_dir = capture_dir / "fixtures"
    methods_dir.mkdir(parents=True, exist_ok=True)
    fixtures_dir.mkdir(parents=True, exist_ok=True)
    env["MEDULLA_METHOD_LOG_DIR"] = str(methods_dir)
    env["MEDULLA_FIXTURE_COST_DIR"] = str(fixtures_dir)
    if shard is not None:
        index_text, _, total_text = shard.partition("/")
        durations = _recorded_durations(previous[1]) if previous else {}
        durations_file = capture_dir / f"shard-{_safe(shard)}-durations.json"
        durations_file.write_text(json.dumps(durations, sort_keys=True))
        env["MEDULLA_TEST_SHARD"] = shard
        env["MEDULLA_SHARD_DURATIONS"] = str(durations_file)
    worker_count = _size_workers(root, workers)
    junit_path = capture_dir / "pytest-junit.xml"
    command = _pytest_command(["tests/"], worker_count, junit_path, pytest_extra)
    started = time.monotonic()
    code = _run(command, root, env=env)
    wall = time.monotonic() - started
    records = parse_junit(junit_path.read_text()) if junit_path.is_file() else []
    entry["pytest"] = {
        "status": "failed" if code != 0 else "passed",
        "tests": records,
        "workers": worker_count,
        "wall_s": round(wall, 1),
        "shard": shard,
        "junit": str(junit_path),
    }
    _record_capture(root, tree_sha, entry, capture_dir)
    return code


def _record_capture(root: Path, tree_sha: str, entry: dict, capture_dir: Path) -> None:
    """Fold the per-worker capture files into the store's method map."""

    lines: list[str] = []
    for path in sorted((capture_dir / "methods").glob("methods-*.jsonl")):
        lines.extend(path.read_text().splitlines())
    tests = join_method_log(lines)
    method_crates = method_crate_table(root) if tests else {}
    entry["method_map"] = {
        "tree_sha": tree_sha,
        "captured": bool(tests),
        "tests": tests,
        "method_crates": method_crates,
    }
    costs: dict[str, dict] = {}
    for path in sorted((capture_dir / "fixtures").glob("fixtures-*.json")):
        try:
            per_worker = json.loads(path.read_text())
        except (json.JSONDecodeError, OSError):
            continue
        for fixture, cost in per_worker.items():
            slot = costs.setdefault(fixture, {"seconds": 0.0, "count": 0})
            slot["seconds"] += cost.get("seconds", 0.0)
            slot["count"] += cost.get("count", 0)
    if costs:
        entry["pytest"]["fixture_costs"] = costs
    if entry["pytest"]["tests"]:
        entry["pytest"]["durations"] = [
            [record.get("duration_s"), record.get("nodeid")]
            for record in entry["pytest"]["tests"]
            if record.get("duration_s") is not None
        ]


def run_targeted(root: Path, workers: int | None, pytest_extra: list[str]) -> int:
    """Rerun only the recorded failures; green only when all pass."""

    store = load_store(root)
    last = latest_entry(store)
    if last is None:
        print("VALIDATE_NO_RESULTS: no run recorded yet", file=sys.stderr)
        return 2
    sha, entry = last
    plan = plan_targeted(entry)
    print(f"targeted: rerunning the failures recorded for {sha}")
    print(f"  nextest: {len(plan['nextest_names'])} test(s)")
    print(f"  pytest:  {len(plan['pytest_nodeids'])} node id(s)")
    exit_code = 0
    if plan["nextest_names"]:
        exit_code |= _rerun_nextest(root, entry, plan["nextest_names"])
    if plan["pytest_nodeids"]:
        exit_code |= _rerun_pytest(root, plan["pytest_nodeids"], workers, pytest_extra)
    if exit_code == 0:
        print("targeted: every rerun test passed")
    else:
        print(
            "targeted: failures remain; the recorded results were updated",
            file=sys.stderr,
        )
    print(f"the one full run: {FULL_COMMAND}")
    return exit_code


def _rerun_nextest(root: Path, entry: dict, names: list[str]) -> int:
    archive = entry.get("nextest", {}).get("archive")
    scope: list[str] = []
    for package in entry.get("nextest", {}).get("packages", []):
        scope += ["-p", package]
    command = ["cargo", "nextest", "run"]
    if archive and (root / archive).is_file():
        command += ["--archive-file", str(root / archive)]
    command += [*scope, "--no-tests=error", "--filterset", nextest_filter_expr(names)]
    return _run(command, root)


def _rerun_pytest(
    root: Path, nodeids: list[str], workers: int | None, pytest_extra: list[str]
) -> int:
    worker_count = _size_workers(root, workers)
    command = _pytest_command(nodeids, worker_count, None, pytest_extra)
    return _run(command, root)


def run_affected(
    root: Path,
    base_ref: str | None,
    packages: list[str],
    workers: int | None,
    pytest_extra: list[str],
) -> int:
    """Run only what the change can reach; full when anything is unmappable."""

    tree_sha = git_tree_sha(root)
    store = load_store(root)
    map_entry = None
    map_updated = ""
    for entry in store.values():
        recorded = entry.get("method_map") if isinstance(entry, dict) else None
        if isinstance(recorded, dict) and recorded.get("captured"):
            if str(entry.get("updated", "")) > map_updated:
                map_entry = recorded
                map_updated = str(entry.get("updated", ""))
    base = base_ref or _gate_base_ref(root)
    if base is None:
        print("affected: no base ref found; selecting full", file=sys.stderr)
        return run_full(root, packages, None, workers, pytest_extra, False, False)
    changed = _changed_files(root, base)
    if not changed:
        print("affected: no changes against the base; nothing selected")
        print(f"the one full run: {FULL_COMMAND}")
        return 0
    metadata = cargo_metadata(root)
    plan = plan_affected(changed, metadata, map_entry, tree_sha)
    if plan["mode"] == "full":
        print("affected: unmappable change(s); selecting full:")
        for reason in plan["reasons"]:
            print(f"  {reason}")
        return run_full(root, packages, None, workers, pytest_extra, False, False)
    print(
        f"affected: {len(plan['packages'])} package(s), "
        f"{len(plan['pytest_args'])} pytest argument(s)"
    )
    exit_code = 0
    if plan["packages"]:
        exit_code |= _run_nextest_scope(root, tree_sha, plan["packages"], packages)
    if plan["pytest_args"]:
        exit_code |= _run_pytest_scope(root, plan["pytest_args"], workers, pytest_extra)
    print(f"the one full run: {FULL_COMMAND}")
    return exit_code


def _run_nextest_scope(
    root: Path, tree_sha: str, selected: list[str], scope_override: list[str]
) -> int:
    scope: list[str] = []
    for package in scope_override or selected:
        scope += ["-p", package]
    command = ["cargo", "nextest", "run"]
    if archive_is_reusable(root, tree_sha):
        command += ["--archive-file", str(root / archive_path_for_sha(tree_sha))]
    command += [*scope, "--no-tests=error"]
    return _run(command, root)


def _run_pytest_scope(
    root: Path, args: list[str], workers: int | None, pytest_extra: list[str]
) -> int:
    worker_count = _size_workers(root, workers)
    command = _pytest_command(args, worker_count, None, pytest_extra)
    return _run(command, root)


def _gate_base_ref(root: Path) -> str | None:
    script = root / "scripts" / "gate_base_ref.sh"
    if not script.is_file():
        return None
    result = subprocess.run(
        ["bash", str(script)], cwd=root, capture_output=True, text=True
    )
    if result.returncode != 0:
        return None
    return result.stdout.strip() or None


def _changed_files(root: Path, base: str) -> list[str]:
    tracked = subprocess.run(
        ["git", "diff", "--name-only", base],
        cwd=root,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split()
    untracked = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard"],
        cwd=root,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split()
    return sorted(set(tracked) | set(untracked))


# --------------------------------------------------------------------------
# CLI
# --------------------------------------------------------------------------


def _parse_shard(value: str | None) -> str | None:
    if value is None:
        return None
    match = re.fullmatch(r"(\d+)/(\d+)", value)
    if not match:
        raise argparse.ArgumentTypeError(f"--shard wants i/n, got {value!r}")
    index, total = int(match.group(1)), int(match.group(2))
    if shard_refuses(index, total):
        raise argparse.ArgumentTypeError(f"SHARD_OUT_OF_RANGE: {value}")
    return value


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="scripts/validate.py",
        description="The one entry point of the validation cycle (R083).",
    )
    sub = parser.add_subparsers(dest="mode", required=True)

    def common(sp: argparse.ArgumentParser) -> None:
        sp.add_argument("--root", default=".", help="repository root (default: cwd)")
        sp.add_argument(
            "--workers", type=int, default=None, help="xdist worker count override"
        )
        sp.add_argument(
            "--packages",
            nargs="*",
            default=[],
            help="restrict the nextest scope to these packages (per-package hosts)",
        )
        sp.add_argument(
            "--pytest-arg",
            action="append",
            default=[],
            dest="pytest_extra",
            help="an argument appended to every pytest invocation (repeatable)",
        )

    full = sub.add_parser("full", help="run everything, record it, archive nextest")
    common(full)
    full.add_argument(
        "--shard", type=_parse_shard, default=None, help="i/n pytest shard"
    )
    full.add_argument("--nextest-only", action="store_true")
    full.add_argument("--pytest-only", action="store_true")
    full.add_argument(
        "--shards",
        type=int,
        default=None,
        metavar="N",
        help="split the full run over N shards on the lane runner's hosts",
    )
    full.add_argument(
        "--hosts",
        default=None,
        help="comma-separated lane runner hosts, cycled across the shards",
    )
    full.add_argument("--lane", default="validate", help="the lane runner lane name")
    full.add_argument(
        "--lane-tool",
        default=None,
        help="the lane runner binary (default: $MEDULLA_LANE_TOOL, else PATH)",
    )
    full.add_argument(
        "--gate",
        action="append",
        default=[],
        metavar="LABEL=CMD",
        help="a step only the first shard's host runs (repeatable)",
    )
    full.add_argument(
        "--setup",
        action="append",
        default=[],
        metavar="LABEL=CMD",
        help="a step every shard's host runs (repeatable)",
    )
    full.add_argument(
        "--pytest-prep",
        action="append",
        default=[],
        metavar="CMD",
        help="a shell command the generated pytest step runs first (repeatable)",
    )
    full.add_argument(
        "--pytest-bin",
        default="python3",
        help="the interpreter of the shard pytest step",
    )
    full.add_argument(
        "--pytest-path", default="tests/", help="the pytest collection path"
    )
    full.add_argument(
        "--durations-seed",
        default=None,
        help="a recorded-durations file seeding the shard plan "
        "(a JSON map or a pytest durations block)",
    )
    full.add_argument(
        "--nextest-archive-flag",
        action="append",
        default=None,
        dest="nextest_archive_flags",
        metavar="FLAG",
        help=f"an archive flag (default: {' '.join(DEFAULT_NEXTEST_ARCHIVE_FLAGS)})",
    )
    full.add_argument(
        "--nextest-test-threads",
        type=int,
        default=4,
        help="nextest test threads per shard (default 4)",
    )
    full.add_argument(
        "--warm",
        action="store_true",
        help="submit the shards on the hosts' warm slots",
    )
    full.add_argument(
        "--include-uncommitted",
        action="store_true",
        help="ship the working tree, not only HEAD (needed on a dirty tree)",
    )
    full.add_argument(
        "--submit-only",
        action="store_true",
        help="submit the shards and stop (merge later with --collect-only)",
    )
    full.add_argument(
        "--collect-only",
        action="store_true",
        help="merge the finished runs of a recorded shard plan",
    )
    full.add_argument(
        "--plan",
        default=None,
        help="the shard plan file to collect (default: the newest)",
    )
    full.add_argument(
        "--poll",
        type=int,
        default=120,
        help="seconds between status polls while waiting (default 120)",
    )
    full.add_argument(
        "--verify-coverage",
        action="store_true",
        help="collect locally and prove every collected test ran in exactly one shard",
    )

    affected = sub.add_parser("affected", help="run only what the change can reach")
    common(affected)
    affected.add_argument(
        "--base-ref", default=None, help="the base ref to diff against"
    )

    targeted = sub.add_parser("targeted", help="rerun only the last recorded failures")
    common(targeted)
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    root = Path(args.root).resolve()
    if args.mode == "full":
        if args.nextest_only and args.pytest_only:
            print(
                "full: --nextest-only and --pytest-only exclude each other",
                file=sys.stderr,
            )
            return 2
        if args.shards is not None:
            if args.shard is not None:
                print(
                    "full: --shard and --shards exclude each other",
                    file=sys.stderr,
                )
                return 2
            if args.collect_only:
                print(
                    "full: --collect-only merges a recorded plan; drop --shards",
                    file=sys.stderr,
                )
                return 2
        if args.shards is not None or args.collect_only:
            hosts = [
                host.strip() for host in (args.hosts or "").split(",") if host.strip()
            ]
            return run_sharded_full(
                root,
                args.shards if args.shards is not None else 1,
                hosts,
                lane=args.lane,
                lane_tool=args.lane_tool,
                gate=args.gate,
                setup=args.setup,
                pytest_prep=args.pytest_prep,
                pytest_bin=args.pytest_bin,
                pytest_path=args.pytest_path,
                pytest_extra=args.pytest_extra,
                workers=args.workers,
                packages=args.packages,
                archive_flags=args.nextest_archive_flags
                if args.nextest_archive_flags is not None
                else list(DEFAULT_NEXTEST_ARCHIVE_FLAGS),
                test_threads=args.nextest_test_threads,
                durations_seed=args.durations_seed,
                warm=args.warm,
                include_uncommitted=args.include_uncommitted,
                submit_only=args.submit_only,
                collect_only=args.collect_only,
                plan=args.plan,
                poll=args.poll,
                verify_coverage=args.verify_coverage,
                skip_nextest=args.pytest_only,
                skip_pytest=args.nextest_only,
            )
        return run_full(
            root,
            args.packages,
            args.shard,
            args.workers,
            args.pytest_extra,
            args.pytest_only,
            args.nextest_only,
        )
    if args.mode == "affected":
        return run_affected(
            root, args.base_ref, args.packages, args.workers, args.pytest_extra
        )
    if args.mode == "targeted":
        return run_targeted(root, args.workers, args.pytest_extra)
    return 2


if __name__ == "__main__":
    sys.exit(main())
