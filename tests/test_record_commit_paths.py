"""Every call that commits graph rows, and who judges a record of a person there."""

from __future__ import annotations

import re
from collections import Counter
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
CRATES = ROOT / "crates"
INTERFACE = "medulla-server-api/src/api/persistence.rs"

#: The methods of the store interface that write graph rows.
STORE_COMMITS = {
    "commit_mutation_batch",
    "commit_mutation_batch_state",
    "commit_mutation_batch_state_segments",
    "commit_mutation_batch_crossmodal",
    "commit_change_envelope",
    "commit_change_envelopes",
    "commit_repository_change_envelope",
    "commit_repository_enrichment_top_up",
    "commit_crossmodal",
    "record_durable",
}
#: Its other methods of that form: they write no row a caller supplies.
OTHER_COMMITS = {"commit_capacity_lease", "commit_development_lane"}

COMPILED = "compile_methods admits the batch that is stored"
INTERNAL = "the internal commit admits the write set and judges the staged rows"
STAGED = "the staged rows are judged and must be finished records of the writer"
REPLAY = "a replay probe carries no fresh row"
ENVELOPE = "admit_envelope_rows judges the rows of the envelope"
LEADER = "a replica stores what the leader has judged"
BELOW = "below the store interface: the caller of the interface has judged the rows"
TASKS = "writes and reads engine records of work items only"
MOVES = "moves or rebuilds stored rows and takes none from a caller"

#: File below ``crates`` -> what it calls, how often, and why no foreign record passes.
PATHS: dict[str, tuple[dict[str, int], str]] = {
    "medulla-handler-decide-ladder/src/decide/stat_log.rs": ({"internal": 2}, INTERNAL),
    "medulla-handler-ingest-documents/src/source_ingestion/sweep.rs": (
        {"internal": 1},
        INTERNAL,
    ),
    "medulla-handler-jobs/src/jobs/schedule_tick.rs": ({"internal": 1}, INTERNAL),
    "medulla-handler-jobs/src/memory_event_publisher.rs": ({"internal": 1}, INTERNAL),
    "medulla-handler-jobs-workers/src/jobs/data_plane_write.rs": (
        {"internal": 1},
        INTERNAL,
    ),
    "medulla-handler-jobs-workers/src/jobs/publication.rs": (
        {"internal": 1},
        INTERNAL,
    ),
    "medulla-handler-query-sql/src/query/explain_handlers.rs": (
        {"internal": 1},
        INTERNAL,
    ),
    "medulla-handler-sparql/src/foreign_source_handlers.rs": ({"internal": 1}, INTERNAL),
    "medulla-handler-txn/src/txn/commit_multi_graph.rs": (
        {"internal": 1},
        f"admit_txn_rows admits the plan; {INTERNAL}",
    ),
    "medulla-handler-txn/src/txn/consensus.rs": (
        {"internal": 1},
        f"admit_txn_rows admits the plan; {INTERNAL}",
    ),
    "medulla-server/src/downtime.rs": ({"internal": 1}, INTERNAL),
    "medulla-server-mutation/src/mutation_batch/commit/program.rs": (
        {"internal": 1},
        INTERNAL,
    ),
    "medulla-server-mutation/src/mutation_batch/commit/internal.rs": (
        {"commit_mutation_batch_state": 2, "commit_mutation_batch_state_segments": 2},
        f"{INTERNAL}; a staged load has judged its rows; {REPLAY}",
    ),
    "medulla-server-graph-served-methods/src/dispatch/rdf_stage/served.rs": (
        {"segments": 1},
        STAGED,
    ),
    "medulla-server-mutation/src/mutation/commit_encode.rs": (
        {"commit_mutation_batch_state": 1},
        STAGED,
    ),
    "medulla-server-mutation/src/mutation/commit_paths.rs": (
        {"commit_mutation_batch": 1},
        COMPILED,
    ),
    "medulla-server-mutation/src/mutation/commit_replay.rs": (
        {"commit_mutation_batch": 1, "commit_mutation_batch_state": 1},
        REPLAY,
    ),
    "medulla-server-mutation/src/mutation_batch/commit/lifecycle.rs": (
        {"commit_mutation_batch": 1},
        "creates or deletes a graph and writes no row",
    ),
    "medulla-server-mutation/src/mutation_batch/commit/work_item.rs": (
        {"commit_mutation_batch": 1},
        COMPILED,
    ),
    "medulla-handler-txn/src/txn/commit_prepared.rs": (
        {"commit_mutation_batch": 1},
        f"{COMPILED}, and the serving graph applies that batch",
    ),
    "medulla-handler-txn/src/txn/commit_modal.rs": (
        {"commit_mutation_batch_crossmodal": 1},
        "admit_txn_rows admits the plan that is stored",
    ),
    "medulla-server-graph/src/dispatch/change_envelope.rs": (
        {
            "commit_change_envelope": 2,
            "commit_change_envelopes": 1,
            "commit_repository_change_envelope": 1,
        },
        ENVELOPE,
    ),
    "medulla-raft/src/raft/store/apply.rs": (
        {"commit_change_envelope": 1, "commit_repository_change_envelope": 1},
        LEADER,
    ),
    "medulla-raft/src/raft/store/commit.rs": (
        {"commit_mutation_batch_state": 1},
        LEADER,
    ),
    "medulla-raft/src/raft/store/replay.rs": (
        {"commit_mutation_batch_state": 1},
        LEADER,
    ),
    "medulla-raft/src/raft/store/native.rs": (
        {"commit_repository_enrichment_top_up": 1},
        "moves a budget of the engine and writes no row of a caller",
    ),
    "medulla-server/src/registry_reaper.rs": (
        {"commit_mutation_batch": 1},
        f"removes expired registrations; {COMPILED}",
    ),
    INTERFACE: ({"record_durable": 1}, "a default without a caller in the server"),
    "medulla-persistence/src/object_store_backend/mod.rs": (
        {
            "commit_change_envelope": 1,
            "commit_mutation_batch": 2,
            "commit_mutation_batch_crossmodal": 1,
            "commit_mutation_batch_state": 1,
            "commit_repository_change_envelope": 1,
            "commit_repository_enrichment_top_up": 1,
        },
        BELOW,
    ),
    "medulla-persistence/src/redb_backend/writer_commands.rs": (
        {
            "commit_change_envelopes": 1,
            "commit_crossmodal": 1,
            "commit_mutation_batch": 1,
            "commit_mutation_batch_crossmodal": 1,
            "commit_mutation_batch_state": 1,
            "commit_mutation_batch_state_segments": 1,
            "commit_repository_enrichment_top_up": 1,
        },
        BELOW,
    ),
    "medulla-work-store/src/redb_store/graph_row_tables.rs": ({"table": 1}, BELOW),
    "medulla-work-store/src/redb_store/work_item_capability.rs": ({"table": 2}, TASKS),
    "medulla-lane-store/src/redb_store/development_lane/dispatch.rs": (
        {"table": 1},
        TASKS,
    ),
    "medulla-lane-store/src/redb_store/development_lane/links.rs": (
        {"table": 1},
        TASKS,
    ),
    "medulla-persistence-shardops/src/online_reshard.rs": ({"table": 2}, MOVES),
    "medulla-persistence-shardops/src/catalog_rebuild.rs": ({"table": 1}, MOVES),
    "medulla-storage/src/owner/offline_upgrade.rs": ({"table": 1}, MOVES),
    "medulla-storage/src/owner/agent_library_upgrade/commit.rs": ({"table": 1}, MOVES),
}

