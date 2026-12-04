"""Public Python client package for medulla."""

from importlib.metadata import PackageNotFoundError, distribution
from importlib.metadata import version as _distribution_version
from pathlib import Path
from typing import Any

# Ordering note: `_add_editable_native_overlay` below must run before anything
# in this package's import graph resolves `medulla.numeric` — an
# editable Maturin install keeps that compiled extension beside the
# distribution metadata, not in this source tree, so a submodule import
# reaching it too early would fail to find it. None of `.client`,
# `.client_capabilities`, or `.parser` (nor anything they import) touches
# `medulla.numeric` at module-import time — only lazily, inside
# function bodies, well after package init has finished — so it is safe for
# the public re-exports below to be ordinary top-of-file imports with no
# runtime statement between `from __future__` and the last `from .xxx import`,
# and for the overlay setup to run afterward as one clearly-scoped block.
from .client import (
    EngineResponseError,
    KnowledgeStreamBatch,
    KnowledgeStreamClient,
    KnowledgeStreamCursor,
    KnowledgeStreamQuery,
    MedullaClient,
    MedullaContractError,
    ModalityApplyOutcome,
    ModalityAuthority,
    RequestContextClaims,
    ResultTooLargeError,
    SchemaDriftQuarantinedError,
    ServedModalityCapabilities,
    ServedModalityClient,
    ServedModalityEvent,
    ServedModalityPage,
    ServedModalityStats,
    ServerRegistryClient,
    StaleRouteError,
    SyncMedullaClient,
    TopicCorpusStaleError,
    TransitionRefusedError,
    validate_request_context,
)
from .client_capabilities import (
    CLIENT_CAPABILITY_SCHEMA_VERSION,
    CONSENSUS_GET_IDENTITY_CAPABILITY,
    WORK_ITEM_METADATA_CAS_CAPABILITY,
    ClientCapabilityError,
    client_build_identity,
    client_capability_manifest,
    require_client_capabilities,
)
from .connector_pack import (
    ConnectorPackArchive,
    ConnectorPackArchiveBuilder,
    ConnectorPackClient,
    ConnectorPackEntryContent,
    ConnectorPackWriteError,
    PackImportResult,
    PackImportResultImported,
    PackImportResultRejected,
    PackImportResultUnchanged,
    PackWriteErrorCode,
    connector_pack_import_key,
    pack_digest,
)
from .fleet_catalog import FleetCatalogClient, FleetCatalogSnapshotError
from .generated.fleet_catalog import (
    FLEET_CATALOG_SCHEMA_VERSION,
    FleetCatalogCursor,
    FleetCatalogListRequest,
    FleetCatalogLookup,
    FleetCatalogLookupRequest,
    FleetCatalogPage,
    FleetDiscoveryRecordRequest,
    FleetOverrideClearRequest,
    FleetOverrideSetRequest,
    FleetWriteReceipt,
)
from .generated.server_registry import (
    RegisteredServerCursor,
    RegisteredServerListPage,
    RegisteredServerListRequest,
    RegisteredServerView,
)
from .otlp_logs import OtlpLogBatch
from .parser import RustASTParser
from .policy_evolution import PolicyEvolutionClient, PolicyEvolutionRefused
from .world_view import (
    CatalogEntry,
    CityEntity,
    CityStateReader,
    CityStateRefused,
    CityStateSnapshot,
    CityStateWriter,
    Layout,
    Override,
    OverrideStore,
    Placement,
    WorldBuilding,
    WorldDistrict,
    WorldEnvelope,
    apply_overrides,
    build_world_envelope,
    derive_placements,
    human_presence_id,
    read_world_envelope,
)


def _add_editable_native_overlay() -> None:
    """Let a Maturin editable install discover its folded native submodule.

    The editable wheel's Python package resolves to this source tree, whereas its
    separately-built ``numeric`` extension is installed beside the distribution
    metadata.  Appending that owned package directory keeps the required native
    module available without placing a generated binary in the checkout.
    """

    source = Path(__file__).resolve().parent
    try:
        overlay = Path(str(distribution("medulla").locate_file("medulla")))
    except PackageNotFoundError:
        return
    if overlay != source and overlay.is_dir():
        __path__.append(str(overlay))


