"""Public Python client package for medulla."""

from importlib import import_module
from importlib.metadata import PackageNotFoundError, distribution
from importlib.metadata import version as _distribution_version
from pathlib import Path
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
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
    from .generated.models import (
        EvidenceBundle,
        MaterializationStatusResult,
        ShaclValidationReport,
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
    from .tenancy import tenant_graph_name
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

#: Where each public name lives. A name is loaded when it is first used
#: (MEDULLA-CONTRACT-R120), so a process pays only for the parts that it needs.
_PLACES = {
    name: module
    for module, names in {
        "client": (
            "EngineResponseError",
            "KnowledgeStreamBatch",
            "KnowledgeStreamClient",
            "KnowledgeStreamCursor",
            "KnowledgeStreamQuery",
            "MedullaClient",
            "MedullaContractError",
            "ModalityApplyOutcome",
            "ModalityAuthority",
            "RequestContextClaims",
            "ResultTooLargeError",
            "SchemaDriftQuarantinedError",
            "ServedModalityCapabilities",
            "ServedModalityClient",
            "ServedModalityEvent",
            "ServedModalityPage",
            "ServedModalityStats",
            "ServerRegistryClient",
            "StaleRouteError",
            "SyncMedullaClient",
            "TopicCorpusStaleError",
            "TransitionRefusedError",
            "validate_request_context",
        ),
        "client_capabilities": (
            "CLIENT_CAPABILITY_SCHEMA_VERSION",
            "CONSENSUS_GET_IDENTITY_CAPABILITY",
            "WORK_ITEM_METADATA_CAS_CAPABILITY",
            "ClientCapabilityError",
            "client_build_identity",
            "client_capability_manifest",
            "require_client_capabilities",
        ),
        "connector_pack": (
            "ConnectorPackArchive",
            "ConnectorPackArchiveBuilder",
            "ConnectorPackClient",
            "ConnectorPackEntryContent",
            "ConnectorPackWriteError",
            "PackImportResult",
            "PackImportResultImported",
            "PackImportResultRejected",
            "PackImportResultUnchanged",
            "PackWriteErrorCode",
            "connector_pack_import_key",
            "pack_digest",
        ),
        "fleet_catalog": (
            "FleetCatalogClient",
            "FleetCatalogSnapshotError",
        ),
        "generated.fleet_catalog": (
            "FLEET_CATALOG_SCHEMA_VERSION",
            "FleetCatalogCursor",
            "FleetCatalogListRequest",
            "FleetCatalogLookup",
            "FleetCatalogLookupRequest",
            "FleetCatalogPage",
            "FleetDiscoveryRecordRequest",
            "FleetOverrideClearRequest",
            "FleetOverrideSetRequest",
            "FleetWriteReceipt",
        ),
        "generated.server_registry": (
            "RegisteredServerCursor",
            "RegisteredServerListPage",
            "RegisteredServerListRequest",
            "RegisteredServerView",
        ),
        "otlp_logs": ("OtlpLogBatch",),
        "parser": ("RustASTParser",),
        "policy_evolution": (
            "PolicyEvolutionClient",
            "PolicyEvolutionRefused",
        ),
        "tenancy": ("tenant_graph_name",),
        "world_view": (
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
            "WorldDistrict",
            "WorldEnvelope",
            "apply_overrides",
            "build_world_envelope",
            "derive_placements",
            "human_presence_id",
            "read_world_envelope",
        ),
        "generated.models": (
            "EvidenceBundle",
            "MaterializationStatusResult",
            "ShaclValidationReport",
        ),
    }.items()
    for name in names
}
#: The modules of the package that are its attributes as soon as one asks.
_MODULES = frozenset(
    {
        "client",
        "client_capabilities",
        "connector_pack",
        "fleet_catalog",
        "generated",
        "otlp_logs",
        "parser",
        "placement",
        "policy_evolution",
        "tenancy",
        "work_market",
        "world_view",
    }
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


def __getattr__(name: str) -> Any:
    # ``medulla_version()`` raises ``PackageNotFoundError`` in a checkout that is not
    # installed, exactly as the metadata lookup does.
    if name == "__version__":
        return medulla_version()
    if name in _PLACES:
        return getattr(import_module(f"{__name__}.{_PLACES[name]}"), name)
    if name in _MODULES:
        return import_module(f"{__name__}.{name}")
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def __dir__() -> list[str]:
    return sorted({*globals(), *_PLACES, *_MODULES, "__version__"})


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
    "tenant_graph_name",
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
