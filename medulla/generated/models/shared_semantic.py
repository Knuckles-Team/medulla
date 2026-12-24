# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared semantic.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_2 import SemanticDigest


class AgentLibraryCompositeRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    model_profile_digest: str
    ontology_set_digest: str
    role_digest: str
    skill_set_digest: str
    system_prompt_digest: str
    tool_set_digest: str


class CanonicalTextAssetRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset_id: str
    asset_revision: str
    content_digest: str


class GraphTextPropertyRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_id: str
    property_id: str
    type_id: str


class LakehouseVectorProjectionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_id: str
    namespace_id: str
    projection_id: str
    source_revision: str
    table_id: str


class MultimodalAssetRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset_id: str
    asset_revision: str
    content_digest: str
    media_kind: str


class SemanticAnnIndexIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ann_index_digest: SemanticDigest
    binding_digest: SemanticDigest
    binding_id: str
    dimension: Annotated[int, Field(ge=0)]
    generation: Annotated[int, Field(ge=0)]
    method: SemanticAnnIndexMethod
    model_digest: str
    parameters_digest: str
    policy_digest: str
    purpose_id: str
    source_revision: str


class SemanticAnnIndexMethod(str, Enum):
    HNSW = "hnsw"
    IVF_PQ = "ivf_pq"


class SemanticBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    ann_index_identity: SemanticAnnIndexIdentity
    binding_digest: SemanticDigest
    binding_id: str
    created_at: str
    dimension: Annotated[int, Field(ge=0)]
    durable_state: SemanticBindingState
    effective_actor_scope: str
    generation: Annotated[int, Field(ge=0)]
    lexical_index_identity: SemanticLexicalIndexIdentity
    maintenance_policy_id: str
    metric: SemanticVectorMetric
    model_digest: str
    model_id: str
    model_revision: str
    policy_digest: str
    policy_identity: SemanticPolicyIdentity
    preprocess_digest: str
    purpose_id: str
    queue_profile_id: str
    source_field_set_digest: str
    source_revision: str
    source_schema_digest: str
    source_selector: SemanticSourceSelector
    tenant_id: str
    vector_target_id: str


class SemanticBindingState(str, Enum):
    PENDING = "pending"
    BUILDING = "building"
    LIVE = "live"
    DISABLED = "disabled"
    FAILED = "failed"
    DROPPING = "dropping"


class SemanticLexicalIndexIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    analyzer_config_digest: str
    analyzer_id: str
    analyzer_revision: str
    binding_digest: SemanticDigest
    binding_id: str
    generation: Annotated[int, Field(ge=0)]
    lexical_index_digest: SemanticDigest
    policy_digest: str
    purpose_id: str
    source_revision: str


class SemanticPolicyComponents(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rbac_policy_digest: str
    rbac_policy_revision: Annotated[int, Field(ge=0)]
    row_policy_digest: str
    row_policy_revision: Annotated[int, Field(ge=0)]
    source_acl_digest: str
    source_acl_revision: Annotated[int, Field(ge=0)]


class SemanticPolicyIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    components: SemanticPolicyComponents
    effective_actor_scope: str
    policy_digest: str
    purpose_id: str
    tenant_id: str


class SemanticSourceSelectorSqlColumnRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sql_column_ref"]
    selector: SqlColumnRef


class SemanticSourceSelectorGraphTextPropertyRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["graph_text_property_ref"]
    selector: GraphTextPropertyRef


class SemanticSourceSelectorCanonicalTextAsset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["canonical_text_asset"]
    selector: CanonicalTextAssetRef


class SemanticSourceSelectorAgentLibraryComposite(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["agent_library_composite"]
    selector: AgentLibraryCompositeRef


class SemanticSourceSelectorMultimodalAssetRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["multimodal_asset_ref"]
    selector: MultimodalAssetRef


class SemanticSourceSelectorTimeSeriesWindowRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["time_series_window_ref"]
    selector: TimeSeriesWindowRef


class SemanticSourceSelectorLakehouseVectorProjectionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["lakehouse_vector_projection_ref"]
    selector: LakehouseVectorProjectionRef


SemanticSourceSelector = Annotated[
    SemanticSourceSelectorSqlColumnRef
    | SemanticSourceSelectorGraphTextPropertyRef
    | SemanticSourceSelectorCanonicalTextAsset
    | SemanticSourceSelectorAgentLibraryComposite
    | SemanticSourceSelectorMultimodalAssetRef
    | SemanticSourceSelectorTimeSeriesWindowRef
    | SemanticSourceSelectorLakehouseVectorProjectionRef,
    Field(discriminator="kind"),
]


class SemanticVectorMetric(str, Enum):
    COSINE = "cosine"
    DOT_PRODUCT = "dot_product"
    EUCLIDEAN = "euclidean"


class SqlColumnRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_id: str
    column_id: str
    schema_id: str
    table_id: str


class TimeSeriesWindowRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    series_id: str
    source_revision: str
    window_end: str
    window_start: str
