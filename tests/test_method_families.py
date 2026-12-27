"""Named `Method` write families keep every classifier's pre-family membership.

`protocol/method/families.rs` in `medulla-protocol-types` declares variant
families once (`Method::write_family`, one `MethodWriteFamily::X` arm per
family) and the classifiers select families instead of repeating literal lists.
This test checks, for every `Method` variant in the protocol enum, that each
classifier selects the ID exactly when the literal list it had before the
families existed did. Those lists are copied
below from the base commit `6a59a51f0`.

A classifier's selection is read from code only: the variant patterns in the
classifier expression or match arm plus the arm patterns of every family it
names. Comments and literals are masked, so a variant removed from a family is
missing from every classifier that selects it.
"""

from __future__ import annotations

import importlib.util
import re
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
FAMILIES = "crates/medulla-protocol-types/src/protocol/method/families.rs"

_BROKER_WRITES = frozenset(
    {
        "DeclareExchange",
        "DeleteExchange",
        "BindQueue",
        "UnbindQueue",
        "Publish",
        "DeclareQueue",
        "PublishEx",
        "BrokerConsume",
        "BrokerAck",
        "BrokerReject",
        "SweepExpired",
        "StreamDeclare",
        "StreamPublish",
        "StreamTrim",
        "StreamCommitOffset",
        "PublishConfirmed",
        "PublishIdempotent",
        "BrokerAckTag",
        "BrokerNackTag",
        "BrokerRenewTag",
    }
)
_WORK_ITEM_METHODS = frozenset(
    {
        "KgDelegate",
        "SubmitWorkItem",
        "SubmitWorkItems",
        "ClaimWorkItem",
        "RenewWorkItemLease",
        "CommitWorkItemResult",
        "CancelWorkItem",
        "RecoverWorkItemLease",
        "DeleteRunCheckpoints",
        "DeferWorkItem",
        "CasWorkItemMetadata",
        # graph-os MEDULLA-2: native control-lease writes joined the WorkItemLease
        # family after the base commit; every classifier selects them with it.
        "IssueHostStartGrant",
        "ApproveSourceQuery",
        "IssueControlLease",
        "TransitionControlLease",
        # MEDULLA-DURABLE-KERNEL-R028.5: fenced snapshots use the WorkItem write family.
        "PublishCurrentPlan",
        # MEDULLA-DURABLE-KERNEL-R028.1: fenced checkpoints join the same write family.
        "PublishRunCheckpoint",
        "PolicyEvolutionStore",
        "GapUpsert",
        "GapTransition",
        "GapSettle",
        "WorkOfferPut",
        "RetireSealedRecord",
        # MEDULLA-DURABLE-KERNEL-R820.3: the uncertain-effect writes join the family.
        "MarkWorkItemEffectStarted",
        "RecordEffectReceipt",
        "SubmitAdmittedRequest",
    }
)
_RESOURCE_AND_CAPACITY_WRITES = frozenset(
    {
        "ReserveWorkItemResources",
        "ReleaseWorkItemResources",
        "ReclaimWorkItemResources",
        "UpdateResourceHost",
        "AcquireCapacity",
        "RenewCapacity",
        "ReleaseCapacity",
        # MEDULLA-PLACEMENT-R786.7: the build-slot lease start and revoke.
        "StartCapacity",
        "RevokeCapacity",
        "ReclaimExpiredCapacity",
        "UpdateCapacityCell",
        # EH-406: the error-budget throttle step writes the same cell ledger.
        "ThrottleCapacityCell",
    }
)
_MEMORY_SCENE_WRITES = frozenset(
    {
        "CreateSummaryNode",
        "Consolidate",
        "Reinforce",
        "DecayNode",
        "DecayMemories",
        "EvictBelow",
        "Maintain",
        "AddSceneObject",
        "SetPose",
        "Reparent",
        "StartTrajectory",
        "AppendStep",
    }
)

