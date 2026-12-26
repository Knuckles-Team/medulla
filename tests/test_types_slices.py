"""The medulla-types split: every module has one owning crate (MEDULLA-SDLC-R021.2)."""

from __future__ import annotations

import re
from collections import defaultdict
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-SDLC-R021.2")]
ROOT = Path(__file__).resolve().parents[1]
CRATES = ROOT / "crates"

STAY_SET = frozenset(
    {
        "contract",
        "msgpack",
        "types",
        "keyset_page",
        "tenant_cursor",
        "runtime_limit",
        "lease_vocab",
        "concept_id",
        "evidence_class",
        "modality",
        "durable_unit",
        "durability_class",
        "delta",
        "transition_refused",
        "test_support",
    }
)
# Modules medulla-types actually still holds beside the stay set. The stay-set
# test stays xfail until they all move; the R021.3 to R021.6 destination plan
# was overtaken by the MEDULLA-CONTRACT-R077.3 split (see plan.md Amendments
# 2026-12-13), so this list tracks the crate, not the plan.
REMAINING = (
    "access_request_machine",
    "archimate_exchange",
    "capability_machine",
    "change_request_machine",
    "claim_machine",
    "clock",
    "code_explanation",
    "code_map",
    "contradiction_machine",
    "deployment_profile",
    "design_read",
    "durable_unit_machine",
    "edit_machine",
    "finance_forecast",
    "gap_machine",
    "gap_topic_machine",
    "geo_task_machine",
    "glossary_term_machine",
    "harness_session",
    "ingest_lanes",
    "ingest_machine",
    "ingest_materialize",
    "ingest_throughput",
    "knowledge_bundle",
    "materialization_status_machine",
    "node_body",
    "numeric_kernel",
    "ontology_base",
    "ontology_proposal_machine",
    "participant_refusals",
    "policy_document",
    "process_exchange",
    "process_import",
    "profile_grant_machine",
    "projection_read",
    "proof",
    "quality_rule_machine",
    "reservation_machine",
    "retrieval",
    "retrieval_round",
    "row_change",
    "run_trace_export",
    "semantic_enrichment",
    "shape_report",
    "spec_report",
    "tenant_identity",
    "throughput_machine",
    "unified_row",
    "usage_limits",
    "viewport",
)
SLICES = (
    "medulla-query-types",
    "medulla-identity-types",
    "medulla-mutation-types",
    "medulla-work-types",
    "medulla-decision-types",
    "medulla-catalog-types",
    "medulla-source-types",
    "medulla-finance-types",
    "medulla-ingestion-types",
)


def _modules(crate: str) -> set[str]:
    """Top-level module names of a crate; a slice not yet created has none."""
    src = CRATES / crate / "src"
    if not src.is_dir():
        return set()
    names = {path.stem for path in src.glob("*.rs") if path.stem != "lib"}
    return names | {path.name for path in src.iterdir() if path.is_dir()}


@pytest.mark.xfail(
    strict=True,
    reason="medulla-types still holds: " + ", ".join(REMAINING),
)
def test_module_set_of_medulla_types_is_the_stay_set() -> None:
    assert _modules("medulla-types") == STAY_SET


def test_each_moved_module_lives_in_exactly_one_slice() -> None:
    owners: dict[str, list[str]] = defaultdict(list)
    for crate in ("medulla-types", *SLICES):
        for module in _modules(crate):
            owners[module].append(crate)
    shared = {module: crates for module, crates in owners.items() if len(crates) > 1}
    assert shared == {}


QUERY_MODULES = (
    "rdf_report",
    "search_source",
    "series_expr",
    "warehouse_federation",
    "wire",
    "wire_datascience",
    "wire_mining",
    "wire_pipeline",
    "wire_query_attribution",
    "wire_query_core",
    "wire_query_kinds",
    "wire_query_modalities",
    "wire_query_samples",
    "wire_query_uql",
    "wire_query_uql_modal",
    "wire_query_uql_pred",
    "wire_streaming",
    "asr_wire",
    "causal_wire",
    "derived_fact",
    "document_ops",
    "graphlearn_nary",
    "nl_query",
    "plan_cache_key",
    "quantum",
    "sensitive_detect",
    "solve_scalar",
    "telemetry_derive",
    "topology",
    "viz",
)