TEST_FILE = re.compile(
    r"tests?(/|\.rs$)|test_\w+\.rs$|/benches/|/examples/|-tests/|fixtures"
)
TEST_MODULE = re.compile(
    r"^#\[cfg\((?:all\()?(?:test|any\(test)[^\n]*\)\]\n(?:#\[[^\n]*\]\n)*"
    r"(?:pub(?:\(\w+\))? )?mod \w+ \{\n(?:(?!\}\n)[^\n]*\n)*\}\n?",
    re.MULTILINE,
)
COMMENT = re.compile(r"^\s*//.*$", re.MULTILINE)
CALLS = {
    "internal": re.compile(r"\bInternalGraphCommitRequest::new\s*\("),
    "segments": re.compile(r"(?<!fn )\bcommit_staged_graph_delta\s*\("),
    "table": re.compile(r"\bopen_(?:scoped_)?table\(\s*(?:\w+::)*NODES\b"),
    **{
        name: re.compile(rf"(?<!fn )\b{name}\s*(?:::<[^>]*>)?\(")
        for name in STORE_COMMITS
    },
}


def _calls(text: str) -> dict[str, int]:
    text = COMMENT.sub("", TEST_MODULE.sub("", text))
    found = Counter({name: len(call.findall(text)) for name, call in CALLS.items()})
    return dict(+found)


@pytest.mark.spec("MEDULLA-IDENTITY-R023.18")
# spec: MEDULLA-IDENTITY-R023.18
def test_every_commit_of_rows_is_listed():
    """A new call that commits rows needs an entry that says who judges it."""
    found = {}
    for path in sorted(CRATES.rglob("*.rs")):
        name = path.relative_to(CRATES).as_posix()
        # The store library itself is below the interface that is listed here.
        if TEST_FILE.search(name) or name.startswith("medulla-store-apply/"):
            continue
        if calls := _calls(path.read_text(encoding="utf-8")):
            found[name] = calls
    assert found == {name: calls for name, (calls, _) in PATHS.items()}


@pytest.mark.spec("MEDULLA-IDENTITY-R023.18")
# spec: MEDULLA-IDENTITY-R023.18
def test_the_store_interface_has_no_other_commit():
    """A new commit of the store interface is searched for as well."""
    interface = (CRATES / INTERFACE).read_text(encoding="utf-8")
    declared = re.findall(r"async fn (commit_\w+|record_\w+)\(", interface)
    assert set(declared) == STORE_COMMITS | OTHER_COMMITS


def test_a_call_in_a_test_or_a_comment_is_no_commit():
    """The search sees a call of the server and nothing else."""
    call = "store.commit_mutation_batch(name, &batch)\n"
    assert _calls(call) == {"commit_mutation_batch": 1}
    assert _calls("// " + call) == {}
    assert _calls("#[cfg(test)]\nmod tests {\n    " + call + "}\n") == {}
    assert _calls("async fn commit_mutation_batch(\n") == {}