# `medulla_core::durable_apply::is_durable_mutation` at base (broker block + tail).
_DURABLE_AT_BASE = (
    _BROKER_WRITES
    | _MEMORY_SCENE_WRITES
    | {
        "AddNode",
        "CreateNodeIfAbsent",
        "RemoveNode",
        "CompareAndSetNodeFields",
        "AddEdge",
        "RemoveEdge",
        "InvalidateEdge",
        "SupersedeEdge",
        "BatchUpdate",
        "ClaimNext",
        "Batch",
        "ClaimWorkItem",
        "RenewWorkItemLease",
        "CommitWorkItemResult",
        "CancelWorkItem",
        "RecoverWorkItemLease",
        "DeleteRunCheckpoints",
        "DeferWorkItem",
        "CasWorkItemMetadata",
        "IssueHostStartGrant",
        "ApproveSourceQuery",
        "IssueControlLease",
        "TransitionControlLease",
        # MEDULLA-DURABLE-KERNEL-R028.5: fenced snapshots use the WorkItem write family.
        "PublishCurrentPlan",
        # MEDULLA-DURABLE-KERNEL-R028.1: fenced checkpoints join the same write family.
        "PublishRunCheckpoint",
        "PolicyEvolutionStore",
        "GapUpsert",
        "GapTransition",
        "GapSettle",
        "WorkOfferPut",
        "RetireSealedRecord",
        "MarkWorkItemEffectStarted",
        "RecordEffectReceipt",
        "SubmitAdmittedRequest",
        "ClearGraph",
        "AddEmbedding",
        # Durable writes that joined after the base: the agent-bus roster rows and
        # the memory-sync snapshot store. The front door SyncMemorySnapshot left
        # this list with eb7fe3c4b9 (MEDULLA-DURABLE-KERNEL-R085.4): it is a
        # self-translating front door — the router commits its plan through the
        # engine-internal SyncMemorySnapshotStore, which carries the durable
        # classification, so the front door is not a durable command.
        "BusHeartbeat",
        "BusRegister",
        "SyncMemorySnapshotStore",
        # MEDULLA-FEDERATED-QUERY-R700.3: the argument-map upsert commits graph nodes.
        "ArgumentMapPut",
        # MEDULLA-FEDERATED-QUERY-R705.3: the feedback record commits one graph node.
        "RetrievalFeedbackRecord",
        "DeclareEmbeddingSpace",
    }
)

# `redb_store::store_read::supports_atomic_batch_rows` at base.
_ATOMIC_BATCH_ROWS_AT_BASE = frozenset(
    {
        "AddNode",
        # MEDULLA-MEDIA-VOCAB-R001.102.4: an ingest creates absent entities.
        "CreateNodeIfAbsent",
        "RemoveNode",
        "CompareAndSetNodeFields",
        "AddEdge",
        "RemoveEdge",
        "BatchUpdate",
        "AddEmbedding",
        "DeclareEmbeddingSpace",
        "ClearGraph",
        "ClearLedger",
        "CreateGraph",
        "DeleteGraph",
        "ClaimWorkItem",
        "SubmitWorkItem",
        "SubmitWorkItems",
        "RenewWorkItemLease",
        "CommitWorkItemResult",
        "CancelWorkItem",
        "RecoverWorkItemLease",
        "DeleteRunCheckpoints",
        "DeferWorkItem",
        "CasWorkItemMetadata",
        "IssueHostStartGrant",
        "ApproveSourceQuery",
        "IssueControlLease",
        "TransitionControlLease",
        # MEDULLA-DURABLE-KERNEL-R028.5: fenced snapshots use the WorkItem write family.
        "PublishCurrentPlan",
        # MEDULLA-DURABLE-KERNEL-R028.1: fenced checkpoints join the same write family.
        "PublishRunCheckpoint",
        "PolicyEvolutionStore",
        "GapUpsert",
        "GapTransition",
        "GapSettle",
        "WorkOfferPut",
        "RetireSealedRecord",
        "MarkWorkItemEffectStarted",
        "RecordEffectReceipt",
        "SubmitAdmittedRequest",
        "ReserveWorkItemResources",
        "ReleaseWorkItemResources",
        "ReclaimWorkItemResources",
        "UpdateResourceHost",
    }
)