@pytest.mark.spec("MEDULLA-SDLC-R021.3")
def test_query_modules_live_only_in_the_query_slice() -> None:
    assert _modules("medulla-query-types") >= set(QUERY_MODULES)
    for crate in ("medulla-types", *SLICES[1:]):
        assert _modules(crate) & set(QUERY_MODULES) == set(), crate


def _dependencies(crate: str) -> set[str]:
    """Every `medulla-*` crate a slice names in its manifest (any section)."""
    manifest = (CRATES / crate / "Cargo.toml").read_text(encoding="utf-8")
    names = set()
    for line in manifest.splitlines():
        head = line.split("=", 1)[0].strip()
        if head.startswith("medulla-") and "path" in line:
            names.add(head)
    return names


@pytest.mark.spec("MEDULLA-SDLC-R021.4")
def test_acl_lives_in_the_identity_slice() -> None:
    # MEDULLA-CONTRACT-R077.3 split the identity slice: `acl` sits in the
    # core-types crate that the query wire family reads.
    assert "acl" in _modules("medulla-identity-core-types")
    for crate in ("medulla-types", *SLICES):
        assert "acl" not in _modules(crate), crate
    # The wire family reads the grant vocabulary: the dependency runs query ->
    # identity-core and never back; the identity crates may not name the query
    # slice.
    assert "medulla-identity-core-types" in _dependencies("medulla-query-types")
    assert "medulla-query-types" not in _dependencies("medulla-identity-core-types")
    assert "medulla-query-types" not in _dependencies("medulla-identity-types")
    old_acl_path = "medulla_types::acl"
    stale = [
        str(path.relative_to(ROOT))
        for path in CRATES.rglob("*.rs")
        if "target" not in path.parts
        and old_acl_path in path.read_text(encoding="utf-8", errors="ignore")
    ]
    assert stale == []


DOMAIN_SLICES = {
    "medulla-mutation-types": (
        "branch",
        "cross_store_scope",
        "fast_path",
        "graph_change_feed",
        "health_incident",
        "hot_store_engine",
        "memory_sync",
        "mirror_sink",
        "pipeline_batch",
        "retention_cleanup",
        "retention_policy",
        "versioning",
        "workload_class",
        "write_conflict",
    ),
    # MEDULLA-CONTRACT-R077.3 split of medulla-mutation-types: the self-contained
    # harness/session metrics family moved into its own contract-layer crate.
    "medulla-harness-records": (
        "benchmark_claim",
        "harness_metrics",
        "pg_operational_surface",
    ),
    "medulla-work-types": (
        "agent_bus",
        "run_observation",
        "scheduler_config",
        "statechart",
        "task_queue",
    ),
    # MEDULLA-CONTRACT-R077.3 split of medulla-decision-types: the statistical
    # and policy families each hold their own crate.
    "medulla-decision-memory-types": (
        "belief_revision",
        "claims",
        "context_facts",
        "failure_patterns",
        "source_toc",
    ),
    "medulla-decision-policy-types": (
        "correction",
        "loops",
        "usage",
    ),
    "medulla-catalog-types": (
        "document_conformance",
        "gramps_baseline_digest",
        "gramps_cutover_gate",
        "gramps_gap_fix",
        "incident",
        "pitr_schedule",
        "replay_conformance",
        "restore_drill",
        "schema_context",
        "warehouse_conformance",
    ),
    # MEDULLA-CONTRACT-R077.3 split of medulla-catalog-types: the source and
    # attached-catalog family moved into its own contract-layer crate.
    "medulla-catalog-source-types": (
        "architecture_view",
        "asset_usage",
        "consolidation_isolation",
        "data_product",
        "dialect_conformance",
        "embedding_promotion",
        "engine_capabilities",
        "entity_link_proposal",
        "glossary",
        "gramps_pilot_phase",
        "immich_pilot_phase",
        "metadata_acceleration",
        "ontology_diff",
        "ontology_edit",
        "profile",
        "quality",
        "shared_db_platform",
        "stewardship",
        "virtual_graph_view",
        "web_source",
    ),
    "medulla-attached-source-types": (
        "attached_source_dialect",
        "attached_source_governance",
        "external_schema",
        "mysql_mariadb_connection",
        "ontology_inspection",
        "pg_diff_baseline",
        "pgrx_spike",
        "pgrx_spike_review",
        "schema_inference",
    ),
    "medulla-source-types": (
        "source_changeset",
        "source_symbol_edit",
    ),
    # MEDULLA-CONTRACT-R077.3: the transcript-side source machine moved with
    # the source-ingestion machine family.
    "medulla-ingest-job-types": ("meeting_transcript",),
}