_add_editable_native_overlay()


def medulla_version() -> str:
    """Return the installed ``medulla`` distribution version.

    Read from the package metadata. ``PackageNotFoundError`` propagates
    unchanged when the distribution is not installed.
    """
    return _distribution_version("medulla")


_TYPED_RESULT_MODELS = frozenset(
    {"EvidenceBundle", "MaterializationStatusResult", "ShaclValidationReport"}
)


def __getattr__(name: str) -> Any:
    # ``__version__`` is resolved on first access so that importing from a source
    # checkout that is not installed still works; ``medulla_version()`` raises
    # ``PackageNotFoundError`` there, exactly as the metadata lookup does. The
    # typed result models load from the generated package on first use, so
    # ``import medulla`` does not import the whole generated model module.
    if name == "__version__":
        return medulla_version()
    if name in _TYPED_RESULT_MODELS:
        from .generated import models

        return getattr(models, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


__all__ = [
    "__version__",
    "medulla_version",
    "MedullaClient",
    "MedullaContractError",
    "EvidenceBundle",
    "MaterializationStatusResult",
    "ShaclValidationReport",
    "OtlpLogBatch",
    "ConnectorPackClient",
    "ConnectorPackArchive",
    "ConnectorPackArchiveBuilder",
    "ConnectorPackEntryContent",
    "ConnectorPackWriteError",
    "PackImportResult",
    "PackImportResultImported",
    "PackImportResultRejected",
    "PackImportResultUnchanged",
    "PackWriteErrorCode",
    "connector_pack_import_key",
    "pack_digest",
    "RegisteredServerCursor",
    "RegisteredServerListPage",
    "RegisteredServerListRequest",
    "RegisteredServerView",
    "ServerRegistryClient",
    "FLEET_CATALOG_SCHEMA_VERSION",
    "FleetCatalogClient",
    "FleetCatalogCursor",
    "FleetCatalogListRequest",
    "FleetCatalogLookup",
    "FleetCatalogLookupRequest",
    "FleetCatalogPage",
    "FleetCatalogSnapshotError",
    "PolicyEvolutionClient",
    "CatalogEntry",
    "CityEntity",
    "CityStateReader",
    "CityStateRefused",
    "CityStateSnapshot",
    "CityStateWriter",
    "Layout",
    "Override",
    "OverrideStore",
    "Placement",
    "WorldBuilding",
    "human_presence_id",
    "WorldDistrict",
    "WorldEnvelope",
    "apply_overrides",
    "build_world_envelope",
    "derive_placements",
    "read_world_envelope",
    "PolicyEvolutionRefused",
    "FleetDiscoveryRecordRequest",
    "FleetOverrideClearRequest",
    "FleetOverrideSetRequest",
    "FleetWriteReceipt",
    "SyncMedullaClient",
    "KnowledgeStreamClient",
    "KnowledgeStreamQuery",
    "KnowledgeStreamCursor",
    "KnowledgeStreamBatch",
    "ServedModalityClient",
    "ModalityAuthority",
    "ModalityApplyOutcome",
    "ServedModalityPage",
    "ServedModalityEvent",
    "ServedModalityStats",
    "ServedModalityCapabilities",
    "RequestContextClaims",
    "validate_request_context",
    "ResultTooLargeError",
    "TopicCorpusStaleError",
    "SchemaDriftQuarantinedError",
    "TransitionRefusedError",
    "EngineResponseError",
    "StaleRouteError",
    "RustASTParser",
    "CLIENT_CAPABILITY_SCHEMA_VERSION",
    "CONSENSUS_GET_IDENTITY_CAPABILITY",
    "WORK_ITEM_METADATA_CAS_CAPABILITY",
    "ClientCapabilityError",
    "client_build_identity",
    "client_capability_manifest",
    "require_client_capabilities",
]