# The final `matches!` of `server::access::requires_write` at base.
_UNCONDITIONAL_WRITES_AT_BASE = (
    _MEMORY_SCENE_WRITES
    | _RESOURCE_AND_CAPACITY_WRITES
    | (_WORK_ITEM_METHODS - {"KgDelegate", "SubmitWorkItem", "SubmitWorkItems"})
    | {
        "BeginTxn",
        "Rollback",
        "AddNode",
        "CreateNodeIfAbsent",
        "RemoveNode",
        "CompareAndSetNodeFields",
        "AddEdge",
        "RemoveEdge",
        "InvalidateEdge",
        "SupersedeEdge",
        "ClearGraph",
        "AddEmbedding",
        "PruneByLifecycle",
        "BatchUpdate",
        "DecaySweep",
        "TouchNodes",
        "FromMsgpack",
        "ClearLedger",
        "ApplyLedger",
        "CompactNodesByType",
        "RunDatalogReasoning",
        "RunTemporalRules",
        "ApplyChangeEnvelope",
        "ApplyChangeEnvelopes",
        # Boundary-compiled into ApplyChangeEnvelope(s); added after the base.
        "ApplyChangeEnvelopeDraft",
        "ApplyChangeEnvelopeDrafts",
        "Reconcile",
        "ApplyMutation",
        "ApplyMultisigMutation",
        "IcvConfigure",
        "DeleteGraph",
        "ClaimNext",
        "Batch",
        "SubmitWorkItem",
        "KgDelegate",
        "SubmitWorkItems",
        "MintWorkItemClaimCapability",
        # Declared writes (mutates=true in medulla-capabilities) that joined the
        # unconditional tail after the family refactor, not family members:
        # DecisionCommit and GraphSchema (a4804f87c), SourceIngest (dcc5d53c0),
        # TelemetryDerive (EH-408/EH-409, a self-translating declared write),
        # EnrichDocument (MEDULLA-UNIFIED-DATA-PLANE-R651.7, a self-routed envelope
        # write). The three incident writes (MEDULLA-UNIFIED-DATA-PLANE-R760.3)
        # self-translate into one BatchUpdate, like TelemetryDerive.
        "DecisionCommit",
        "EnrichDocument",
        "GraphSchema",
        "IncidentCorrelate",
        "IncidentRecordAnomaly",
        "IncidentSetStatus",
        # MEDULLA-UNIFIED-DATA-PLANE-R762.3: the quality rule write self-translates
        # into one BatchUpdate, like the incident writes.
        "QualityRulePut",
        # MEDULLA-TYPED-PACKS-R652.3: the classification claim ops self-translate
        # into request-graph writes, like the quality rule write.
        "ClassificationClaim",
        # MEDULLA-TYPED-PACKS-R801.3: the glossary ops self-translate into
        # request-graph writes, like the classification claim ops.
        "Glossary",
        # MEDULLA-TYPED-PACKS-R802.3: the stewardship ops, like the glossary ops.
        "Stewardship",
        # MEDULLA-TYPED-PACKS-R109.3: the dashboard ops, like the stewardship ops.
        "DashboardAsset",
        "MeetingSummaryCommit",
        "MeetingSummaryContext",
        "MeetingTranscriptRevision",
        "LineageIngest",
        "SourceIngest",
        "TelemetryDerive",
        # Declared writes added after the base on the staged gateways: stored
        # queries, entity-link approval, document vectors, data-prep declarations,
        # semantic enrichment, ingest read-back and the release/deployment records.
        "ApproveEntityLink",
        "DataPrepDeclare",
        "EncodeDocument",
        "RecordDeployment",
        "DeployRecordPut",
        "GoalControl",
        "ConnectorRunRecord",
        "SourceConnectionControl",
        "SourceMappingControl",
        "RecordGateVerdict",
        "RecordRelease",
        "SemanticEnrich",
        "StoredQueryCall",
        "StoredQueryPut",
        "StoredQueryRetire",
        "VerifyIngestReadback",
        # Declared writes added after the base: typed actions, the agent bus, the
        # branch registry, document deletion, live artifacts and memory sync.
        "ActionRegister",
        "ActionSubmit",
        "BusHeartbeat",
        "BranchWrite",
        "SubmitChangeset",
        "ImportGitHistory",
        "SetPathGrant",
        "BusRegister",
        "CreateBranch",
        "DocumentDelete",
        # MEDULLA-INGEST-WORKER-R002.11 to R002.13: the modelling writes each commit
        # one engine-lowered envelope, like EnrichDocument.
        "CompetencyCheck",
        "OntologySample",
        "ProposalRevise",
        "LiveArtifactPut",
        "LiveArtifactRefresh",
        # SyncMemorySnapshot is not here: eb7fe3c4b9
        # (MEDULLA-DURABLE-KERNEL-R085.4) left the self-translating front door out
        # of every classifier — the engine-internal SyncMemorySnapshotStore below
        # carries the write.
        "SyncMemorySnapshotStore",
        "FinanceRecordPut",
        "FinanceAlertRaise",
        "FinanceFactorRecord",
        "FinanceOrderStage",
        "FinanceOrderPromote",
        # MEDULLA-FEDERATED-QUERY-R700.3: the argument-map upsert commits graph nodes.
        "ArgumentMapPut",
        # MEDULLA-FEDERATED-QUERY-R705.3: the feedback record commits one graph node.
        "RetrievalFeedbackRecord",
        "DeclareEmbeddingSpace",
        # MEDULLA-CQ-ORCH-R705.6: the architecture import commits graph nodes.
        "ArchitectureModelImport",
        # MEDULLA-CQ-ORCH-R700.3: the process compile commits the workflow version.
        "ProcessCompile",
        "ProcessModelImport",
        "ProcessDocumentImport",
        # MEDULLA-SRC-AUTH-R012.6: the source sync commits graph nodes.
        "SourceSync",
        "ProcessModelDeploy",
        # MEDULLA-SRC-AUTH-R801: a reviewed policy source bind commits one graph node.
        "PolicySourceBind",
        # MEDULLA-FEDERATED-QUERY-R058.7: a certified NL correction commits one node.
        "NlQueryCorrect",
        # Declared writes that joined the unconditional tail after this list's last
        # update, each a gateway-committed write of write_classification.rs:
        # MEDULLA-SDLC-R019.14 (the seven served delivery methods),
        # MEDULLA-UNIFIED-DATA-PLANE-R791 (the goal, project-mode, proposal,
        # landing-policy, observation, schema-repair and defect writes),
        # MEDULLA-IDENTITY-R753 (the credential receipt),
        # MEDULLA-DURABLE-KERNEL-R877.4 (the bundle import),
        # MEDULLA-BRANCH-MERGE-R003 (the merge), MEDULLA-SCM-R009 (the revert),
        # MEDULLA-SCM-R013.4 (the symbol edit),
        # MEDULLA-FEDERATED-QUERY-R747.3 (the staged bulk RDF write),
        # MEDULLA-ORCH-VOCAB-R009.101.1 (the index session batch),
        # MEDULLA-DURABLE-KERNEL-R700.3 (the retention cleanup run),
        # MEDULLA-FINANCE-PRIMITIVES-R004.3.2 (the receipt transition).
        "BranchMerge",
        "BundleImport",
        "CredentialReceipt",
        "DeliveryFeedback",
        "DeliveryOpen",
        "DeliveryReport",
        "DeliveryRespond",
        "DeliveryRetry",
        "DeliveryStop",
        "FileDefect",
        "FinanceReceiptTransition",
        "GoalPut",
        "IndexHarnessSessionBatch",
        "LandingPolicyPut",
        "ProjectModeSet",
        "ProposalDecide",
        "ProposalPut",
        "PutObservation",
        "RdfStageChunk",
        "RdfStageCommit",
        "RetentionCleanupRun",
        "RevertChangeset",
        "SchemaRepairApprove",
        "SchemaRepairPropose",
        "SubmitSymbolEdit",
        "TransitionDefect",
        "TriageDefect",
    }
)