@pytest.mark.spec("MEDULLA-SDLC-R021.5")
def test_domain_modules_live_in_their_owning_slice() -> None:
    scanned = tuple(dict.fromkeys(("medulla-types", *SLICES, *DOMAIN_SLICES)))
    for owner, modules in DOMAIN_SLICES.items():
        assert _modules(owner) >= set(modules), owner
        for crate in scanned:
            if crate != owner:
                assert _modules(crate) & set(modules) == set(), crate
    # Hard cutover: no importer still names a moved module through medulla-types.
    moved = "|".join(module for modules in DOMAIN_SLICES.values() for module in modules)
    old_path = re.compile(r"\bmedulla_types::(" + moved + r")\b")
    stale = [
        str(path.relative_to(ROOT))
        for top in ("crates", "src", "tests", "benches")
        for path in (ROOT / top).rglob("*.rs")
        if "target" not in path.parts
        and old_path.search(path.read_text(encoding="utf-8", errors="ignore"))
    ]
    assert stale == []


FINANCE_MODULES = (
    "finance_event_envelope",
    "finance_order",
    "finance_receipt",
    "finance_research",
    "finance_wallet_trust",
    "wire_finance",
)
INGESTION_MODULES = (
    "code_health",
    "competency_check",
    "data_prep_declaration",
    "extracted_fact",
    "ingest_capabilities",
    "ingest_drain",
    "ingest_readback",
    "ingest_rules",
    "ingestion_wire",
    "knowledge_atom",
    "knowledge_stream",
    "ontology_proposal",
    "ontology_sample",
    "skill_plan",
    "source_governance",
)


@pytest.mark.spec("MEDULLA-SDLC-R021.6")
def test_finance_and_ingestion_modules_live_in_their_slices() -> None:
    owners = {
        "medulla-finance-types": FINANCE_MODULES,
        "medulla-ingestion-types": INGESTION_MODULES,
    }
    # Both slices are contract types over the medulla-types contract surface, which
    # MEDULLA-CONTRACT-R077.3 split into medulla-method-contract. Only the ingestion
    # slice also reads a module that stayed in medulla-types.
    contract = {"medulla-method-contract", "medulla-workspace-hack"}
    dependencies = {
        "medulla-finance-types": contract,
        "medulla-ingestion-types": contract | {"medulla-types"},
    }
    for owner, modules in owners.items():
        assert _modules(owner) == set(modules), owner
        assert _dependencies(owner) == dependencies[owner], owner
    moved = "|".join((*FINANCE_MODULES, *INGESTION_MODULES))
    old_path = re.compile(r"\bmedulla_types::(" + moved + r")\b")
    stale = [
        str(path.relative_to(ROOT))
        for top in ("crates", "src", "tests", "benches")
        for path in (ROOT / top).rglob("*.rs")
        if "target" not in path.parts
        and old_path.search(path.read_text(encoding="utf-8", errors="ignore"))
    ]
    assert stale == []
