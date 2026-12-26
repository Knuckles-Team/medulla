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
        "medulla-handler-query-sql/sql_read:CacheSlot",
        "medulla-handler-query/catalog_glossary:CACHE",
        "medulla-sql/exec:SqlContextCache",
    ),
    "tables of one reader: visibility_key, and the versions of the grants": (
        "medulla-server-auth/projection_cache:Cache",
        "medulla-server-auth/projection_cache:CACHE",
    ),
    "rows of an outside source, under owner, grants and source; with an end": (
        "medulla-federation-foreign-sources/cache:FragmentCacheScope",
        "medulla-federation-foreign-sources/cache:STORE",
    ),
    "plans and counts of an outside source, under the owner; no rows": (
        "medulla-federation/plan_evolution:STORE",
        "medulla-federation/plan_evolution:KEPT",
        "medulla-federation/limiter:LIMITERS",
        "medulla-federation-foreign-sources/stats:STORE",
    ),
    "a function of its key alone: the digest or the text of what it was made from": (
        "medulla-cypher/plan_cache:PlanCache",
        "medulla-cypher/plan_cache:CACHE",
        "medulla-query-types/plan_cache_key:PlanCacheKey",
        "medulla-query-types/plan_cache_key:PlanCache",
        "medulla-exec/subclass_closure:CLOSURES",
        "medulla-graph-schema-sources/parsed:KEPT",
        "medulla-handler-decide-ladder/served_adapter:CACHE",
        "medulla-handler-ingest/paper_ingest:CACHE",
        "medulla-handler-ingest/documents:CACHE",
        "medulla-handler-ingest-source/facts:CACHE",
        "medulla-handler-sparql/sparql:VIEWS",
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
        "medulla-server-router-boundary/classes:ClassificationCache",
        "medulla-server-router-boundary/classes:CACHE",
    ),
    "the published catalog of one tenant, the same for its members": (
        "medulla-handler-decide-ladder/tool_index:ToolIndexCache",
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
    "blocks a caller stored itself, under its tenant and the digest of the block": (
        "medulla-kvcache/tiered:TieredCache",
        "medulla-wire-msg/mod:KvCacheStore",
        "medulla-semantic-index/semantic_embedding_batch:CacheNamespace",
        "medulla-handler-query-sql/planning:TENSOR_STORE",
    ),
    "a login record, kept for the time the operator set": (
        "medulla-wire-core/sql_wire_auth:CachedWireLogins",
    ),
    "work of the engine itself: open stores, leases, schedules, hooks, counts": (
        "medulla-ann-codes/door:REGISTRY",
        "medulla-semantic-index/unreadable:ENGINE_TASKS",
        "medulla-method-contract/readiness_report:CLOSED_GRAPHS",
        "medulla-method-contract/readiness_report:DAMAGED_RECORDS",
        "medulla-catalog-source-types/remote_engine_ports:ALLOWED",
        "medulla-catalog-source-types/source_credentials:NAMED",
        "medulla-core/view_status:BOARD",
        "medulla-federation/mcp:PORT",
        "medulla-federation-foreign-sources/clickhouse_foreign:READER",
        "medulla-federation-foreign-sources/warehouse_foreign:READER",
        "medulla-handler-admin/catalog:WAITING",
        "medulla-handler-admin/connector_pack:IMPORTS",
        "medulla-handler-admin/reproject:INJECT_BLOB_UNAVAILABLE",
        "medulla-handler-decide-commit/stat_freshness:PORT",
        "medulla-handler-decide-commit/stat_freshness:SPENDING",
        "medulla-handler-decide-learning/context_package:TABLE",
        "medulla-handler-jobs/jobs:INDEX",
        "medulla-handler-jobs/schedule_tick:ScheduleCache",
        "medulla-handler-jobs/statechart:STORES",
        "medulla-handler-jobs-workers/jobs:INDEX",
        "medulla-handler-query-sql/request_cancel:REG",
        "medulla-handler-retrieve/pause:PAUSED",
        "medulla-handler-retrieve/reasoning_projection:SUBSCRIBED",
        "medulla-handler-retrieve/reasoning_projection:CHECKED",
        "medulla-handler-retrieve/activation:ACTIVATED",
        "medulla-handler-retrieve/activation:OPENED",
        "medulla-handler-retrieve/semantic_index_runtime:REGISTRY",
        "medulla-index-types/graph_source:REGISTRY",
        "medulla-jobs/store:PROCESS_STORES",
        "medulla-kvcache/policy:CacheEntryMeta",
        "medulla-kvcache/tiered:CacheStats",
        "medulla-modality/registry:REGISTRY",
        "medulla-numeric/backend:BACKEND",
        "medulla-numeric/mod:POOLS",
        "medulla-observe/chaos:FROZEN",
        "medulla-protocol-contracts/support_04:UNCLASSIFIED_BY_MODULE",
        "medulla-protocol-contracts/support_04:UNCLASSIFIED_LOG",
        "medulla-raft-xshard/trace_capture:REGISTRY",
        "medulla-server/downtime:MEMORY",
        "medulla-server/registry_reaper:NAMED",
        "medulla-server/retention_cleanup:CURSORS",
        "medulla-server/semantic_stage_worker:GATE",
        "medulla-server-api/downtime:BODIES",
        "medulla-server-api/system_bootstrap:HOOKS",
        "medulla-server-request-context/request_replay:ReplayCache",
        "medulla-server-auth/auth:WARNED",
        "medulla-server-auth/projection_cache:ProjectionCacheStats",
        "medulla-server-auth/sql_tables:STORES",
        "medulla-server-graph/semantic_activation:RUNNING",
        "medulla-server-graph-served-methods/rdf_stage:DIGESTS",
        "medulla-server-identity/pause:HOLDS",
        "medulla-server-ops/txn_intent:PRE_INSTALL_HOOK",
        "medulla-storage/clean_marker:CLOSING_SCAN_HOOK",
        "medulla-transaction/arrivals:FOLLOWERS",
        "medulla-storage/open_stores:COPIED",
        "medulla-storage/open_stores:OPENED",
        "medulla-store/shard:FAIL_AFTER_GRAFT_CATALOG_CLEANUP",
        "medulla-store/store_rows:EDGE_ORD_CACHE",
        "medulla-method-contract/readiness_report:ENGINE_HOLD",
        "medulla-method-contract/readiness_report:SOURCE_ADDRESSES",
        "medulla-method-contract/readiness_report:UNWRITTEN_AUDITS",
        "medulla-method-contract/storage_faults:STORAGE_FAULTS",
    ),
}
#: Where the one key is taken, and the closing time with it.
KEYED = {
    "crates/medulla-server-request-context/src/carrier.rs": "view_cache_key",
    "crates/medulla-handler-query-sql/src/query/sql_catalog.rs": (
        "view_cache_key"
    ),
    "crates/medulla-handler-sparql/src/rdf/sparql.rs": "view_cache_key",
    "crates/medulla-handler-query/src/query/catalog_glossary.rs": "view_cache_key",
    # The digest of the key, which names the reader in the id of a kept result.
    "crates/medulla-handler-query/src/query/stored_query.rs": "result_reader",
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