# The ControlPlane arm of `mutation_batch::canonical::domain_for` at base.
_CONTROL_PLANE_DOMAIN_AT_BASE = _WORK_ITEM_METHODS | _RESOURCE_AND_CAPACITY_WRITES

# The `MutationSurface::Job` arm of `canonical::surface_for` at base (the
# separate feature-gated `AnalyticsJob` arm is unchanged and not part of it).
_JOB_SURFACE_AT_BASE = _RESOURCE_AND_CAPACITY_WRITES | {
    "KgDelegate",
    "SubmitWorkItem",
    "SubmitWorkItems",
}


def _gate_module():
    gate_path = ROOT / "scripts" / "check_persisted_mutation_contract.py"
    spec = importlib.util.spec_from_file_location("persisted_mutation_gate", gate_path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _catalog_ids() -> set[str]:
    """Every `Method` variant, read from the enum's chunked source.

    The committed contract catalog was retired; the Rust enum is the source of
    truth. Variants sit at four-space indentation in the `method_NN.rs` chunks.
    """

    method_dir = ROOT / "crates/medulla-protocol-types/src/protocol/method"
    variant = re.compile(r"(?m)^    ([A-Z][A-Za-z0-9_]*)\s*(?:\{|\(|,|$)")
    return {
        match.group(1)
        for path in sorted(method_dir.glob("method_[0-9][0-9].rs"))
        for match in variant.finditer(path.read_text(encoding="utf-8"))
    }


def _selected(module, expression: str, sources: dict[str, str]) -> set[str]:
    """Variants an expression selects, with the families it names expanded."""

    expanded = module.expand_method_families(expression, sources["families"])
    return set(
        re.findall(r"\bMethod::([A-Z][A-Za-z0-9_]*)", module._rust_code_mask(expanded))
    )


def _guarded_return(module, function: str, target: str) -> str:
    """The condition of `if <condition> { return <target>; }` inside `function`."""

    code = module._rust_code_mask(function)
    pattern = rf"\bif\s+([^{{]*?)\s*\{{\s*return\s+{re.escape(target)}\s*;\s*\}}"
    matches = [match.span(1) for match in re.finditer(pattern, code)]
    assert len(matches) == 1, f"expected one guarded return of {target}"
    start, end = matches[0]
    return function[start:end]


def _arm_pattern(module, function: str, target: str) -> str:
    """The pattern of the `match` arm in `function` that yields `target` from a
    family selection (other arms yielding the same value are not part of it)."""

    code = module._rust_code_mask(function)
    arms = []
    for arm in re.finditer(rf"=>\s*{re.escape(target)}\s*,", code):
        start = _arm_start(code, arm.start())
        if "MethodWriteFamily" in code[start : arm.start()]:
            arms.append((start, arm.start()))
    assert len(arms) == 1, f"expected one family arm yielding {target}"
    start, end = arms[0]
    return function[start:end]


def _arm_start(code: str, position: int) -> int:
    """Where the arm whose `=>` is at `position` begins."""

    depth = 0
    while position > 0:
        position -= 1
        char = code[position]
        if char in ")]}":
            depth += 1
        elif char in "([{":
            if depth == 0:
                break
            depth -= 1
        elif depth == 0 and (char == "," or code[position : position + 2] == "=>"):
            break
    return position + 1


def _tail_expression(module, function: str) -> str:
    """The trailing expression after the last surface-classifier early return."""

    code = module._rust_code_mask(function)
    marker = list(re.finditer(r"return\s+result\s*;\s*\}", code))
    assert marker, "requires_write lost its surface-classifier early returns"
    return function[marker[-1].end() :]


def _sources(module) -> dict[str, str]:
    return {
        "families": (ROOT / FAMILIES).read_text(encoding="utf-8"),
        "durable_apply": module.read("crates/medulla-core/src/durable_apply.rs"),
        "store_read": module.read("crates/medulla-store/src/redb_store/store_read.rs"),
        "access": module.read_module_tree("crates/medulla-server-auth/src/access.rs"),
        "canonical": module.read(
            "crates/medulla-server-api-knob-config/src/batch_compile/canonical.rs"
        ),
    }


def _classifier_selections(
    module, sources: dict[str, str]
) -> dict[str, tuple[set[str], frozenset[str]]]:
    fn = module._function
    canonical = sources["canonical"]
    service = fn(canonical, "service_owner_domain")
    surface = fn(canonical, "surface_for")
    native = fn(sources["access"], "requires_write_native_surface")
    expressions = {
        "is_durable_mutation": fn(sources["durable_apply"], "is_durable_mutation"),
        "supports_atomic_batch_rows": fn(
            sources["store_read"], "supports_atomic_batch_rows"
        ),
        "requires_write (unconditional tail)": _tail_expression(
            module, fn(sources["access"], "requires_write")
        ),
        "requires_write (broker)": _guarded_return(module, native, "Some(true)"),
        "is_work_item_method": fn(canonical, "is_work_item_method"),
        "domain ControlPlane": _arm_pattern(
            module, service, "DurabilityDomain::ControlPlane"
        ),
        "domain Broker": _arm_pattern(module, service, "DurabilityDomain::Broker"),
        "surface Job": _arm_pattern(module, surface, "Some(MutationSurface::Job)"),
        "surface Broker": _arm_pattern(
            module, surface, "Some(MutationSurface::Broker)"
        ),
    }
    at_base = {
        "is_durable_mutation": _DURABLE_AT_BASE,
        "supports_atomic_batch_rows": _ATOMIC_BATCH_ROWS_AT_BASE,
        "requires_write (unconditional tail)": _UNCONDITIONAL_WRITES_AT_BASE,
        "requires_write (broker)": _BROKER_WRITES,
        "is_work_item_method": _WORK_ITEM_METHODS,
        "domain ControlPlane": _CONTROL_PLANE_DOMAIN_AT_BASE,
        "domain Broker": _BROKER_WRITES,
        "surface Job": _JOB_SURFACE_AT_BASE,
        "surface Broker": _BROKER_WRITES,
    }
    return {
        name: (_selected(module, expression, sources), at_base[name])
        for name, expression in expressions.items()
    }


def _membership_changes(module, sources: dict[str, str]) -> dict[str, list[str]]:
    """Per classifier, the catalog IDs whose membership differs from base."""

    ids = _catalog_ids()
    changes: dict[str, list[str]] = {}
    for classifier, (selected, at_base) in _classifier_selections(
        module, sources
    ).items():
        unknown = sorted((selected | at_base) - ids)
        assert not unknown, f"{classifier}: not in the contract catalog: {unknown}"
        differing = sorted(i for i in ids if (i in selected) != (i in at_base))
        if differing:
            changes[classifier] = differing
    return changes


def test_family_composition_keeps_every_classifier_membership_per_method_id() -> None:
    module = _gate_module()
    assert _membership_changes(module, _sources(module)) == {}


def test_removing_a_family_member_changes_the_composing_classifiers() -> None:
    module = _gate_module()
    sources = _sources(module)
    marker = "| Self::AppendStep { .. }"
    assert sources["families"].count(marker) == 1
    sources["families"] = sources["families"].replace(marker, "", 1)

    changes = _membership_changes(module, sources)

    assert changes == {
        "is_durable_mutation": ["AppendStep"],
        "requires_write (unconditional tail)": ["AppendStep"],
    }


def test_commented_out_family_member_is_not_a_member() -> None:
    module = _gate_module()
    sources = _sources(module)
    marker = "| Self::RenewWorkItemLease { .. }"
    assert sources["families"].count(marker) == 1
    sources["families"] = sources["families"].replace(marker, f"// {marker}", 1)

    changes = _membership_changes(module, sources)

    assert set(changes) == {
        "is_durable_mutation",
        "supports_atomic_batch_rows",
        "requires_write (unconditional tail)",
        "is_work_item_method",
        "domain ControlPlane",
    }
    assert all(ids == ["RenewWorkItemLease"] for ids in changes.values())
