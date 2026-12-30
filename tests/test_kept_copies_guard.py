"""Everything kept in memory says for whom it is kept (MEDULLA-IDENTITY-R943).

What is made from the rows a caller may see is kept under one key: `view_cache_key` of
the read authority (the caller with its rights, its tenant, its markings and its
principal). It is kept no longer than `kept_until_ms`.
Everything else that stays in memory between requests is listed with the reason why no
caller belongs in its key, so a new cache has to be placed here before it lands.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
CACHE_TYPE = re.compile(r"^\s*(?:pub(?:\([^)]*\))? )?struct (\w*Cache\w*)\b", re.M)
STATIC = re.compile(r"^\s*(?:pub(?:\([^)]*\))? )?static (\w+): *([^=;]+)=", re.M)
SHARED = re.compile(r"Mutex<|RwLock<|DashMap|Cache")
#: A lock that guards no value, or a list of such locks.
LOCK_ONLY = re.compile(r"(?:Mutex|RwLock)<\(\)>")
TESTS = re.compile(r"\n#\[cfg\((?:all\()?test\b[^\n]*\n(?:#\[[^\n]*\]\n)*mod \w+ \{")

KEPT: dict[str, tuple[str, ...]] = {
    "rows of one reader: view_cache_key, and the closing time": (
        "medulla-graph-core/per_actor_cache:PerActorCache",
        "medulla-query-cache/result_cache:ResultCache",
        "medulla-h-query-read-explain-handlers/sql_read:CacheSlot",
        "medulla-h-query/catalog_glossary:CACHE",
        "medulla-sql/exec:SqlContextCache",
    ),
    "tables of one reader: visibility_key, and the versions of the grants": (
        "medulla-server-auth/projection_cache:Cache",
        "medulla-server-auth/projection_cache:CACHE",
    ),
    "rows of an outside source, under owner, grants and source; with an end": (
        "medulla-federation-engine/cache:FragmentCacheScope",
        "medulla-federation-engine/cache:STORE",
    ),
    "plans and counts of an outside source, under the owner; no rows": (
        "medulla-federation/plan_evolution:STORE",
        "medulla-federation/plan_evolution:KEPT",
        "medulla-federation/limiter:LIMITERS",
        "medulla-federation-engine/stats:STORE",
    ),
    "a function of its key alone: the digest or the text of what it was made from": (
        "medulla-cypher/plan_cache:PlanCache",
        "medulla-cypher/plan_cache:CACHE",
        "medulla-query-types/plan_cache_key:PlanCacheKey",
        "medulla-query-types/plan_cache_key:PlanCache",
        "medulla-exec/subclass_closure:CLOSURES",
        "medulla-graph-schema-sources/parsed:KEPT",
        "medulla-h-decide-base/served_adapter:CACHE",
        "medulla-h-ingest/paper_ingest:CACHE",
        "medulla-h-ingest/documents:CACHE",
        "medulla-h-ingest-source/facts:CACHE",
        "medulla-h-sparql/sparql:VIEWS",
        "medulla-ingestion-types/ingest_rules:GroundingCache",
        "medulla-reasoner/owl:PARSED",
        "medulla-server-api/compiled:CompiledCache",
        "medulla-server-api/compiled:CACHE",
        "medulla-server-api/icv_guard:KNOWN",
        "medulla-server-api/kept_core:KEPT",
        "medulla-server-api/schema_compose:INSTALLED",
        "medulla-server-api/viz_engine:CachedRender",
        "medulla-server-api/viz_engine:RenderCache",
        "medulla-server-api/viz_engine:RenderCacheInner",
        "medulla-server-router-arms-request-boundary/classes:ClassificationCache",
        "medulla-server-router-arms-request-boundary/classes:CACHE",
    ),
    "the published catalog of one tenant, the same for its members": (
        "medulla-h-decide-base/tool_index:ToolIndexCache",
    ),
    "lives inside one request or one call": (
        "medulla-exec-incremental/access_check:AccessCache",
        "medulla-reasoner/core_share:CoreCache",
        "medulla-reasoner/decision_cache:DecisionCache",
    ),
    "a view nobody narrowed; no served read uses it": (
        "medulla-sql/providers:CachedTables",
        "medulla-sql/providers:SqlCache",
    ),
    "the rows that say who has a right, for the judge of the rows; "
    "no answer holds one": ("medulla-h-sparql/stored_source:RIGHT_ROWS",),
    "blocks a caller stored itself, under its tenant and the digest of the block": (
        "medulla-kvcache/tiered:TieredCache",
        "medulla-wire-msg/mod:KvCacheStore",
        "medulla-semantic-index/semantic_embedding_batch:CacheNamespace",
        "medulla-h-query-read-explain-handlers/planning:TENSOR_STORE",
    ),
    "a login record, kept for the time the operator set": (
        "medulla-wire-core/sql_wire_auth:CachedWireLogins",
    ),
    "work of the engine itself: open stores, leases, schedules, hooks, counts": (
        "medulla-ann-codes/door:REGISTRY",
        "medulla-semantic-index/kept_images:READERS",
        "medulla-semantic-index/unreadable:ENGINE_TASKS",
        "medulla-types-contract/readiness_report:CLOSED_GRAPHS",
        "medulla-types-contract/readiness_report:DAMAGED_RECORDS",
        "medulla-catalog-source-types/remote_engine_ports:ALLOWED",
        "medulla-catalog-source-types/source_credentials:NAMED",
        "medulla-core/view_status:BOARD",
        "medulla-federation/mcp:PORT",
        "medulla-federation-engine/clickhouse_foreign:READER",
        "medulla-federation-engine/warehouse_foreign:READER",
        "medulla-h-admin/catalog:WAITING",
        "medulla-h-admin/connector_pack:IMPORTS",
        "medulla-h-admin/reproject:INJECT_BLOB_UNAVAILABLE",
        "medulla-h-decide-commit/stat_freshness:PORT",
        "medulla-h-decide-commit/stat_freshness:SPENDING",
        "medulla-h-decide-learning/context_package:TABLE",
        "medulla-h-jobs/jobs:INDEX",
        "medulla-h-jobs/schedule_tick:ScheduleCache",
        "medulla-h-jobs/statechart:STORES",
        "medulla-h-jobs-executor-quality/jobs:INDEX",
        "medulla-h-query-read-explain-handlers/request_cancel:REG",
        "medulla-h-retrieve/pause:PAUSED",
        "medulla-h-retrieve/reasoning_projection:SUBSCRIBED",
        "medulla-h-retrieve/reasoning_projection:CHECKED",
        "medulla-h-retrieve/activation:ACTIVATED",
        "medulla-h-retrieve/activation:OPENED",
        "medulla-h-retrieve/semantic_index_runtime:REGISTRY",
        "medulla-index-types/graph_source:REGISTRY",
        "medulla-jobs/store:PROCESS_STORES",
        "medulla-kvcache/policy:CacheEntryMeta",
        "medulla-kvcache/tiered:CacheStats",
        "medulla-modality/registry:REGISTRY",
        "medulla-numeric/backend:BACKEND",
        "medulla-numeric/mod:POOLS",
        "medulla-observe/chaos:FROZEN",
        "medulla-protocol-types-result-contract/support_04:UNCLASSIFIED_BY_MODULE",
        "medulla-protocol-types-result-contract/support_04:UNCLASSIFIED_LOG",
        "medulla-raft-xshard/trace_capture:REGISTRY",
        "medulla-server/downtime:MEMORY",
        "medulla-server/registry_reaper:NAMED",
        "medulla-server/retention_cleanup:CURSORS",
        "medulla-server/semantic_stage_worker:GATE",
        "medulla-server-api/downtime:BODIES",
        "medulla-server-api/system_bootstrap:HOOKS",
        "medulla-server-api-knob-config/request_replay:ReplayCache",
        "medulla-server-auth/auth:WARNED",
        "medulla-server-auth/projection_cache:ProjectionCacheStats",
        "medulla-server-auth/sql_tables:STORES",
        "medulla-server-graph/semantic_activation:RUNNING",
        "medulla-server-graph-served-methods/rdf_stage:DIGESTS",
        "medulla-server-graph-served-methods/rdf_stage:CLOSING",
        "medulla-server-api-knob-config/routed_write_coalescer:CLOSED",
        "medulla-server-identity/pause:HOLDS",
        "medulla-server-ops/txn_intent:PRE_INSTALL_HOOK",
        "medulla-storage/clean_marker:CLOSING_SCAN_HOOK",
        "medulla-storage/creation:STEP_HOOK",
        "medulla-transaction/arrivals:FOLLOWERS",
        "medulla-storage/open_stores:COPIED",
        "medulla-storage/open_stores:OPENED",
        "medulla-store/shard:FAIL_AFTER_GRAFT_CATALOG_CLEANUP",
        "medulla-store/store_rows:EDGE_ORD_CACHE",
        "medulla-types-contract/readiness_report:ENGINE_HOLD",
        "medulla-types-contract/readiness_report:SOURCE_ADDRESSES",
        "medulla-types-contract/readiness_report:AUDIT_TROUBLE",
        "medulla-types-contract/storage_faults:STORAGE_FAULTS",
    ),
}
#: Where the one key is taken, and the closing time with it.
KEYED = {
    "crates/medulla-server-api-knob-config/src/carrier.rs": "view_cache_key",
    "crates/medulla-h-query-read-explain-handlers/src/query/sql_catalog.rs": (
        "view_cache_key"
    ),
    "crates/medulla-h-sparql/src/rdf/sparql.rs": "view_cache_key",
    "crates/medulla-h-query/src/query/catalog_glossary.rs": "view_cache_key",
    # The digest of the key, which names the reader in the id of a kept result.
    "crates/medulla-h-query/src/query/stored_query.rs": "result_reader",
    "crates/medulla-sql/src/sql/exec.rs": "view.owned_name(caller)",
    "crates/medulla-cypher/src/cypher/gds.rs": "view.owned_name(name)",
}


def _found() -> set[str]:
    found: set[str] = set()
    for path in (ROOT / "crates").glob("*/src/**/*.rs"):
        crate = path.relative_to(ROOT / "crates").parts[0]
        if "test" in path.as_posix().removeprefix(ROOT.as_posix()):
            continue
        text = TESTS.split(path.read_text(encoding="utf-8"))[0]
        names = set(CACHE_TYPE.findall(text))
        for name, kind in STATIC.findall(text):
            kind = " ".join(kind.split())
            if SHARED.search(kind) and not LOCK_ONLY.search(kind):
                names.add(name)
        found.update(f"{crate}/{path.stem}:{name}" for name in names)
    return found


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_everything_kept_in_memory_says_for_whom() -> None:
    listed = [name for names in KEPT.values() for name in names]
    assert len(listed) == len(set(listed)), "a cache is listed twice"
    found = _found()
    assert sorted(found - set(listed)) == [], "say for whom these are kept"
    assert sorted(set(listed) - found) == [], "these are gone"


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_the_one_key_is_taken_where_rows_of_a_reader_are_kept() -> None:
    for name, key in KEYED.items():
        assert key in (ROOT / name).read_text(encoding="utf-8"), name
