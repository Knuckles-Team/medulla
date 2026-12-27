//! Literal server refusal tokens observed at the wire boundary. New typed
//! handler errors should replace these literals while retaining their wire codes.

use crate::closed_error_codes;

closed_error_codes! {
    /// Existing server refusal vocabulary pending typed handler migration.
    pub enum ServerErrorCode {
        AbortedAtomicGraphBatch => "ABORTED_ATOMIC_GRAPH_BATCH",
        /// MEDULLA-ORCH-VOCAB-R006.5: a graph template's topology facts break a publish shape rule.
        TopologyShapeInvalid => "TOPOLOGY_SHAPE_INVALID",
        AlertEnvelopeInvalid => "ALERT_ENVELOPE_INVALID",
        AlertRevisionConflict => "ALERT_REVISION_CONFLICT",
        ActionCriterionFailed => "ACTION_CRITERION_FAILED",
        ActionMissingParameter => "ACTION_MISSING_PARAMETER",
        ActionNotRegistered => "ACTION_NOT_REGISTERED",
        ActionParameterTypeMismatch => "ACTION_PARAMETER_TYPE_MISMATCH",
        ActionSpecInvalid => "ACTION_SPEC_INVALID",
        ActionUnknownParameter => "ACTION_UNKNOWN_PARAMETER",
        ActionWriteBackUnattached => "ACTION_WRITE_BACK_UNATTACHED",
        AnomalyResourceRequired => "ANOMALY_RESOURCE_REQUIRED",
        InvalidSchedule => "INVALID_SCHEDULE",
        ScheduleExists => "SCHEDULE_EXISTS",
        ScheduleNotFound => "SCHEDULE_NOT_FOUND",
        ScheduleNotOwner => "SCHEDULE_NOT_OWNER",
        ArchiveDigestMismatch => "ARCHIVE_DIGEST_MISMATCH",
        ArchiveMissing => "ARCHIVE_MISSING",
        /// A check of a served backup or restore failed (MEDULLA-DURABLE-KERNEL-R862.11).
        BackupRefused => "BACKUP_REFUSED",
        /// A graph is not moved between shards while a backup runs (MEDULLA-DURABLE-KERNEL-R862.10.1).
        BackupRunning => "BACKUP_RUNNING",
        /// An engine on a restored store hands out no work before its release
        /// (MEDULLA-DURABLE-KERNEL-R862.20).
        EngineHeld => "ENGINE_HELD",
        /// The release of a held engine has to name the time before which outbox rows are left out,
        /// because the record of an earlier release is lost (MEDULLA-DURABLE-KERNEL-R862.21).
        DropBeforeRequired => "DROP_BEFORE_REQUIRED",
        /// A read met a graph whose durable material is only partly in memory (MEDULLA-OBSERVE-R001.1).
        PartialMaterialization => "PARTIAL_MATERIALIZATION",
        /// The stored rows of a graph could not be loaded (MEDULLA-DURABLE-KERNEL-R862.14).
        GraphUnreadable => "GRAPH_UNREADABLE",
        /// One stored row that a write needs can not be read; the text names it
        /// (MEDULLA-DURABLE-KERNEL-R028.2.3).
        StoredRowUnreadable => "STORED_ROW_UNREADABLE",
        /// MEDULLA-INCREMENTAL-VIEWS-R016.1: a fenced recompute whose expected source graph
        /// version no longer matches the durable projection watermark (or the authoritative
        /// graph version); a late recompute is refused rather than overwriting a newer
        /// invalidation.
        StaleRecomputeFence => "STALE_RECOMPUTE_FENCE",
        /// MEDULLA-OBSERVE-R005.1: a guarded loop saw the same cursor `observe.progress_idle_limit` times in a row.
        NoProgress => "NO_PROGRESS",
        /// MEDULLA-FEDERATED-QUERY-R078.3: the caller scope cannot bind to the plan.
        PlanScopeInvalid => "PLAN_SCOPE_INVALID",
        /// MEDULLA-FEDERATED-QUERY-R078.4: the caller has no verified tenant; the
        /// statement is refused before any read.
        PlanScopeUnverified => "PLAN_SCOPE_UNVERIFIED",
        /// MEDULLA-FEDERATED-QUERY-R078.7: the requested company-context category's class is
        /// not declared in the snapshot's composed schema.
        CompanyMappingMissing => "COMPANY_MAPPING_MISSING",
        /// MEDULLA-FEDERATED-QUERY-R078.7: the snapshot revision is older than the retained
        /// version commit log (or the log was reset), so its commit instant is unknown and a
        /// time-bounded read refuses instead of using the wall clock.
        SnapshotTimeUnknown => "SNAPSHOT_TIME_UNKNOWN",
        /// MEDULLA-FEDERATED-QUERY-R091.4: a plan-evolution candidate returned a different
        /// result than the baseline; it reverts and the baseline stays in force.
        PlanResultMismatch => "PLAN_RESULT_MISMATCH",
        /// MEDULLA-FEDERATED-QUERY-R091.4: the authority a plan shape was captured under
        /// no longer resolves; the shape is skipped and its kept plan dropped.
        PlanAuthorityExpired => "PLAN_AUTHORITY_EXPIRED",
        RunAdmissionUnavailable => "RUN_ADMISSION_UNAVAILABLE",
        /// A catalog node is typed with a class that is not under `cat:Asset` (MEDULLA-TYPED-PACKS-R108.4).
        AssetClassOrphan => "ASSET_CLASS_ORPHAN",
        AstInputInvalid => "AST_INPUT_INVALID",
        AstInputLimit => "AST_INPUT_LIMIT",
        AttachPackClusterUnavailable => "ATTACH_PACK_CLUSTER_UNAVAILABLE",
        AttachPackHeadNotVisible => "ATTACH_PACK_HEAD_NOT_VISIBLE",
        AttachPackHeadUnavailable => "ATTACH_PACK_HEAD_UNAVAILABLE",
        AttachPackSchemaAmbiguous => "ATTACH_PACK_SCHEMA_AMBIGUOUS",
        AttachPackSchemaInvalid => "ATTACH_PACK_SCHEMA_INVALID",
        AttachPackSchemaTooLarge => "ATTACH_PACK_SCHEMA_TOO_LARGE",
        AttachPackSchemaUnavailable => "ATTACH_PACK_SCHEMA_UNAVAILABLE",
        AttributionInputInvalid => "ATTRIBUTION_INPUT_INVALID",
        AttributionWeightsInvalid => "ATTRIBUTION_WEIGHTS_INVALID",
        AuditClassRequired => "AUDIT_CLASS_REQUIRED",
        AuditClassUnknown => "AUDIT_CLASS_UNKNOWN",
        AuditFieldsInvalid => "AUDIT_FIELDS_INVALID",
        AuditIdempotencyConflict => "AUDIT_IDEMPOTENCY_CONFLICT",
        AuditReservationMismatch => "AUDIT_RESERVATION_MISMATCH",
        AuditReservationRequired => "AUDIT_RESERVATION_REQUIRED",
        AuditUnavailable => "AUDIT_UNAVAILABLE",
        AuditWriterUnavailable => "AUDIT_WRITER_UNAVAILABLE",
        AuthenticationRequired => "AUTHENTICATION_REQUIRED",
        /// A catalog person field carries a marking the writer does not hold (MEDULLA-TYPED-PACKS-R108.4).
        FieldMarked => "FIELD_MARKED",
        BodyDigestMismatch => "BODY_DIGEST_MISMATCH",
        BranchBaseUnknown => "BRANCH_BASE_UNKNOWN",
        BranchDeleted => "BRANCH_DELETED",
        BranchExists => "BRANCH_EXISTS",
        BranchNameInvalid => "BRANCH_NAME_INVALID",
        BranchNameReserved => "BRANCH_NAME_RESERVED",
        /// MEDULLA-BRANCH-MERGE-R003: two heads with no shared commit; the engine never invents a base.
        BranchNoCommonAncestor => "BRANCH_NO_COMMON_ANCESTOR",
        /// MEDULLA-BRANCH-MERGE-R003/R007: the target head is not the head the merge was planned against.
        MergeTargetStale => "MERGE_TARGET_STALE",
        /// MEDULLA-BRANCH-MERGE-R007: the merge actor is not a known principal.
        MergeActorUnknown => "MERGE_ACTOR_UNKNOWN",
        /// MEDULLA-BRANCH-MERGE-R007: a branch carries a payload method the merge cannot fold into rows; nothing is published.
        BranchPayloadUnreplayable => "BRANCH_PAYLOAD_UNREPLAYABLE",
        /// MEDULLA-BRANCH-MERGE-R004: an adopted entity failed validation; the whole merge refuses.
        MergeAdoptionInvalid => "MERGE_ADOPTION_INVALID",
        /// MEDULLA-BRANCH-MERGE-R005: a conflict side has no readable evidence; an open-conflict code, not a merge refusal.
        ConflictEvidenceMissing => "CONFLICT_EVIDENCE_MISSING",
        /// MEDULLA-BRANCH-MERGE-R005: this build has no conflict decider; nothing is merged.
        ConflictDeciderMissing => "CONFLICT_DECIDER_MISSING",
        /// MEDULLA-BRANCH-MERGE-R005: the conflict family has no feature schema and could not publish it; nothing is merged.
        ConflictSchemaMissing => "CONFLICT_SCHEMA_MISSING",
        BranchTenantDenied => "BRANCH_TENANT_DENIED",
        BranchUnknown => "BRANCH_UNKNOWN",
        BranchVersionNotOnChain => "BRANCH_VERSION_NOT_ON_CHAIN",
        BranchWriteInvalid => "BRANCH_WRITE_INVALID",
        BasisPolicyUnsupported => "BASIS_POLICY_UNSUPPORTED",
        // MEDULLA-FINANCE-PRIMITIVES-R005.3.4: the served performance method.
        AccountBindingUnverified => "ACCOUNT_BINDING_UNVERIFIED",
        BenchmarkUnknown => "BENCHMARK_UNKNOWN",
        RangeUnsupported => "RANGE_UNSUPPORTED",
        BlobDigestMismatch => "BLOB_DIGEST_MISMATCH",
        BlobNotFound => "BLOB_NOT_FOUND",
        BlobTooLarge => "BLOB_TOO_LARGE",
        // MEDULLA-DURABLE-KERNEL-R877.3: the knowledge bundle refusals.
        BundleDigestMismatch => "BUNDLE_DIGEST_MISMATCH",
        BundleVersionUnsupported => "BUNDLE_VERSION_UNSUPPORTED",
        BundleTooLarge => "BUNDLE_TOO_LARGE",
        BundleGraphExists => "BUNDLE_GRAPH_EXISTS",
        BundleEmbeddingModelUnknown => "BUNDLE_EMBEDDING_MODEL_UNKNOWN",
        ChangesetEmpty => "CHANGESET_EMPTY",
        ChangesetInvalid => "CHANGESET_INVALID",
        /// MEDULLA-SDLC-R012.3: a changeset names no requirement ID and is not a chore.
        ChangesetRequirementMissing => "CHANGESET_REQUIREMENT_MISSING",
        ChangesetParentNotOnBranch => "CHANGESET_PARENT_NOT_ON_BRANCH",
        MergeBlobUnreadable => "MERGE_BLOB_UNREADABLE",
        /// MEDULLA-SDLC-R012.6: a requirement row is edited by two open changesets.
        RequirementEditConflict => "REQUIREMENT_EDIT_CONFLICT",
        SourceConflict => "SOURCE_CONFLICT",
        RevisionNotOnChain => "REVISION_NOT_ON_CHAIN",
        /// MEDULLA-SCM-R010: a git object graph that cannot be imported or exported.
        GitGraphMalformed => "GIT_GRAPH_MALFORMED",
        /// MEDULLA-SCM-R010: a tree entry mode outside the four git file modes.
        GitModeUnsupported => "GIT_MODE_UNSUPPORTED",
        /// MEDULLA-SCM-R010: a tree, blob or side pack could not be read for an export.
        GitExportTreeReadFailed => "GIT_EXPORT_TREE_READ_FAILED",
        /// MEDULLA-SCM-R005: the history index row of the branch head is absent, of another version, or names another commit.
        HistoryIndexStale => "HISTORY_INDEX_STALE",
        /// MEDULLA-SCM-R005.2: the blamed file is binary.
        BlameBinary => "BLAME_BINARY",
        /// MEDULLA-SCM-R005.2: the blamed file has more lines than the blame index holds.
        BlameFileTooLarge => "BLAME_FILE_TOO_LARGE",
        /// MEDULLA-SCM-R012: an agent request that names no run.
        AgentRunTraceMissing => "AGENT_RUN_TRACE_MISSING",
        /// MEDULLA-SCM-R012: a run id that names no run-trace node the caller can read.
        RunTraceUnknown => "RUN_TRACE_UNKNOWN",
        /// MEDULLA-SCM-R007: a read of a path no read grant covers.
        PathReadDenied => "PATH_READ_DENIED",
        /// MEDULLA-SCM-R007: a write to a path no write grant covers.
        PathWriteDenied => "PATH_WRITE_DENIED",
        /// MEDULLA-SCM-R007: a path grant request out of bounds.
        PathGrantInvalid => "PATH_GRANT_INVALID",
        /// MEDULLA-MEDIA-VOCAB-R657.1: a media put with no bytes or a media type that is not `type/subtype`.
        MediaInvalid => "MEDIA_INVALID",
        /// MEDULLA-MEDIA-VOCAB-R657.1: a media put over the `media.max_bytes` knob.
        MediaTooLarge => "MEDIA_TOO_LARGE",
        /// MEDULLA-MEDIA-VOCAB-R657.2: a media digest the caller's tenant does not hold.
        MediaNotFound => "MEDIA_NOT_FOUND",
        /// MEDULLA-UNIFIED-DATA-PLANE-R798: a media record needs a store that is encrypted from its first start.
        ModalityDataKeyRequired => "MODALITY_DATA_KEY_REQUIRED",
        /// MEDULLA-SCM-R005.2: the blamed path is deleted or has no blame row at the revision.
        BlamePathAbsent => "BLAME_PATH_ABSENT",
        Busy => "BUSY",
        BusFieldTooLarge => "BUS_FIELD_TOO_LARGE",
        BusRosterFull => "BUS_ROSTER_FULL",
        BusScopeRequired => "BUS_SCOPE_REQUIRED",
        BoundaryMappingUnknown => "BOUNDARY_MAPPING_UNKNOWN",
        BusSessionForeign => "BUS_SESSION_FOREIGN",
        Cancelled => "CANCELLED",
        /// A graph holds as many open capacity leases as it may. The request is retryable: a release
        /// or an expiry makes room (MEDULLA-PLACEMENT-R786.13).
        CapacityLeasesFull => "CAPACITY_LEASES_FULL",
        CapacityUnavailable => "CAPACITY_UNAVAILABLE",
        /// MEDULLA-PLACEMENT-R004.4: a job whose required heavy capability no host declares.
        NoCapableHost => "NO_CAPABLE_HOST",
        ChangeBatchTooLarge => "CHANGE_BATCH_TOO_LARGE",
        ChangeBatchUnavailableUnderPlacement => "CHANGE_BATCH_UNAVAILABLE_UNDER_PLACEMENT",
        ChunkConfigInvalid => "CHUNK_CONFIG_INVALID",
        /// MEDULLA-INGEST-WORKER-R920.5: one list item, table row or code block over `ingest.chunk_hard_max_bytes`.
        ChunkUnitTooLarge => "CHUNK_UNIT_TOO_LARGE",
        CommitQueueFull => "COMMIT_QUEUE_FULL",
        /// MEDULLA-INGEST-WORKER-R922.4: a derived batch for an absent document, another tenant's document or a different file digest.
        DerivedDocumentUnknown => "DERIVED_DOCUMENT_UNKNOWN",
        /// MEDULLA-INGEST-WORKER-R922.4: a derived item whose unit the document did not list.
        DerivedUnitUnknown => "DERIVED_UNIT_UNKNOWN",
        /// MEDULLA-INGEST-WORKER-R922.4: a derived item with no named model.
        DerivedProvenanceMissing => "DERIVED_PROVENANCE_MISSING",
        /// MEDULLA-OBJECT-STORAGE-BACKEND-R003: the local copy of a graph is ahead of the
        /// object-store root's `HEAD`; the open refuses and nothing is purged.
        ObjectLocalAhead => "OBJECT_LOCAL_AHEAD",
        /// MEDULLA-OBJECT-STORAGE-BACKEND-R003: a commit lost the root's `HEAD` fence; the
        /// commit fails before the ack and its local write rolls back.
        ObjectPublishStale => "OBJECT_PUBLISH_STALE",
        /// MEDULLA-OBJECT-STORAGE-BACKEND-R003: a drain or maintenance write touched a graph
        /// with no catalog row on a shard with a publisher attached; it has no identity to
        /// publish under, so the write refuses.
        ObjectGraphIdentityMissing => "OBJECT_GRAPH_IDENTITY_MISSING",
        /// MEDULLA-OBJECT-STORAGE-BACKEND-R003: a restore from the object root met a graph
        /// whose values are sealed under an encryption key this store does not hold; it
        /// refuses before anything is registered or written.
        ObjectSealKeyMissing => "OBJECT_SEAL_KEY_MISSING",
        ConversationConflict => "CONVERSATION_CONFLICT",
        CitationOutsideText => "CITATION_OUTSIDE_TEXT",
        ClaimPaced => "CLAIM_PACED",
        /// A release withdraws a class that stored data still names (MEDULLA-TYPED-PACKS-R107.4).
        ClassInUse => "CLASS_IN_USE",
        PriorityOutOfRange => "PRIORITY_OUT_OF_RANGE",
        ClientSessionPrincipalMismatch => "CLIENT_SESSION_PRINCIPAL_MISMATCH",
        ClusterConfigurationInvalid => "CLUSTER_CONFIGURATION_INVALID",
        ClusterDiscoveryIncomplete => "CLUSTER_DISCOVERY_INCOMPLETE",
        ClusterDiscoveryInvalid => "CLUSTER_DISCOVERY_INVALID",
        ClusterDiscoveryLimit => "CLUSTER_DISCOVERY_LIMIT",
        ClusterDiscoveryUnavailable => "CLUSTER_DISCOVERY_UNAVAILABLE",
        ClusterMutationUnavailable => "CLUSTER_MUTATION_UNAVAILABLE",
        ConceptPathDuplicateAlias => "CONCEPT_PATH_DUPLICATE_ALIAS",
        ConceptPathIriConflict => "CONCEPT_PATH_IRI_CONFLICT",
        ConceptPathMalformed => "CONCEPT_PATH_MALFORMED",
        ConceptPathParentConflict => "CONCEPT_PATH_PARENT_CONFLICT",
        ConceptPathStaleRevision => "CONCEPT_PATH_STALE_REVISION",
        /// A release breaks the active contract and waits behind a change request (MEDULLA-TYPED-PACKS-R107.4).
        ContractBreakPending => "CONTRACT_BREAK_PENDING",
        /// The change request of this breaking release was rejected, so it is not held again (MEDULLA-TYPED-PACKS-R107.4).
        ContractBreakRejected => "CONTRACT_BREAK_REJECTED",
        CopyCapabilityMissing => "COPY_CAPABILITY_MISSING",
        CopyRowCapExceeded => "COPY_ROW_CAP_EXCEEDED",
        CrosswalkCategoryConflict => "CROSSWALK_CATEGORY_CONFLICT",
        CrosswalkConflict => "CROSSWALK_CONFLICT",
        CrosswalkEvidenceInvalid => "CROSSWALK_EVIDENCE_INVALID",
        CrosswalkLimitExceeded => "CROSSWALK_LIMIT_EXCEEDED",
        CrosswalkRevisionMismatch => "CROSSWALK_REVISION_MISMATCH",
        CrosswalkSourceOutOfScope => "CROSSWALK_SOURCE_OUT_OF_SCOPE",
        CrosswalkSourceUnknown => "CROSSWALK_SOURCE_UNKNOWN",
        CrosswalkTargetUnknown => "CROSSWALK_TARGET_UNKNOWN",
        DiscoveryContractWriteFailed => "DISCOVERY_CONTRACT_WRITE_FAILED",
        DiscoveryUnreachable => "DISCOVERY_UNREACHABLE",
        NutrientIdUnmapped => "NUTRIENT_ID_UNMAPPED",
        /// The tenant has no such revision of the component (MEDULLA-TYPED-PACKS-R094.2).
        ComponentRevisionUnknown => "COMPONENT_REVISION_UNKNOWN",
        /// A blueprint import envelope is malformed: a digest, a pin, the media type, the tenant or the base revision disagrees with the body or the request (MEDULLA-TYPED-PACKS-R094.3).
        BlueprintMalformed => "BLUEPRINT_MALFORMED",
        /// A blueprint import changes the component id, kind, provenance or tenant of its base revision (MEDULLA-TYPED-PACKS-R094.3).
        BlueprintIdentityChanged => "BLUEPRINT_IDENTITY_CHANGED",
        /// A source-effect digest is not SHA-256 lowercase hex (MEDULLA-TYPED-PACKS-R094.8).
        ReceiptDigestInvalid => "RECEIPT_DIGEST_INVALID",
        /// The receipt digest is already recorded with other bytes (MEDULLA-TYPED-PACKS-R094.8).
        ReceiptDigestReused => "RECEIPT_DIGEST_REUSED",
        /// The component has no such revision to record a receipt on (MEDULLA-TYPED-PACKS-R094.8).
        ReceiptRevisionUnknown => "RECEIPT_REVISION_UNKNOWN",
        /// A value breaks its declared value type (MEDULLA-TYPED-PACKS-R650.4).
        ValueConstraintViolated => "VALUE_CONSTRAINT_VIOLATED",
        /// A node has more links than a link type's cap (MEDULLA-TYPED-PACKS-R650.4).
        LinkCardinalityExceeded => "LINK_CARDINALITY_EXCEEDED",
        /// A class declares an interface and lacks a required member (MEDULLA-TYPED-PACKS-R650.4).
        InterfaceUnimplemented => "INTERFACE_UNIMPLEMENTED",
        ComponentBodyUnavailable => "COMPONENT_BODY_UNAVAILABLE",
        ComponentWithdrawn => "COMPONENT_WITHDRAWN",
        MemsyncContentMalformed => "MEMSYNC_CONTENT_MALFORMED",
        MemsyncContentTooLarge => "MEMSYNC_CONTENT_TOO_LARGE",
        MemsyncCursorExpired => "MEMSYNC_CURSOR_EXPIRED",
        MemsyncCursorInvalid => "MEMSYNC_CURSOR_INVALID",
        MemsyncDigestMismatch => "MEMSYNC_DIGEST_MISMATCH",
        MemsyncIncarnationExpired => "MEMSYNC_INCARNATION_EXPIRED",
        MemsyncNotAvailable => "MEMSYNC_NOT_AVAILABLE",
        MemsyncRetentionExhausted => "MEMSYNC_RETENTION_EXHAUSTED",
        /// MEDULLA-DURABLE-KERNEL-R700.4: a retention policy declares no hold check.
        RetentionHoldCheckRequired => "RETENTION_HOLD_CHECK_REQUIRED",
        /// MEDULLA-DURABLE-KERNEL-R700.4: a retention policy has zero age or an out-of-range batch.
        RetentionPolicyInvalid => "RETENTION_POLICY_INVALID",
        MemsyncStorageUnavailable => "MEMSYNC_STORAGE_UNAVAILABLE",
        MemsyncVersionMalformed => "MEMSYNC_VERSION_MALFORMED",
        /// A plan view has an op with no incremental form, so it recomputes (MEDULLA-INCREMENTAL-VIEWS-R005.5).
        MatviewNotIncremental => "MATVIEW_NOT_INCREMENTAL",
        DelegationUnknown => "DELEGATION_UNKNOWN",
        /// MEDULLA-IDENTITY-R742: a WorkItem names an agent-run delegation that is revoked,
        /// expired, or whose principal no longer holds its operations.
        DelegationInvalid => "DELEGATION_INVALID",
        /// MEDULLA-IDENTITY-R742.5: a run names an approval that is decided, ended, unknown or of
        /// another run to move the end of its delegation.
        ApprovalNotOpen => "APPROVAL_NOT_OPEN",
        // MEDULLA-DECISION-ENGINE-R134.111.28: the start of a step of a bound plan.
        PlanNotBound => "PLAN_NOT_BOUND",
        PlanDigestChanged => "PLAN_DIGEST_CHANGED",
        PlanStepUnknown => "PLAN_STEP_UNKNOWN",
        /// MEDULLA-IDENTITY-R763.3: a claim names a submitter who did not submit the item.
        WorkItemSubmitterMismatch => "WORK_ITEM_SUBMITTER_MISMATCH",
        /// An act needs the lease of a WorkItem that another caller claimed
        /// (MEDULLA-IDENTITY-R760.41).
        LeaseHeldByAnother => "LEASE_HELD_BY_ANOTHER",
        /// An act needs a WorkItem that has ended (MEDULLA-DURABLE-KERNEL-R028.1.8).
        WorkItemNotTerminal => "WORK_ITEM_NOT_TERMINAL",
        // MEDULLA-IDENTITY-R704.2: the refusal reasons of a resource access decision.
        ResourceUnknown => "RESOURCE_UNKNOWN",
        ResourceGrantMissing => "RESOURCE_GRANT_MISSING",
        GrantExpired => "GRANT_EXPIRED",
        // MEDULLA-UNIFIED-DATA-PLANE-R651.4: the DocumentDelete refusals.
        CascadeTooLarge => "CASCADE_TOO_LARGE",
        DocumentDeleteUnavailable => "DOCUMENT_DELETE_UNAVAILABLE",
        DocumentHasReferences => "DOCUMENT_HAS_REFERENCES",
        DocumentNotFound => "DOCUMENT_NOT_FOUND",
        /// MEDULLA-REPO-INGEST-R652.4: a document above `SchedulerConfig.document_max_bytes`.
        DocumentTooLarge => "DOCUMENT_TOO_LARGE",
        /// MEDULLA-REPO-INGEST-R652.4: a section tree `verify_section_tree` does not call valid.
        SectionTreeInvalid => "SECTION_TREE_INVALID",
        // MEDULLA-DECISION-ENGINE-R153.4: the ReadSpan refusals.
        // MEDULLA-CQ-ORCH-R705.8: the architecture exchange refusals.
        ArchimateDocMalformed => "ARCHIMATE_DOC_MALFORMED",
        ArchimateDocEntityRefused => "ARCHIMATE_DOC_ENTITY_REFUSED",
        ArchimateDocTooLarge => "ARCHIMATE_DOC_TOO_LARGE",
        ArchimateNamespaceUnknown => "ARCHIMATE_NAMESPACE_UNKNOWN",
        ArchimateRelationshipInvalid => "ARCHIMATE_RELATIONSHIP_INVALID",
        ArchimateVersionMismatch => "ARCHIMATE_VERSION_MISMATCH",
        // MEDULLA-SRC-AUTH-R012.7: the source sync refusals.
        SyncSourceNotSecondary => "SYNC_SOURCE_NOT_SECONDARY",
        SyncNoSystemOfRecord => "SYNC_NO_SYSTEM_OF_RECORD",
        SyncAdapterMissing => "SYNC_ADAPTER_MISSING",
        SyncDirectionRefused => "SYNC_DIRECTION_REFUSED",
        // MEDULLA-SRC-AUTH-R801: the policy source binding refusals.
        PolicySourceDigestMismatch => "POLICY_SOURCE_DIGEST_MISMATCH",
        PolicySourceStale => "POLICY_SOURCE_STALE",
        PolicySourceUnreviewed => "POLICY_SOURCE_UNREVIEWED",
        // MEDULLA-CQ-ORCH-R010.3: the ArchitectureView refusals.
        ViewNoSupportingSource => "VIEW_NO_SUPPORTING_SOURCE",
        ViewUnknownRepository => "VIEW_UNKNOWN_REPOSITORY",
        ViewStaleRevision => "VIEW_STALE_REVISION",
        ViewTooLarge => "VIEW_TOO_LARGE",
        SpanInverted => "SPAN_INVERTED",
        SpanOutOfBounds => "SPAN_OUT_OF_BOUNDS",
        SpanTooLarge => "SPAN_TOO_LARGE",
        TocMissing => "TOC_MISSING",
        // MEDULLA-DURABLE-KERNEL-R043.100.3: the change-feed cursor refusals.
        CursorExpired => "CURSOR_EXPIRED",
        AuthorizationChanged => "AUTHORIZATION_CHANGED",
        GraphIncarnationStale => "GRAPH_INCARNATION_STALE",
        // MEDULLA-UNIFIED-DATA-PLANE-R026.4: graph-backed relational projections.
        /// A projection read names a mapping revision that is not approved, or no mapping at all.
        ProjectionMappingUnapproved => "PROJECTION_MAPPING_UNAPPROVED",
        /// A projection read names a mapping revision a newer revision has replaced.
        ProjectionMappingStale => "PROJECTION_MAPPING_STALE",
        /// A projection read is not the verified caller's own, or reads a mapping it cannot see.
        ProjectionAccessDenied => "PROJECTION_ACCESS_DENIED",
        /// A write statement on a projected table; projections are read only.
        ProjectionReadOnly => "PROJECTION_READ_ONLY",
        /// A SPARQL update by a caller without write access to a graph it names (MEDULLA-FEDERATED-QUERY-R707.4).
        SparqlUpdateForbidden => "SPARQL_UPDATE_FORBIDDEN",
        /// A guarded SPARQL update whose planned graph moved before it committed; the caller retries and the retry replans (MEDULLA-FEDERATED-QUERY-R749.1).
        SparqlUpdateBaseStale => "SPARQL_UPDATE_BASE_STALE",
        /// A SPARQL update holds a `LOAD`: the engine reads no remote data in an update
        /// (MEDULLA-FEDERATED-QUERY-R707.7).
        SparqlLoadSourceNotAllowed => "SPARQL_LOAD_SOURCE_NOT_ALLOWED",
        /// A graph write names a media type that is none of the six RDF media types (MEDULLA-FEDERATED-QUERY-R740.1).
        RdfMediaTypeUnsupported => "RDF_MEDIA_TYPE_UNSUPPORTED",
        /// A graph write body does not parse as its media type (MEDULLA-FEDERATED-QUERY-R740.1).
        RdfParseFailed => "RDF_PARSE_FAILED",
        /// A quad of a graph write names a graph other than the default graph and the target graph (MEDULLA-FEDERATED-QUERY-R740.1).
        RdfDatasetGraphMismatch => "RDF_DATASET_GRAPH_MISMATCH",
        /// A graph write body holds more than 1,000,000 triples (MEDULLA-FEDERATED-QUERY-R740.1).
        RdfBodyTooLarge => "RDF_BODY_TOO_LARGE",
        /// An update key is blank, over 256 bytes or holds a control character (MEDULLA-CONTRACT-R072.1).
        IdempotencyKeyInvalid => "IDEMPOTENCY_KEY_INVALID",
        /// An update key was already used, inside its retention window, by a different update text (MEDULLA-CONTRACT-R072.1).
        IdempotencyKeyReused => "IDEMPOTENCY_KEY_REUSED",
        /// A staged graph commit holds more bytes than the knob `graph.staged_commit_max_bytes` allows (MEDULLA-DURABLE-KERNEL-R879.1).
        StagedCommitTooLarge => "STAGED_COMMIT_TOO_LARGE",
        /// A staged commit writes the graph. This write changed nothing and may come again after the
        /// time in the text (MEDULLA-FEDERATED-QUERY-R747.10).
        GraphImporting => "GRAPH_IMPORTING",
        /// A step of a query would hold more than the knob `sparql.read_max_bytes` allows (MEDULLA-FEDERATED-QUERY-R768.4).
        SparqlReadTooLarge => "SPARQL_READ_TOO_LARGE",
        /// A query text nests deeper or joins more parts than the knobs `query.nesting_limit` and `query.chain_limit` allow (MEDULLA-FEDERATED-QUERY-R769).
        QueryTooComplex => "QUERY_TOO_COMPLEX",
        /// A graph algorithm is asked for more work than the `graph.*` knobs allow (MEDULLA-FEDERATED-QUERY-R770).
        AlgorithmLimitExceeded => "ALGORITHM_LIMIT_EXCEEDED",
        /// A staged graph commit over the single-write budget was submitted to a clustered deployment (MEDULLA-DURABLE-KERNEL-R879.4).
        RdfBulkCommitClusteredUnsupported => "RDF_BULK_COMMIT_CLUSTERED_UNSUPPORTED",
        /// A staged graph commit over the single-write budget was submitted to a shard that publishes its commits (MEDULLA-DURABLE-KERNEL-R879.4).
        RdfBulkCommitBackendUnsupported => "RDF_BULK_COMMIT_BACKEND_UNSUPPORTED",
        /// A served SPARQL query names more distinct graphs than the dataset knob allows (MEDULLA-FEDERATED-QUERY-R746.1).
        SparqlDatasetLimitExceeded => "SPARQL_DATASET_LIMIT_EXCEEDED",
        /// The graphs of a served SPARQL dataset kept committing while they were read, so no single registry state could be read; the request is retryable (MEDULLA-FEDERATED-QUERY-R746.2).
        SparqlDatasetSnapshotUnstable => "SPARQL_DATASET_SNAPSHOT_UNSTABLE",
        /// A stage chunk or commit names a stage the caller does not hold (MEDULLA-FEDERATED-QUERY-R747.1).
        RdfStageNotFound => "RDF_STAGE_NOT_FOUND",
        /// A stage chunk's `seq` or a commit's `chunk_count` differs from the chunks held (MEDULLA-FEDERATED-QUERY-R747.1).
        RdfStageSequenceGap => "RDF_STAGE_SEQUENCE_GAP",
        /// A commit's SHA-256 differs from the digest of the chunks held (MEDULLA-FEDERATED-QUERY-R747.1).
        RdfStageDigestMismatch => "RDF_STAGE_DIGEST_MISMATCH",
        /// A stage event that is not legal in the stage's state (MEDULLA-FEDERATED-QUERY-R747.1).
        RdfStageStateIllegal => "RDF_STAGE_STATE_ILLEGAL",
        /// The disk of the engine has no room for the commit of a stage; nothing was written (MEDULLA-FEDERATED-QUERY-R747.6).
        RdfStageNoSpace => "RDF_STAGE_NO_SPACE",
        // MEDULLA-DURABLE-KERNEL-R038.3: a namespace declaration refusal.
        DurabilityClassMismatch => "DURABILITY_CLASS_MISMATCH",
        DurabilityClassUnknown => "DURABILITY_CLASS_UNKNOWN",
        // MEDULLA-DURABLE-KERNEL-R038.100: a deployment profile this engine does not serve.
        DeploymentProfileUnknown => "DEPLOYMENT_PROFILE_UNKNOWN",
        DocumentPropertiesInvalid => "DOCUMENT_PROPERTIES_INVALID",
        DocumentTextMissing => "DOCUMENT_TEXT_MISSING",
        // MEDULLA-DECISION-ENGINE-R099.2: entity documents lowered to alignment claims.
        AlignmentNoMapping => "ALIGNMENT_NO_MAPPING",
        AlignmentAmbiguous => "ALIGNMENT_AMBIGUOUS",
        // MEDULLA-TYPED-PACKS-R097.700: the domain pack loader and run refusals.
        DomainPackIntegrityMismatch => "DOMAIN_PACK_INTEGRITY_MISMATCH",
        DomainPackInvalid => "DOMAIN_PACK_INVALID",
        DomainPackCaseFailed => "DOMAIN_PACK_CASE_FAILED",
        // MEDULLA-TYPED-PACKS-R097.701: a mapping that names no declared target, and a class absent from the pack.
        DomainPackMappingInvalid => "DOMAIN_PACK_MAPPING_INVALID",
        DomainPackClassUnknown => "DOMAIN_PACK_CLASS_UNKNOWN",
        // MEDULLA-SCM-R013.5: the seven refusals of a served symbol edit.
        EditBaseStale => "EDIT_BASE_STALE",
        EditOpsOverlap => "EDIT_OPS_OVERLAP",
        EditUnparseable => "EDIT_UNPARSEABLE",
        EditRoundtripMismatch => "EDIT_ROUNDTRIP_MISMATCH",
        EditSymbolUnknown => "EDIT_SYMBOL_UNKNOWN",
        EditNoOps => "EDIT_NO_OPS",
        EditBlobUnreadable => "EDIT_BLOB_UNREADABLE",
        EditChainBroken => "EDIT_CHAIN_BROKEN",
        EditSealed => "EDIT_SEALED",
        EcosystemDepthOutOfRange => "ECOSYSTEM_DEPTH_OUT_OF_RANGE",
        EcosystemPackageUnknown => "ECOSYSTEM_PACKAGE_UNKNOWN",
        DurableReadUnavailable => "DURABLE_READ_UNAVAILABLE",
        EmbeddingDimensionMismatch => "EMBEDDING_DIMENSION_MISMATCH",
        EmbeddingSpaceInvalid => "EMBEDDING_SPACE_INVALID",
        /// MEDULLA-FEDERATED-QUERY-R039.1.2: a query and target modality do not bind one embedding space.
        EmbeddingSpaceIncompatible => "EMBEDDING_SPACE_INCOMPATIBLE",
        /// MEDULLA-FEDERATED-QUERY-R039.1.3: no engine-local encoder is registered for the
        /// query modality in the request's embedding space.
        QueryEncoderUnavailable => "QUERY_ENCODER_UNAVAILABLE",
        /// MEDULLA-FEDERATED-QUERY-R077.5: a `NEAREST` read names a column with no semantic binding
        /// or no live generation.
        ColumnNotBound => "COLUMN_NOT_BOUND",
        /// MEDULLA-FEDERATED-QUERY-R077.5: the query vector or the live generation does not match
        /// the binding's model identity.
        SearchProbeModelMismatch => "SEARCH_PROBE_MODEL_MISMATCH",
        /// MEDULLA-FEDERATED-QUERY-R040.1.7: a retrieval constraint predicate is malformed or unsupported.
        ConstraintInvalid => "CONSTRAINT_INVALID",
        /// MEDULLA-FEDERATED-QUERY-R040.1.4: the constraints pin a graph revision other than the one the query reads.
        GraphRevisionStale => "GRAPH_REVISION_STALE",
        /// MEDULLA-FEDERATED-QUERY-R039: a ranked step asked for `k = 0` rows.
        RetrievalKInvalid => "RETRIEVAL_K_INVALID",
        /// MEDULLA-FEDERATED-QUERY-R040.1.4: the constraints pin a revision the query has nothing to compare against.
        ConstraintUnevaluable => "CONSTRAINT_UNEVALUABLE",
        /// MEDULLA-FEDERATED-QUERY-R040.1.7: a topic bound is out of range (`top_topics` zero, `min_weight` outside `[0, 1]`).
        TopicWeightInvalid => "TOPIC_WEIGHT_INVALID",
        /// MEDULLA-FEDERATED-QUERY-R705.4: feedback names a document the principal cannot read.
        FeedbackTargetHidden => "FEEDBACK_TARGET_HIDDEN",
        /// MEDULLA-FEDERATED-QUERY-R705.4: the principal already recorded `feedback.rate_limit_per_hour` events in the last hour.
        FeedbackRateLimit => "FEEDBACK_RATE_LIMIT",
        /// MEDULLA-FEDERATED-QUERY-R040.2.2: a topic result or a candidate vector is not in the retriever's embedding space.
        TopicSpaceMismatch => "TOPIC_SPACE_MISMATCH",
        /// MEDULLA-FEDERATED-QUERY-R040.2.4: the topic centroids describe another corpus revision than the current one.
        TopicCorpusStale => "TOPIC_CORPUS_STALE",
        /// MEDULLA-FEDERATED-QUERY-R040.2.4: the topic backend holds no topic evidence to fuse.
        TopicBackendUnavailable => "TOPIC_BACKEND_UNAVAILABLE",
        /// MEDULLA-FEDERATED-QUERY-R040.2.7: a candidate has no stored embedding or no assignment for a kept topic.
        TopicAssignmentMissing => "TOPIC_ASSIGNMENT_MISSING",
        /// MEDULLA-FEDERATED-QUERY-R040.2.7: two assignments share one document and topic.
        TopicAssignmentDuplicate => "TOPIC_ASSIGNMENT_DUPLICATE",
        /// MEDULLA-FEDERATED-QUERY-R040.2.7: a document's stored vector predates its current content.
        TopicAssignmentStale => "TOPIC_ASSIGNMENT_STALE",
        EmbeddingUnavailable => "EMBEDDING_UNAVAILABLE",
        EnrichmentUnavailable => "ENRICHMENT_UNAVAILABLE",
        EvictionUnconfirmed => "EVICTION_UNCONFIRMED",
        MalformedA2aAgentCard => "MALFORMED_A2A_AGENT_CARD",
        MalformedGuardrailRule => "MALFORMED_GUARDRAIL_RULE",
        /// Another connector of the tenant has this name in other letter case (MEDULLA-TYPED-PACKS-R106.27).
        ConnectorPackNameTaken => "CONNECTOR_PACK_NAME_TAKEN",
        ConnectorPackProjectionClusterUnavailable => "CONNECTOR_PACK_PROJECTION_CLUSTER_UNAVAILABLE",
        ConnectorPackProjectionFailed => "CONNECTOR_PACK_PROJECTION_FAILED",
        /// A nested prompt or tool schema removes, retypes or changes the required status of a field (MEDULLA-TYPED-PACKS-R001.100).
        PackSchemaIncompatible => "PACK_SCHEMA_INCOMPATIBLE",
        ConnectorPackProjectionSweepFailed => "CONNECTOR_PACK_PROJECTION_SWEEP_FAILED",
        ConnectorPackReconcileFailed => "CONNECTOR_PACK_RECONCILE_FAILED",
        ConnectorPackUnbound => "CONNECTOR_PACK_UNBOUND",
        /// A connector pack's access contract carries a publisher-set approval; only the operator approves a source (MEDULLA-FEDERATED-QUERY-R722.4).
        ContractApproval => "CONTRACT_APPROVAL",
        /// A connector pack's access contract carries a literal credential instead of a secret reference (MEDULLA-FEDERATED-QUERY-R722.4).
        ContractSecret => "CONTRACT_SECRET",
        /// A connector has no current conformance evidence: missing, expired, revoked or another tenant's (MEDULLA-TYPED-PACKS-R807).
        ConformanceEvidenceAbsent => "CONFORMANCE_EVIDENCE_ABSENT",
        ConnectorRelationshipUnavailable => "CONNECTOR_RELATIONSHIP_UNAVAILABLE",
        ConnectorSchemaMappingAmbiguous => "CONNECTOR_SCHEMA_MAPPING_AMBIGUOUS",
        ConnectorSchemaMappingInvalid => "CONNECTOR_SCHEMA_MAPPING_INVALID",
        ConnectorSchemaMappingUnavailable => "CONNECTOR_SCHEMA_MAPPING_UNAVAILABLE",
        ContextFactsBudgetZero => "CONTEXT_FACTS_BUDGET_ZERO",
        ContextFactsTooManyNodes => "CONTEXT_FACTS_TOO_MANY_NODES",
        ClusteringCancelled => "CLUSTERING_CANCELLED",
        ClusteringInputNotFinite => "CLUSTERING_INPUT_NOT_FINITE",
        ClusteringKExceedsRows => "CLUSTERING_K_EXCEEDS_ROWS",
        ClusteringKInvalid => "CLUSTERING_K_INVALID",
        ClusteringMemoryBudget => "CLUSTERING_MEMORY_BUDGET",
        ClusteringShapeInvalid => "CLUSTERING_SHAPE_INVALID",
        ClusteringStateIllegal => "CLUSTERING_STATE_ILLEGAL",
        ClusteringTooFewDistinct => "CLUSTERING_TOO_FEW_DISTINCT",
        ConceptIdMalformed => "CONCEPT_ID_MALFORMED",
        ConceptIdPathCollision => "CONCEPT_ID_PATH_COLLISION",
        ConceptLineageCycle => "CONCEPT_LINEAGE_CYCLE",
        ConceptLineageSelfEdge => "CONCEPT_LINEAGE_SELF_EDGE",
        ConceptLineageUnknownId => "CONCEPT_LINEAGE_UNKNOWN_ID",
        CorruptConnectorPack => "CORRUPT_CONNECTOR_PACK",
        CorruptDecisionArtifact => "CORRUPT_DECISION_ARTIFACT",
        CorruptDecisionRecord => "CORRUPT_DECISION_RECORD",
        CorruptMutationLedger => "CORRUPT_MUTATION_LEDGER",
        CorruptOutbox => "CORRUPT_OUTBOX",
        CorruptWriteBack => "CORRUPT_WRITE_BACK",
        CypherKeyInvalid => "CYPHER_KEY_INVALID",
        DebateRoundOutOfOrder => "DEBATE_ROUND_OUT_OF_ORDER",
        Decisions => "DECISIONS",
        DecisionLogTooLarge => "DECISION_LOG_TOO_LARGE",
        DescribeCursorInvalid => "DESCRIBE_CURSOR_INVALID",
        DescribeLimitInvalid => "DESCRIBE_LIMIT_INVALID",
        /// MEDULLA-OBSERVE-R006.1: `Introspect` limit is 0 or over 500.
        IntrospectLimitInvalid => "INTROSPECT_LIMIT_INVALID",
        /// MEDULLA-OBSERVE-R006.1: `Introspect` cursor is not a key of the section.
        IntrospectCursorInvalid => "INTROSPECT_CURSOR_INVALID",
        /// MEDULLA-OBSERVE-R010.1: a stack profile is already running; one runs at a time.
        ProfileBusy => "PROFILE_BUSY",
        /// MEDULLA-OBSERVE-R010.1: `Profile` seconds is 0 or over the profile maximum.
        ProfileDurationInvalid => "PROFILE_DURATION_INVALID",
        /// MEDULLA-OBSERVE-R010.1: this build or platform has no stack sampler.
        ProfileUnavailable => "PROFILE_UNAVAILABLE",
        DeltaWeightOverflow => "DELTA_WEIGHT_OVERFLOW",
        DerivedBoundMalformed => "DERIVED_BOUND_MALFORMED",
        DerivedOriginMissing => "DERIVED_ORIGIN_MISSING",
        DerivedWindowConflict => "DERIVED_WINDOW_CONFLICT",
        DerivedWriteUnauthorized => "DERIVED_WRITE_UNAUTHORIZED",
        ElevationActorUnstamped => "ELEVATION_ACTOR_UNSTAMPED",
        ElevationCollision => "ELEVATION_COLLISION",
        ElevationConflict => "ELEVATION_CONFLICT",
        ElevationDelegatedApprover => "ELEVATION_DELEGATED_APPROVER",
        ElevationDigestMismatch => "ELEVATION_DIGEST_MISMATCH",
        ElevationInvalid => "ELEVATION_INVALID",
        EdgeAlreadyClosed => "EDGE_ALREADY_CLOSED",
        EdgeNotFound => "EDGE_NOT_FOUND",
        /// MEDULLA-ORCH-VOCAB-R010.100: a pinned prompt or metric window digest differs from the stored one.
        EvolutionDigestMismatch => "EVOLUTION_DIGEST_MISMATCH",
        /// MEDULLA-ORCH-VOCAB-R010.100: the proposal, prompt or metric window revision is not held.
        EvolutionRevisionUnknown => "EVOLUTION_REVISION_UNKNOWN",
        /// MEDULLA-ORCH-VOCAB-R010.100: the stored metric window is newer than the one asked for.
        EvolutionWindowStale => "EVOLUTION_WINDOW_STALE",
        ElevationLedgerFull => "ELEVATION_LEDGER_FULL",
        ElevationNotApprover => "ELEVATION_NOT_APPROVER",
        ElevationNotFound => "ELEVATION_NOT_FOUND",
        ElevationNotParty => "ELEVATION_NOT_PARTY",
        ElevationReservedGraph => "ELEVATION_RESERVED_GRAPH",
        ElevationSelfApproval => "ELEVATION_SELF_APPROVAL",
        ElevationUnknownActor => "ELEVATION_UNKNOWN_ACTOR",
        ElevationWildcard => "ELEVATION_WILDCARD",
        FleetCursorStale => "FLEET_CURSOR_STALE",
        FleetRevisionConflict => "FLEET_REVISION_CONFLICT",
        FleetSnapshotTooLarge => "FLEET_SNAPSHOT_TOO_LARGE",
        FactorRecordInvalid => "FACTOR_RECORD_INVALID",
        FactProvenanceMissing => "FACT_PROVENANCE_MISSING",
        FenceFieldMissing => "FENCE_FIELD_MISSING",
        FigureProvenanceMissing => "FIGURE_PROVENANCE_MISSING",
        // MEDULLA-FINANCE-PRIMITIVES-R002.11: regime forecast, calibration gate and sizing input.
        ForecastModelStale => "FORECAST_MODEL_STALE",
        ForecastHorizonInvalid => "FORECAST_HORIZON_INVALID",
        ForecastMatrixInvalid => "FORECAST_MATRIX_INVALID",
        ForecastInputSupplied => "FORECAST_INPUT_SUPPLIED",
        // MEDULLA-FINANCE-PRIMITIVES-R902: forecast samples are never deterministic kernel input.
        ForecastSampleInvalid => "FORECAST_SAMPLE_INVALID",
        ProbabilisticInputRefused => "PROBABILISTIC_INPUT_REFUSED",
        CalibrationRowDuplicate => "CALIBRATION_ROW_DUPLICATE",
        CalibrationRowMissing => "CALIBRATION_ROW_MISSING",
        CalibrationRowMismatch => "CALIBRATION_ROW_MISMATCH",
        CalibrationFutureLeak => "CALIBRATION_FUTURE_LEAK",
        CalibrationSamplesLow => "CALIBRATION_SAMPLES_LOW",
        CalibrationPolicyInvalid => "CALIBRATION_POLICY_INVALID",
        // MEDULLA-FEDERATED-QUERY-R608.4: causal model verification refusals.
        CausalObservationsInsufficient => "CAUSAL_OBSERVATIONS_INSUFFICIENT",
        CausalModelInvalid => "CAUSAL_MODEL_INVALID",
        /// NE-065: an identity registration whose signer is not trusted for it.
        /// One code for every cause (an unknown signer, a bad signature, a role outside the
        /// signer's allowance, a disallowed System grant): the reason is operator-log only.
        SignerTrustDenied => "SIGNER_TRUST_DENIED",
        SizingAbstain => "SIZING_ABSTAIN",
        RegimeModelNotFound => "REGIME_MODEL_NOT_FOUND",
        // MEDULLA-FINANCE-PRIMITIVES-R015.1: order proposal staging and promotion.
        ProposalHeadStale => "PROPOSAL_HEAD_STALE",
        ProposalRevisionConflict => "PROPOSAL_REVISION_CONFLICT",
        ProposalHashMismatch => "PROPOSAL_HASH_MISMATCH",
        ProposalEvidenceMissing => "PROPOSAL_EVIDENCE_MISSING",
        OrderLimitBreach => "ORDER_LIMIT_BREACH",
        TradingPolicyMissing => "TRADING_POLICY_MISSING",
        PromoteGateUnavailable => "PROMOTE_GATE_UNAVAILABLE",
        PromoteGateFailed => "PROMOTE_GATE_FAILED",
        PromoteHeadStale => "PROMOTE_HEAD_STALE",
        PromoteEvidenceMismatch => "PROMOTE_EVIDENCE_MISMATCH",
        PromoteReceiptIncomplete => "PROMOTE_RECEIPT_INCOMPLETE",
        OrderPromotionVetoed => "ORDER_PROMOTION_VETOED",
        PromoteWriteFailed => "PROMOTE_WRITE_FAILED",
        // MEDULLA-FINANCE-PRIMITIVES-R015.1.4: a receipt read of an unpromoted, unknown or foreign proposal.
        OrderReceiptNotFound => "ORDER_RECEIPT_NOT_FOUND",
        FinanceRecordVersionUnknown => "FINANCE_RECORD_VERSION_UNKNOWN",
        BatchTooLarge => "BATCH_TOO_LARGE",
        ForeignReadColumnCollision => "FOREIGN_READ_COLUMN_COLLISION",
        ForeignReadExecutionDuplicate => "FOREIGN_READ_EXECUTION_DUPLICATE",
        ForeignReadExpired => "FOREIGN_READ_EXPIRED",
        ForeignReadNotComplete => "FOREIGN_READ_NOT_COMPLETE",
        ForeignReadNotFound => "FOREIGN_READ_NOT_FOUND",
        ForeignReadPlanMismatch => "FOREIGN_READ_PLAN_MISMATCH",
        ForeignReadQueryMismatch => "FOREIGN_READ_QUERY_MISMATCH",
        ForeignReadReplay => "FOREIGN_READ_REPLAY",
        ForeignReadSchemaMismatch => "FOREIGN_READ_SCHEMA_MISMATCH",
        ForeignReadSequence => "FOREIGN_READ_SEQUENCE",
        ForeignReadSourceIdentityMismatch => "FOREIGN_READ_SOURCE_IDENTITY_MISMATCH",
        ForeignReadSourceIdentityStale => "FOREIGN_READ_SOURCE_IDENTITY_STALE",
        ForeignReadTerminal => "FOREIGN_READ_TERMINAL",
        ForeignReadUnused => "FOREIGN_READ_UNUSED",
        ForeignSourcePolicyUnbootstrapped => "FOREIGN_SOURCE_POLICY_UNBOOTSTRAPPED",
        GeoCrsUnsupported => "GEO_CRS_UNSUPPORTED",
        GeoLiteralInvalid => "GEO_LITERAL_INVALID",
        GoalTargetRequired => "GOAL_TARGET_REQUIRED",
        /// MEDULLA-INGEST-WORKER-R002.7: instances name a proposal that is absent, still a draft, or does not declare the class.
        ProposalNotAdmitted => "PROPOSAL_NOT_ADMITTED",
        /// MEDULLA-INGEST-WORKER-R002.9: an instance profile of more than 10,000 entries.
        ProfileTooLarge => "PROFILE_TOO_LARGE",
        /// MEDULLA-INGEST-WORKER-R002.9: an instance profile property names a class the profile does not list.
        ProfileDanglingClass => "PROFILE_DANGLING_CLASS",
        /// MEDULLA-SDLC-R017.2: a proposal names a kind outside the closed set.
        ProposalKindUnknown => "PROPOSAL_KIND_UNKNOWN",
        /// MEDULLA-SDLC-R015.2: a row with no `covers` plan section has no run context.
        TaskContextPlanMissing => "TASK_CONTEXT_PLAN_MISSING",
        /// MEDULLA-SDLC-R015.2: the row id of a run context names no requirement node.
        TaskContextRowUnknown => "TASK_CONTEXT_ROW_UNKNOWN",
        /// MEDULLA-SDLC-R017.3: a proposal cites no evidence.
        ProposalEvidenceRequired => "PROPOSAL_EVIDENCE_REQUIRED",
        /// MEDULLA-SDLC-R017.3: a cited record is absent or not visible.
        ProposalEvidenceUnresolved => "PROPOSAL_EVIDENCE_UNRESOLVED",
        /// MEDULLA-SDLC-R017.3: a cited record's content digest differs from the cited one.
        ProposalEvidenceDigestMismatch => "PROPOSAL_EVIDENCE_DIGEST_MISMATCH",
        /// MEDULLA-SDLC-R017.5: the codebase is in mode `reference` and takes no proposal.
        ModeReferenceNoProposals => "MODE_REFERENCE_NO_PROPOSALS",
        /// MEDULLA-SDLC-R017.5: the codebase's mode does not admit the proposal's origin.
        ModeOriginNotAdmitted => "MODE_ORIGIN_NOT_ADMITTED",
        /// MEDULLA-SDLC-R017.6: no proposal of the tenant has the id a decision names.
        ProposalNotFound => "PROPOSAL_NOT_FOUND",
        /// MEDULLA-SDLC-R017.6: the proposal a decision names is no longer open.
        ProposalNotOpen => "PROPOSAL_NOT_OPEN",
        /// MEDULLA-SDLC-R012.8: a move to `evolving` without a full operator approval.
        ModeApprovalRequired => "MODE_APPROVAL_REQUIRED",
        /// MEDULLA-SDLC-R001.3: an existing changeset node holds another `changeset_id` or `seq`.
        ChangesetNodeConflict => "CHANGESET_NODE_CONFLICT",
        /// MEDULLA-SDLC-R001.4: a derived edge names an endpoint the graph does not hold.
        LifecycleEndpointUnknown => "LIFECYCLE_ENDPOINT_UNKNOWN",
        /// MEDULLA-SCM-R008: a gate verdict names a tree that is not the changeset tree.
        GateInputDigestMismatch => "GATE_INPUT_DIGEST_MISMATCH",
        /// MEDULLA-SCM-R008: a different verdict for the same gate and changeset is stored.
        GateVerdictSealed => "GATE_VERDICT_SEALED",
        /// MEDULLA-SCM-R009: the chain below the failing changeset has no passing verdict of the gate.
        BisectVerdictCoverage => "BISECT_VERDICT_COVERAGE",
        /// MEDULLA-SCM-R008: a required gate has no passing verdict, so the landing is blocked.
        LandingGateBlocked => "LANDING_GATE_BLOCKED",
        /// MEDULLA-SCM-R008: a write that lowers a landing policy carries no operator approval.
        LandingPolicyApprovalRequired => "LANDING_POLICY_APPROVAL_REQUIRED",
        /// MEDULLA-SDLC-R014.6: a competency question names a goal or phase the graph does not hold.
        CompetencySubjectUnknown => "COMPETENCY_SUBJECT_UNKNOWN",
        /// MEDULLA-SDLC-R003.4: a defect status move is not an edge of the defect machine, or a guard of the edge does not hold.
        DefectTransitionIllegal => "DEFECT_TRANSITION_ILLEGAL",
        /// MEDULLA-SDLC-R003.4: a move to verified has no passing verdict of the bound test on the fix changeset.
        DefectUnverified => "DEFECT_UNVERIFIED",
        /// MEDULLA-SDLC-R019.3: a delivery slice names no requirement row.
        DeliveryScopeEmpty => "DELIVERY_SCOPE_EMPTY",
        /// MEDULLA-ORCH-VOCAB-R810: a visual observation envelope is empty, malformed or too large.
        ObservationInvalid => "OBSERVATION_INVALID",
        /// MEDULLA-ORCH-VOCAB-R810: the observation names another tenant or a run the caller does not hold.
        ObservationScopeUnknown => "OBSERVATION_SCOPE_UNKNOWN",
        /// MEDULLA-ORCH-VOCAB-R810: the observation id is stored with another content digest.
        ObservationConflict => "OBSERVATION_CONFLICT",
        /// MEDULLA-SDLC-R005.4: a status request names a revision the repository chain does not hold.
        SpecStatusRevUnknown => "SPEC_STATUS_REV_UNKNOWN",
        /// MEDULLA-SDLC-R005.4: a status request names a repository with no ingested spec tree.
        SpecTreeAbsent => "SPEC_TREE_ABSENT",
        /// MEDULLA-SDLC-R014.13: a spec-intelligence report request carries a plan or another
        /// alternative body; the report reads only, so it refuses before anything is read.
        ReportReadOnly => "REPORT_READ_ONLY",
        /// MEDULLA-SDLC-R014.13: a spec-intelligence report query is outside its validated range.
        SpecReportInvalid => "SPEC_REPORT_INVALID",
        /// MEDULLA-SDLC-R013: a scenario run record names no phase, scenario or commit.
        ScenarioRunIncomplete => "SCENARIO_RUN_INCOMPLETE",
        /// MEDULLA-SDLC-R016.2: a research entry cites no source, or its text holds no `Source:` line for one.
        ResearchEntryUncited => "RESEARCH_ENTRY_UNCITED",
        /// MEDULLA-SDLC-R017.4: a spec, plan or task file is written by the loop without an approved proposal.
        ProposalDirectWriteRefused => "PROPOSAL_DIRECT_WRITE_REFUSED",
        /// MEDULLA-SDLC-R016.4: a research tool no tool-use contract of the graph names.
        ResearchToolUnknown => "RESEARCH_TOOL_UNKNOWN",
        GovernedActorUnstamped => "GOVERNED_ACTOR_UNSTAMPED",
        GovernedCollision => "GOVERNED_COLLISION",
        GovernedConflict => "GOVERNED_CONFLICT",
        GovernedDelegatedApprover => "GOVERNED_DELEGATED_APPROVER",
        GovernedDigestMismatch => "GOVERNED_DIGEST_MISMATCH",
        GovernedInvalid => "GOVERNED_INVALID",
        GovernedLedgerFull => "GOVERNED_LEDGER_FULL",
        GovernedNotAuthorized => "GOVERNED_NOT_AUTHORIZED",
        GovernedNotFound => "GOVERNED_NOT_FOUND",
        GovernedSelfApproval => "GOVERNED_SELF_APPROVAL",
        GovernedUnknownKind => "GOVERNED_UNKNOWN_KIND",
        GraphMetaVersionUnsupported => "GRAPH_META_VERSION_UNSUPPORTED",
        GraphNotFound => "GRAPH_NOT_FOUND",
        IdentityAlreadyInitialized => "IDENTITY_ALREADY_INITIALIZED",
        IdentityBadCredential => "IDENTITY_BAD_CREDENTIAL",
        IdentityBuiltIn => "IDENTITY_BUILT_IN",
        IdentityClassViolation => "IDENTITY_CLASS_VIOLATION",
        IdentityCollision => "IDENTITY_COLLISION",
        IdentityDelegationExceedsGrants => "IDENTITY_DELEGATION_EXCEEDS_GRANTS",
        IdentityDelegationNotSelf => "IDENTITY_DELEGATION_NOT_SELF",
        IdentityDelegationTenantMismatch => "IDENTITY_DELEGATION_TENANT_MISMATCH",
        IdentityDelegationTooLong => "IDENTITY_DELEGATION_TOO_LONG",
        IdentityEpochConflict => "IDENTITY_EPOCH_CONFLICT",
        IdentityForgedStamp => "IDENTITY_FORGED_STAMP",
        IdentityFull => "IDENTITY_FULL",
        IdentityIllegalTransition => "IDENTITY_ILLEGAL_TRANSITION",
        IdentityInvalid => "IDENTITY_INVALID",
        IdentityKindMismatch => "IDENTITY_KIND_MISMATCH",
        IdentityNotAuthorized => "IDENTITY_NOT_AUTHORIZED",
        IdentityNotFound => "IDENTITY_NOT_FOUND",
        IdentityNotInitialized => "IDENTITY_NOT_INITIALIZED",
        IdentityPasswordReused => "IDENTITY_PASSWORD_REUSED",
        IdentityPreconditionFailed => "IDENTITY_PRECONDITION_FAILED",
        IdentityReplay => "IDENTITY_REPLAY",
        IdentityStaleCredential => "IDENTITY_STALE_CREDENTIAL",
        IdentityStampFailed => "IDENTITY_STAMP_FAILED",
        IdentityStoreManaged => "IDENTITY_STORE_MANAGED",
        IdentityStoreNamespace => "IDENTITY_STORE_NAMESPACE",
        IdentitySystemBootstrapPending => "IDENTITY_SYSTEM_BOOTSTRAP_PENDING",
        IdentityTokenSpent => "IDENTITY_TOKEN_SPENT",
        IdentityUnknownScope => "IDENTITY_UNKNOWN_SCOPE",
        IdentityUnstamped => "IDENTITY_UNSTAMPED",
        IdentityWeakPassword => "IDENTITY_WEAK_PASSWORD",
        ImporterMismatch => "IMPORTER_MISMATCH",
        IncidentNotFound => "INCIDENT_NOT_FOUND",
        InstanceDefinitionUnregistered => "INSTANCE_DEFINITION_UNREGISTERED",
        Internal => "INTERNAL",
        InvalidConfiguration => "INVALID_CONFIGURATION",
        InvalidFacts => "INVALID_FACTS",
        InvalidImporter => "INVALID_IMPORTER",
        InvalidRetirement => "INVALID_RETIREMENT",
        KnobInvalid => "KNOB_INVALID",
        KnobOutOfRange => "KNOB_OUT_OF_RANGE",
        KnobUnknown => "KNOB_UNKNOWN",
        KvBlockDigestMismatch => "KV_BLOCK_DIGEST_MISMATCH",
        KvColdWriteFailed => "KV_COLD_WRITE_FAILED",
        KvModelVersionMismatch => "KV_MODEL_VERSION_MISMATCH",
        KvPrecisionUnsupported => "KV_PRECISION_UNSUPPORTED",
        KvPrecisionUnavailable => "KV_PRECISION_UNAVAILABLE",
        KvPrecisionBaseMissing => "KV_PRECISION_BASE_MISSING",
        KvAttentionReportInvalid => "KV_ATTENTION_REPORT_INVALID",
        KvAttentionStepStale => "KV_ATTENTION_STEP_STALE",
        KvSessionBudgetExceeded => "KV_SESSION_BUDGET_EXCEEDED",
        LiveArtifactDepthExceeded => "LIVE_ARTIFACT_DEPTH_EXCEEDED",
        LiveArtifactInvalid => "LIVE_ARTIFACT_INVALID",
        LiveArtifactNotFound => "LIVE_ARTIFACT_NOT_FOUND",
        LiveArtifactSizeExceeded => "LIVE_ARTIFACT_SIZE_EXCEEDED",
        LiveArtifactTemplateUnsafe => "LIVE_ARTIFACT_TEMPLATE_UNSAFE",
        LiveArtifactVersionConflict => "LIVE_ARTIFACT_VERSION_CONFLICT",
        LinkNotApprovable => "LINK_NOT_APPROVABLE",
        LinkProposalUnknown => "LINK_PROPOSAL_UNKNOWN",
        StoredQueryImmutable => "STORED_QUERY_IMMUTABLE",
        StoredQueryInvalid => "STORED_QUERY_INVALID",
        StoredQueryNotFound => "STORED_QUERY_NOT_FOUND",
        StoredQueryParamMissing => "STORED_QUERY_PARAM_MISSING",
        MalformedBody => "MALFORMED_BODY",
        MalformedIndex => "MALFORMED_INDEX",
        MethodNotYetServed => "METHOD_NOT_YET_SERVED",
        NamingViolation => "NAMING_VIOLATION",
        NaryArityInvalid => "NARY_ARITY_INVALID",
        NaryConstraintInvalid => "NARY_CONSTRAINT_INVALID",
        NaryRevisionStale => "NARY_REVISION_STALE",
        NarySourceUnauthorized => "NARY_SOURCE_UNAUTHORIZED",
        NarySourceUnresolved => "NARY_SOURCE_UNRESOLVED",
        ModeTransitionForbidden => "MODE_TRANSITION_FORBIDDEN",
        OntologyCoreConflict => "ONTOLOGY_CORE_CONFLICT",
        OntologyDiffIriMismatch => "ONTOLOGY_DIFF_IRI_MISMATCH",
        OntologyDigestMismatch => "ONTOLOGY_DIGEST_MISMATCH",
        /// MEDULLA-INGEST-WORKER-R913.2: an ontology slice of a graph with no admitted ontology class.
        OntologyNotAdmitted => "ONTOLOGY_NOT_ADMITTED",
        /// MEDULLA-INGEST-WORKER-R921.5: an `Ontology` facts batch without complete model provenance.
        ExtractionProvenanceMissing => "EXTRACTION_PROVENANCE_MISSING",
        /// MEDULLA-INGEST-WORKER-R002.15: a sample scope that resolves to no document.
        SampleScopeEmpty => "SAMPLE_SCOPE_EMPTY",
        /// MEDULLA-INGEST-WORKER-R002.15: a sample the tenant does not hold.
        SampleUnknown => "SAMPLE_UNKNOWN",
        /// MEDULLA-INGEST-WORKER-R002.15: a proposal the tenant does not hold.
        ProposalUnknown => "PROPOSAL_UNKNOWN",
        /// MEDULLA-INGEST-WORKER-R002.15: a proposal edit that does not apply.
        ProposalEditInvalid => "PROPOSAL_EDIT_INVALID",
        /// MEDULLA-INGEST-WORKER-R002.15: a competency query that is not a parsable `SELECT`.
        CqQueryInvalid => "CQ_QUERY_INVALID",
        /// MEDULLA-INGEST-WORKER-R921.7: a fact the graph neither asserts nor entails.
        FactNotFound => "FACT_NOT_FOUND",
        OntologyPackImportsCore => "ONTOLOGY_PACK_IMPORTS_CORE",
        /// A pack ontology class has no subclass path to the parent catalog (MEDULLA-TYPED-PACKS-R105.1, R701.4).
        OntologyOrphan => "ONTOLOGY_ORPHAN",
        /// A skill graph layer ontology declares another IRI than its layer IRI (MEDULLA-TYPED-PACKS-R701.4).
        SkillGraphLayerIriMismatch => "SKILL_GRAPH_LAYER_IRI_MISMATCH",
        /// A `skillgraph/` ontology entry has no graph skill in the pack (MEDULLA-TYPED-PACKS-R701.4).
        SkillGraphLayerWithoutGraph => "SKILL_GRAPH_LAYER_WITHOUT_GRAPH",
        OntologyRevisionConflict => "ONTOLOGY_REVISION_CONFLICT",
        OntologyRevisionUnknown => "ONTOLOGY_REVISION_UNKNOWN",
        /// A pack's object-model declarations can not be read (MEDULLA-TYPED-PACKS-R096.3).
        ObjectModelInvalid => "OBJECT_MODEL_INVALID",
        /// A pinned ontology revision differs from the composed digest (MEDULLA-FEDERATED-QUERY-R005.1).
        OntologyRevisionStale => "ONTOLOGY_REVISION_STALE",
        OutboxOwnerUnavailable => "OUTBOX_OWNER_UNAVAILABLE",
        OutboxOwnerUnknown => "OUTBOX_OWNER_UNKNOWN",
        OutboxScopeMismatch => "OUTBOX_SCOPE_MISMATCH",
        OwlAuthorityMissing => "OWL_AUTHORITY_MISSING",
        OwlAuthorityUnavailable => "OWL_AUTHORITY_UNAVAILABLE",
        PackDigestMismatch => "PACK_DIGEST_MISMATCH",
        PackEntryAlreadyRetired => "PACK_ENTRY_ALREADY_RETIRED",
        PackProjectionBlobUnavailable => "PACK_PROJECTION_BLOB_UNAVAILABLE",
        PackProjectionCapabilityInvalid => "PACK_PROJECTION_CAPABILITY_INVALID",
        PackProjectionFailed => "PACK_PROJECTION_FAILED",
        PackProjectionGrantFailed => "PACK_PROJECTION_GRANT_FAILED",
        PackProjectionGraphNotMaterialized => "PACK_PROJECTION_GRAPH_NOT_MATERIALIZED",
        PackProjectionNoHead => "PACK_PROJECTION_NO_HEAD",
        PackProjectionPolicyUnbootstrapped => "PACK_PROJECTION_POLICY_UNBOOTSTRAPPED",
        PackProjectionPreviouslyFailed => "PACK_PROJECTION_PREVIOUSLY_FAILED",
        PackProjectionSurfaceIriInvalid => "PACK_PROJECTION_SURFACE_IRI_INVALID",
        /// A question named a connector pack the caller's tenant has not imported (MEDULLA-CQ-CONN-R084.7).
        PackNotImported => "PACK_NOT_IMPORTED",
        /// A pack mapping targets a term of a vocabulary the pack does not list in `target_vocabulary` (MEDULLA-TYPED-PACKS-R819.1).
        PackMappingTargetUnknown => "PACK_MAPPING_TARGET_UNKNOWN",
        /// A vocabulary a pack lists in `target_vocabulary` is not imported for the tenant (MEDULLA-TYPED-PACKS-R819.1).
        PackVocabularyNotImported => "PACK_VOCABULARY_NOT_IMPORTED",
        /// An interactive query touched more nodes than `query.interactive_node_budget` (MEDULLA-FEDERATED-QUERY-R731).
        QueryBudgetExceeded => "QUERY_BUDGET_EXCEEDED",
        PackRecordUndecodable => "PACK_RECORD_UNDECODABLE",
        /// A stored chunk of a time series is damaged; the text names the series (MEDULLA-FEDERATED-QUERY-R081.103.5).
        SeriesChunkUnreadable => "SERIES_CHUNK_UNREADABLE",
        /// The destination shard of an online move already holds rows of the graph that the move did not write (MEDULLA-DURABLE-KERNEL-R862.6).
        GraphCopyOnDestination => "GRAPH_COPY_ON_DESTINATION",
        PackProjectionStoreBusy => "PACK_PROJECTION_STORE_BUSY",
        /// Somebody described the pack who is no System identity, so its catalog is not written (MEDULLA-TYPED-PACKS-R106.11).
        PackDescriptionNotOfHost => "PACK_DESCRIPTION_NOT_OF_HOST",
        PackRevisionNotVisible => "PACK_REVISION_NOT_VISIBLE",
        PackTooLarge => "PACK_TOO_LARGE",
        PartitionColumnUnknown => "PARTITION_COLUMN_UNKNOWN",
        PatternInputInvalid => "PATTERN_INPUT_INVALID",
        PatternWindowShort => "PATTERN_WINDOW_SHORT",
        PresetUnavailable => "PRESET_UNAVAILABLE",
        PromotionBlocked => "PROMOTION_BLOCKED",
        // MEDULLA-UNIFIED-DATA-PLANE-R761.3 / R762.3: data-plane profile and quality jobs.
        ProfileUnsupported => "PROFILE_UNSUPPORTED",
        /// A profile submit naming a dataset outside the caller's tenant or row-security scope (MEDULLA-UNIFIED-DATA-PLANE-R761.4).
        ProfileForbidden => "PROFILE_FORBIDDEN",
        QualityMeasureUnavailable => "QUALITY_MEASURE_UNAVAILABLE",
        QualityRuleInvalid => "QUALITY_RULE_INVALID",
        /// A `Dictionary` or `Model` detector names a resource the scan does not hold (MEDULLA-TYPED-PACKS-R803.2).
        DetectorResourceMissing => "DETECTOR_RESOURCE_MISSING",
        /// A detector threshold that is not finite or lies outside [0, 1] (MEDULLA-TYPED-PACKS-R803.4).
        DetectorThresholdInvalid => "DETECTOR_THRESHOLD_INVALID",
        /// A detector whose method differs from its rule variant (MEDULLA-TYPED-PACKS-R803.4).
        DetectorRuleMismatch => "DETECTOR_RULE_MISMATCH",
        /// A detector pattern that is empty, fails to compile or exceeds the size limit (MEDULLA-TYPED-PACKS-R803.4).
        DetectorPatternInvalid => "DETECTOR_PATTERN_INVALID",
        /// A sensitive scan limit lies outside its knob range (MEDULLA-TYPED-PACKS-R803.2).
        ScanLimitsInvalid => "SCAN_LIMITS_INVALID",
        /// A promotion with no evidence item (MEDULLA-TYPED-PACKS-R652.4).
        ClaimEvidenceMissing => "CLAIM_EVIDENCE_MISSING",
        /// A claim move outside `proposed` to `promoted` or `rejected` (MEDULLA-TYPED-PACKS-R652.4).
        ClaimStateIllegal => "CLAIM_STATE_ILLEGAL",
        /// A claim category that is not a registered marking (MEDULLA-TYPED-PACKS-R652.4).
        ClaimUnknownMarking => "CLAIM_UNKNOWN_MARKING",
        /// The actor holds neither the steward nor the owner role (MEDULLA-TYPED-PACKS-R652.4; shared with stewardship approval, R802.4).
        StewardRoleMissing => "STEWARD_ROLE_MISSING",
        /// The `broader` links of a glossary term lead back to itself (MEDULLA-TYPED-PACKS-R801.4).
        GlossaryCycle => "GLOSSARY_CYCLE",
        /// Two approved terms of one scheme share a preferred label (MEDULLA-TYPED-PACKS-R801.4).
        GlossaryLabelTaken => "GLOSSARY_LABEL_TAKEN",
        /// A term moved to `approved` without an approved change request (MEDULLA-TYPED-PACKS-R801.4).
        GlossaryUnreviewed => "GLOSSARY_UNREVIEWED",
        /// A description proposal carries no input (MEDULLA-TYPED-PACKS-R801.7).
        ProposalInputsMissing => "PROPOSAL_INPUTS_MISSING",
        /// The target changed since the change request was opened (MEDULLA-TYPED-PACKS-R802.4).
        ChangeRequestStale => "CHANGE_REQUEST_STALE",
        /// An article write carries a version below the stored one, or a new article does not start in draft (MEDULLA-TYPED-PACKS-R108.13).
        ArticleVersionInvalid => "ARTICLE_VERSION_INVALID",
        /// A `cat:MetricAsset` formula names an unknown glossary term or carries a malformed reference (MEDULLA-TYPED-PACKS-R108.11).
        MetricTermUnresolved => "METRIC_TERM_UNRESOLVED",
        /// The approver opened the change request (MEDULLA-TYPED-PACKS-R802.4).
        SelfApprovalDenied => "SELF_APPROVAL_DENIED",
        /// An access request names no purpose (MEDULLA-TYPED-PACKS-R805.4).
        AccessPurposeMissing => "ACCESS_PURPOSE_MISSING",
        /// A new product version breaks the contract schema without a higher major version (MEDULLA-TYPED-PACKS-R805.4).
        ContractSchemaBreak => "CONTRACT_SCHEMA_BREAK",
        /// `cp:servesClass` names a class absent from the pack ontology and the parent graph (MEDULLA-TYPED-PACKS-R106.4).
        UnresolvedReference => "UNRESOLVED_REFERENCE",
        /// A catalog resource has no `cp:ofConnector` (MEDULLA-TYPED-PACKS-R106.4).
        ResourceUnowned => "RESOURCE_UNOWNED",
        /// A `cat:LineageEdge` has no matching `cat:lineageTo` edge (MEDULLA-TYPED-PACKS-R106.4).
        LineageEdgeUnpaired => "LINEAGE_EDGE_UNPAIRED",
        /// A catalog batch exceeds `catalog.onboard_batch_max_triples` (MEDULLA-TYPED-PACKS-R106.4).
        CatalogBatchTooLarge => "CATALOG_BATCH_TOO_LARGE",
        /// A dashboard save carried a stale revision; the refusal names the current one (MEDULLA-TYPED-PACKS-R109.4).
        DashboardRevisionConflict => "DASHBOARD_REVISION_CONFLICT",
        /// A dashboard read without a grant, or a write without the `edit` role (MEDULLA-TYPED-PACKS-R109.4).
        DashboardNotGranted => "DASHBOARD_NOT_GRANTED",
        /// A dashboard panel has no query, or the body is over `catalog.dashboard_body_max_bytes` (MEDULLA-TYPED-PACKS-R109.4).
        DashboardBodyInvalid => "DASHBOARD_BODY_INVALID",
        /// A dashboard read of an asset whose body was purged after its retention (MEDULLA-TYPED-PACKS-R109.4).
        DashboardPurged => "DASHBOARD_PURGED",
        QualityThresholdInvalid => "QUALITY_THRESHOLD_INVALID",
        /// An outside quality score names a rule the tenant has no approved copy of (MEDULLA-UNIFIED-DATA-PLANE-R762.8).
        QualityRuleUnknown => "QUALITY_RULE_UNKNOWN",
        /// A chunk-encoding position mode the encoder does not serve (MEDULLA-FEDERATED-QUERY-R039.2.2).
        EncodePositionModeUnsupported => "ENCODE_POSITION_MODE_UNSUPPORTED",
        /// A chunk-encoding overlap that is not strictly below the window size (MEDULLA-FEDERATED-QUERY-R039.2.2).
        EncodeOverlapInvalid => "ENCODE_OVERLAP_INVALID",
        /// An empty chunk set or a zero-norm aggregate has no document vector (MEDULLA-FEDERATED-QUERY-R039.2.4).
        NoEmbedding => "NO_EMBEDDING",
        /// A chunk vector whose dimension differs from its siblings (MEDULLA-FEDERATED-QUERY-R039.2.4).
        EncodeDimMismatch => "ENCODE_DIM_MISMATCH",
        /// A chunk vector with a NaN or infinite component (MEDULLA-FEDERATED-QUERY-R039.2.4).
        EncodeNonFinite => "ENCODE_NON_FINITE",
        /// A document with more chunks than the per-document encode budget (MEDULLA-FEDERATED-QUERY-R039.2.6).
        EncodeBudgetExhausted => "ENCODE_BUDGET_EXHAUSTED",
        /// An encoding policy or model revision other than the one the index carries (MEDULLA-FEDERATED-QUERY-R039.2.5).
        EncodePolicyStale => "ENCODE_POLICY_STALE",
        /// A batch, byte or call ceiling of the bounded embedding provider would be crossed (MEDULLA-FEDERATED-QUERY-R040.5.4).
        EmbedBudgetExhausted => "EMBED_BUDGET_EXHAUSTED",
        /// The embedding provider returned a vector of the wrong width, a non-finite component or the wrong count (MEDULLA-FEDERATED-QUERY-R040.5.4).
        EmbedVectorInvalid => "EMBED_VECTOR_INVALID",
        /// The embedding provider failed (MEDULLA-FEDERATED-QUERY-R040.5.4).
        EmbedProviderFailed => "EMBED_PROVIDER_FAILED",
        RaftNotConfigured => "RAFT_NOT_CONFIGURED",
        RaftRetryBudgetExhausted => "RAFT_RETRY_BUDGET_EXHAUSTED",
        ReasoningProjectionRejectFailed => "REASONING_PROJECTION_REJECT_FAILED",
        ReceiptKeyInvalid => "RECEIPT_KEY_INVALID",
        /// A finance receipt does not start due at attempt 1, or its stored state is no state of its machine (MEDULLA-FINANCE-PRIMITIVES-R011.5).
        ReceiptStateInvalid => "RECEIPT_STATE_INVALID",
        /// No receipt of the verified tenant has this id; an absent and a foreign receipt answer alike (MEDULLA-FINANCE-PRIMITIVES-R011.5).
        ReceiptNotFound => "RECEIPT_NOT_FOUND",
        ReleaseHeadUnknown => "RELEASE_HEAD_UNKNOWN",
        ReleaseSealed => "RELEASE_SEALED",
        /// MEDULLA-SDLC-R002.7: a different deploy record is already stored for the plan digest.
        DeployRecordSealed => "DEPLOY_RECORD_SEALED",
        /// MEDULLA-SDLC-R002.8: no deploy record of the verified tenant has this plan digest; an absent and a foreign record answer alike.
        DeployRecordNotFound => "DEPLOY_RECORD_NOT_FOUND",
        /// MEDULLA-SDLC-R002.7: a deploy record field is out of bounds, or its list cursor is not usable.
        DeployRecordInvalid => "DEPLOY_RECORD_INVALID",
        /// MEDULLA-BUSINESS-OPS-R004: an approval gate question field is out of bounds.
        ApprovalGateInvalid => "APPROVAL_GATE_INVALID",
        /// MEDULLA-DECISION-ENGINE-R901: no agent goal of the verified tenant has this id; an absent and a foreign goal answer alike.
        GoalNotFound => "GOAL_NOT_FOUND",
        /// MEDULLA-DECISION-ENGINE-R901: a goal field is out of bounds, a goal id is taken, or a goal list cursor is not usable.
        GoalInvalid => "GOAL_INVALID",
        /// MEDULLA-UNIFIED-DATA-PLANE-R790: no connector run of the verified tenant names this connection; an absent and a foreign connection answer alike.
        ConnectionNotFound => "CONNECTION_NOT_FOUND",
        /// MEDULLA-UNIFIED-DATA-PLANE-R790: a connector run field is out of bounds, a run changed its connection, or a run list cursor is not usable.
        ConnectorRunInvalid => "CONNECTOR_RUN_INVALID",
        /// MEDULLA-UNIFIED-DATA-PLANE-R790: no connector run of the verified tenant has this id; an absent and a foreign run answer alike.
        ConnectorRunNotFound => "CONNECTOR_RUN_NOT_FOUND",
        /// MEDULLA-UNIFIED-DATA-PLANE-R791: a source connection or mapping field is out of bounds, a credential reference is not a locator, or a connection list cursor is not usable.
        SourceConnectionInvalid => "SOURCE_CONNECTION_INVALID",
        /// MEDULLA-UNIFIED-DATA-PLANE-R791: the connection has no mapping yet.
        MappingNotFound => "MAPPING_NOT_FOUND",
        /// MEDULLA-UNIFIED-DATA-PLANE-R791: the digest an approval names is no longer the digest of the stored mapping.
        MappingChanged => "MAPPING_CHANGED",
        /// A skill package could not render: the graph holds no body for the skill (MEDULLA-TYPED-PACKS-R100.2).
        RenderBodyMissing => "RENDER_BODY_MISSING",
        /// A skill package could not render: it references an ontology term the graph does not define (MEDULLA-TYPED-PACKS-R100.4).
        RenderDanglingOntologyRef => "RENDER_DANGLING_ONTOLOGY_REF",
        ReleaseVersionTaken => "RELEASE_VERSION_TAKEN",
        RecordDerivedReadonly => "RECORD_DERIVED_READONLY",
        RecordHeadConflict => "RECORD_HEAD_CONFLICT",
        RecordImmutable => "RECORD_IMMUTABLE",
        RecordShapeInvalid => "RECORD_SHAPE_INVALID",
        RecordTenantMismatch => "RECORD_TENANT_MISMATCH",
        ReceiptMismatch => "RECEIPT_MISMATCH",
        ReceiptUnknown => "RECEIPT_UNKNOWN",
        ReplicaLagExceeded => "REPLICA_LAG_EXCEEDED",
        RegistryCursorStale => "REGISTRY_CURSOR_STALE",
        RegistryLimit => "REGISTRY_LIMIT",
        /// A committed mutation faulted when its replay re-ran it, so the replaying store would diverge from the committed history (MEDULLA-DURABLE-KERNEL-R871).
        ReplayDiverged => "REPLAY_DIVERGED",
        ReplayNonceConsumed => "REPLAY_NONCE_CONSUMED",
        RepositoryBatchTooLarge => "REPOSITORY_BATCH_TOO_LARGE",
        ReservedGraphName => "RESERVED_GRAPH_NAME",
        ResultTooLarge => "RESULT_TOO_LARGE",
        RungOutranked => "RUNG_OUTRANKED",
        SchemaBoundaryInvalid => "SCHEMA_BOUNDARY_INVALID",
        SchemaInconsistent => "SCHEMA_INCONSISTENT",
        ScoreEvidenceMissing => "SCORE_EVIDENCE_MISSING",
        ScoreRangeInvalid => "SCORE_RANGE_INVALID",
        ScoreWeightsInvalid => "SCORE_WEIGHTS_INVALID",
        ScopeExceedsPolicy => "SCOPE_EXCEEDS_POLICY",
        ScopePolicyUnreadable => "SCOPE_POLICY_UNREADABLE",
        ShaclViolation => "SHACL_VIOLATION",
        /// A write needs a stored derived fact while the reasoning projection is behind the graph.
        /// It wrote nothing and is retryable (MEDULLA-UNIFIED-DATA-PLANE-R796.3).
        EntailmentsBehind => "ENTAILMENTS_BEHIND",
        ShapeFatalFinding => "SHAPE_FATAL_FINDING",
        ShapeUnknown => "SHAPE_UNKNOWN",
        SeedBulkData => "SEED_BULK_DATA",
        SearchCapabilityInvalid => "SEARCH_CAPABILITY_INVALID",
        SeedDigestMismatch => "SEED_DIGEST_MISMATCH",
        SeedInvalid => "SEED_INVALID",
        SeedShaclViolation => "SEED_SHACL_VIOLATION",
        SeedTooLarge => "SEED_TOO_LARGE",
        SeedTurtleInvalid => "SEED_TURTLE_INVALID",
        SelectionUnavailable => "SELECTION_UNAVAILABLE",
        /// A session fact minted under an older mode epoch (MEDULLA-IDENTITY-R003.6).
        SessionEpochStale => "SESSION_EPOCH_STALE",
        SessionReferenceUnknown => "SESSION_REFERENCE_UNKNOWN",
        SnapshotUnavailable => "SNAPSHOT_UNAVAILABLE",
        VirtualViewReadOnly => "VIRTUAL_VIEW_READ_ONLY",
        UnmappedLabel => "UNMAPPED_LABEL",
        UnmappedRelationship => "UNMAPPED_RELATIONSHIP",
        PathDepthExceeded => "PATH_DEPTH_EXCEEDED",
        ViewClauseUnsupported => "VIEW_CLAUSE_UNSUPPORTED",
        ViewJoinInvalid => "VIEW_JOIN_INVALID",
        UnknownView => "UNKNOWN_VIEW",
        GraphViewDigestMissing => "GRAPH_VIEW_DIGEST_MISSING",
        GraphViewDigestMismatch => "GRAPH_VIEW_DIGEST_MISMATCH",
        SnapshotUnknown => "SNAPSHOT_UNKNOWN",
        SourceApprovalMismatch => "SOURCE_APPROVAL_MISMATCH",
        SourceApprovalNotAdmitted => "SOURCE_APPROVAL_NOT_ADMITTED",
        SourceApprovalSchemaMismatch => "SOURCE_APPROVAL_SCHEMA_MISMATCH",
        SourceApprovalStoreUnavailable => "SOURCE_APPROVAL_STORE_UNAVAILABLE",
        SourceAuthoritativeLiveIdInvalid => "SOURCE_AUTHORITATIVE_LIVE_ID_INVALID",
        SourceAuthoritativeLiveIdUnknown => "SOURCE_AUTHORITATIVE_LIVE_ID_UNKNOWN",
        SourceAuthoritativeLiveIdWithdrawn => "SOURCE_AUTHORITATIVE_LIVE_ID_WITHDRAWN",
        SourceWriteForbidden => "SOURCE_WRITE_FORBIDDEN",
        SourceQuotaExceeded => "SOURCE_QUOTA_EXCEEDED",
        SourceQuotaInvalid => "SOURCE_QUOTA_INVALID",
        SourceUnavailable => "SOURCE_UNAVAILABLE",
        /// MEDULLA-FEDERATED-QUERY-R043.3: the operator did not name the port of a remote engine.
        OutboundTargetDenied => "OUTBOUND_TARGET_DENIED",
        /// MEDULLA-FEDERATED-QUERY-R043.1: a SQL source gave no connection with a checked
        /// certificate, or its address names a mode that can fall back to plain text.
        SourceTlsRequired => "SOURCE_TLS_REQUIRED",
        /// MEDULLA-FEDERATED-QUERY-R032.100: no visible observation of the `RISK HISTORY`
        /// dataset in the window; the same code answers a dataset the caller cannot see.
        HistoryDatasetUnavailable => "HISTORY_DATASET_UNAVAILABLE",
        /// MEDULLA-FEDERATED-QUERY-R032.100: an observation with an unreadable outcome,
        /// time or target; it counts nowhere and is reported in `warnings`.
        HistoryMalformed => "HISTORY_MALFORMED",
        SourceBatchKindMismatch => "SOURCE_BATCH_KIND_MISMATCH",
        SourceBatchKindUnavailable => "SOURCE_BATCH_KIND_UNAVAILABLE",
        /// The batch is stored in quarantine; the caller reads the plain receipt only.
        SourceBatchQuarantined => "SOURCE_BATCH_QUARANTINED",
        SourceBindingInvalid => "SOURCE_BINDING_INVALID",
        SourceColumnProfileInvalid => "SOURCE_COLUMN_PROFILE_INVALID",
        SourceContainerInvalid => "SOURCE_CONTAINER_INVALID",
        SourceBindingMismatch => "SOURCE_BINDING_MISMATCH",
        SourceBindingNotRegistered => "SOURCE_BINDING_NOT_REGISTERED",
        SourceIngestionReplayConflict => "SOURCE_INGESTION_REPLAY_CONFLICT",
        SourceIngestionReplayInvalid => "SOURCE_INGESTION_REPLAY_INVALID",
        SourceIngestionStatusInvalid => "SOURCE_INGESTION_STATUS_INVALID",
        SourceIngestionUnavailable => "SOURCE_INGESTION_UNAVAILABLE",
        SourceUnreachable => "SOURCE_UNREACHABLE",
        /// MEDULLA-DECISION-ENGINE-R869.2: an action record is malformed.
        ActionRecordInvalid => "ACTION_RECORD_INVALID",
        /// MEDULLA-DECISION-ENGINE-R869.2: a held action record has the same key and another digest.
        ActionIdempotencyConflict => "ACTION_IDEMPOTENCY_CONFLICT",
        /// MEDULLA-DECISION-ENGINE-R869.2: a used fact's node, revision and digest do not match the graph.
        ActionFactRevisionUnknown => "ACTION_FACT_REVISION_UNKNOWN",
        /// MEDULLA-DECISION-ENGINE-R869.2: a money, filing or publish action has no approved gate decision.
        ActionApprovalRequired => "ACTION_APPROVAL_REQUIRED",
        TranscriptInvalid => "TRANSCRIPT_INVALID",
        TranscriptUnknownFormat => "TRANSCRIPT_UNKNOWN_FORMAT",
        TranscriptMissingEventTime => "TRANSCRIPT_MISSING_EVENT_TIME",
        TranscriptDuplicateMessageConflict => "TRANSCRIPT_DUPLICATE_MESSAGE_CONFLICT",
        TranscriptForeignConcept => "TRANSCRIPT_FOREIGN_CONCEPT",
        UnsupportedSearchArgument => "UNSUPPORTED_SEARCH_ARGUMENT",
        SourceMappingAuthorityUnavailable => "SOURCE_MAPPING_AUTHORITY_UNAVAILABLE",
        SourceMappingSelectorInvalid => "SOURCE_MAPPING_SELECTOR_INVALID",
        SourceMappingSelectorMismatch => "SOURCE_MAPPING_SELECTOR_MISMATCH",
        SourceReconciliationMarkerInvalid => "SOURCE_RECONCILIATION_MARKER_INVALID",
        SourceRelationshipEndpointConflict => "SOURCE_RELATIONSHIP_ENDPOINT_CONFLICT",
        SourceRelationshipEndpointInvalid => "SOURCE_RELATIONSHIP_ENDPOINT_INVALID",
        SourceRelationshipEndpointTypeMismatch => "SOURCE_RELATIONSHIP_ENDPOINT_TYPE_MISMATCH",
        SourceRelationshipEndpointUnknown => "SOURCE_RELATIONSHIP_ENDPOINT_UNKNOWN",
        SourceRelationshipEndpointWithdrawn => "SOURCE_RELATIONSHIP_ENDPOINT_WITHDRAWN",
        SourceRelationshipIdentityConflict => "SOURCE_RELATIONSHIP_IDENTITY_CONFLICT",
        SourceRelationshipMarkerInvalid => "SOURCE_RELATIONSHIP_MARKER_INVALID",
        SourceRelationshipSchemaInvalid => "SOURCE_RELATIONSHIP_SCHEMA_INVALID",
        SourceSchemaFieldUnknown => "SOURCE_SCHEMA_FIELD_UNKNOWN",
        SourceSchemaTypeMismatch => "SOURCE_SCHEMA_TYPE_MISMATCH",
        SourceWithdrawalUnknown => "SOURCE_WITHDRAWAL_UNKNOWN",
        SqlOwnerRepairPending => "SQL_OWNER_REPAIR_PENDING",
        /// MEDULLA-UNIFIED-DATA-PLANE-R942: a source written inside a query by a caller who may not register one.
        InlineSourceForbidden => "INLINE_SOURCE_FORBIDDEN",
        SqliteFileDenied => "SQLITE_FILE_DENIED",
        DuckdbFileDenied => "DUCKDB_FILE_DENIED",
        CapabilityUnsupported => "CAPABILITY_UNSUPPORTED",
        SchemaDrift => "SCHEMA_DRIFT",
        SchemaDriftQuarantined => "SCHEMA_DRIFT_QUARANTINED",
        /// No quarantined drift of the caller's tenant has that id or names that stream (MEDULLA-TYPED-PACKS-R806).
        DriftNotFound => "DRIFT_NOT_FOUND",
        /// A repair activation names no approval receipt, or the approval is not a decided one binding the candidate (MEDULLA-TYPED-PACKS-R806).
        RepairApprovalMissing => "REPAIR_APPROVAL_MISSING",
        /// A repair activation's approved digest is not the digest of the candidate the drift derives (MEDULLA-TYPED-PACKS-R806).
        RepairDigestMismatch => "REPAIR_DIGEST_MISMATCH",
        SqliteSnapshotUnstable => "SQLITE_SNAPSHOT_UNSTABLE",
        SqliteWatermarkInvalid => "SQLITE_WATERMARK_INVALID",
        StaleAgentLibraryRevision => "STALE_AGENT_LIBRARY_REVISION",
        StaleContentVersion => "STALE_CONTENT_VERSION",
        StaleOutboxLease => "STALE_OUTBOX_LEASE",
        /// MEDULLA-DURABLE-KERNEL-R031.2.1: the serving projection of a graph is at a version above
        /// its authoritative durable version; the commit is refused rather than stamped from RAM.
        ServingProjectionAhead => "SERVING_PROJECTION_AHEAD",
        /// MEDULLA-IDENTITY-R760.8: a governance record is written only by the System identity; the
        /// refusal names the record kind.
        PolicyDenied => "POLICY_DENIED",
        /// MEDULLA-TYPED-PACKS-R102.8: a connector-surface node authors a property the engine stamps.
        ContractShaclViolation => "CONTRACT_SHACL_VIOLATION",
        /// MEDULLA-DURABLE-KERNEL-R068.1: a retry meets its own multi-graph saga still Prepared and the
        /// engine will not run it a second time; the refusal names the saga.
        SagaPreparedRequiresResolution => "SAGA_PREPARED_REQUIRES_RESOLUTION",
        /// MEDULLA-DURABLE-KERNEL-R884.1: a store file refuses every write since an I/O error; only a
        /// new start of the engine opens it again.
        StorageFaultLatched => "STORAGE_FAULT_LATCHED",
        /// MEDULLA-DURABLE-KERNEL-R068.6: a commit over several graphs stopped after a graph was written; the
        /// refusal names the written graphs and the one that refused, and a repeated `Commit` finishes it.
        TransactionPartiallyCommitted => "TRANSACTION_PARTIALLY_COMMITTED",
        StateBudgetExceeded => "STATE_BUDGET_EXCEEDED",
        StatechartNoTransition => "STATECHART_NO_TRANSITION",
        /// MEDULLA-INCREMENTAL-VIEWS-R008.2: an incremental view disagreed with a recompute and fell back to recompute.
        ShadowMismatch => "SHADOW_MISMATCH",
        /// MEDULLA-INCREMENTAL-VIEWS-R010.3: a `view:<name>` feed names a plan view that is not defined.
        MatviewUnknown => "MATVIEW_UNKNOWN",
        StaleMappingReference => "STALE_MAPPING_REFERENCE",
        StaleRoute => "STALE_ROUTE",
        StrategyCardLicenceMissing => "STRATEGY_CARD_LICENCE_MISSING",
        SchedulerConfigInvalid => "SCHEDULER_CONFIG_INVALID",
        SummaryAdmissionMissing => "SUMMARY_ADMISSION_MISSING",
        SummaryLimitExceeded => "SUMMARY_LIMIT_EXCEEDED",
        SummaryLimitInvalid => "SUMMARY_LIMIT_INVALID",
        TaskAckLeaseExpired => "TASK_ACK_LEASE_EXPIRED",
        TaskAckNotClaimed => "TASK_ACK_NOT_CLAIMED",
        TaskDuplicate => "TASK_DUPLICATE",
        TaskLeaseZero => "TASK_LEASE_ZERO",
        TaskQueueNameBlank => "TASK_QUEUE_NAME_BLANK",
        TenantDenied => "TENANT_DENIED",
        TelemetryUnavailable => "TELEMETRY_UNAVAILABLE",
        TelemetryWindowTooLarge => "TELEMETRY_WINDOW_TOO_LARGE",
        TenantScopeRequired => "TENANT_SCOPE_REQUIRED",
        Timeout => "TIMEOUT",
        TransitionRefused => "TRANSITION_REFUSED",
        TranscriptBaseConflict => "TRANSCRIPT_BASE_CONFLICT",
        TranscriptEventConflict => "TRANSCRIPT_EVENT_CONFLICT",
        TranscriptNotFinal => "TRANSCRIPT_NOT_FINAL",
        TranscriptStale => "TRANSCRIPT_STALE",
        UnknownMappingReference => "UNKNOWN_MAPPING_REFERENCE",
        UnknownPackEntry => "UNKNOWN_PACK_ENTRY",
        UnknownRelationshipReference => "UNKNOWN_RELATIONSHIP_REFERENCE",
        UnsupportedCoalition => "UNSUPPORTED_COALITION",
        UqlEClusterNoVector => "UQL_E_CLUSTER_NO_VECTOR",
        UsageCursorInvalid => "USAGE_CURSOR_INVALID",
        UsageCursorStale => "USAGE_CURSOR_STALE",
        UsageQueryInvalid => "USAGE_QUERY_INVALID",
        UqlEDecayNoTime => "UQL_E_DECAY_NO_TIME",
        UqlGroupLimit => "UQL_GROUP_LIMIT",
        UqlSkipLimit => "UQL_SKIP_LIMIT",
        UqlUnknownField => "UQL_UNKNOWN_FIELD",
        WalletKeyTrustNotFound => "WALLET_KEY_TRUST_NOT_FOUND",
        WebBackendInvalid => "WEB_BACKEND_INVALID",
        WebResultUrlMissing => "WEB_RESULT_URL_MISSING",
        WebSelectionBudgetInvalid => "WEB_SELECTION_BUDGET_INVALID",
        WebSelectionNoCandidates => "WEB_SELECTION_NO_CANDIDATES",
        WebSelectionQueryMissing => "WEB_SELECTION_QUERY_MISSING",
        WebSelectionTooManyCandidates => "WEB_SELECTION_TOO_MANY_CANDIDATES",
        WorkflowDigestInvalid => "WORKFLOW_DIGEST_INVALID",
        WorkstreamPrincipalMismatch => "WORKSTREAM_PRINCIPAL_MISMATCH",
        WorkflowIdMissing => "WORKFLOW_ID_MISSING",
        WorkflowIdentityUnknown => "WORKFLOW_IDENTITY_UNKNOWN",
        WorkflowUnauthorized => "WORKFLOW_UNAUTHORIZED",
        WorkflowVersionMissing => "WORKFLOW_VERSION_MISSING",
        WorkerAlreadyRegistered => "WORKER_ALREADY_REGISTERED",
        WorkerClockRegression => "WORKER_CLOCK_REGRESSION",
        WorkerExpired => "WORKER_EXPIRED",
        WorkerRegistrationInvalid => "WORKER_REGISTRATION_INVALID",
        WorkerTtlInvalid => "WORKER_TTL_INVALID",
        WorkerUnknown => "WORKER_UNKNOWN",
        /// MEDULLA-INGEST-WORKER-R604.4: a claim that would drop the reserved hot-spare count.
        AdmitHeldForReserve => "ADMIT_HELD_FOR_RESERVE",
        /// MEDULLA-INGEST-WORKER-R604.3: a claim whose worker is sized to zero slots.
        WorkerCapacityZero => "WORKER_CAPACITY_ZERO",
        WriteConflict => "WRITE_CONFLICT",
        WriteConflictUnmergeable => "WRITE_CONFLICT_UNMERGEABLE",
        DurableUnitRunConflict => "DURABLE_UNIT_RUN_CONFLICT",
        DurableUnitRunMissing => "DURABLE_UNIT_RUN_MISSING",
        RunTraceShapeInvalid => "RUN_TRACE_SHAPE_INVALID",
        /// A terminal commit's run trace receipt does not decode or names another run (MEDULLA-DECISION-ENGINE-R133.8).
        RunTraceInvalid => "RUN_TRACE_INVALID",
        /// A recursive trace snapshot names a parent or child that is absent, an unlinked pair or a node of another snapshot (MEDULLA-DECISION-ENGINE-R133.7.1).
        TraceIncompleteAncestry => "TRACE_INCOMPLETE_ANCESTRY",
        /// A recursive trace snapshot's parent links form a cycle (MEDULLA-DECISION-ENGINE-R133.7.1).
        TraceCycle => "TRACE_CYCLE",
        /// A recursive trace node carries a digest that is not 64 lowercase hex characters (MEDULLA-DECISION-ENGINE-R133.7.1).
        TraceMissingDigest => "TRACE_MISSING_DIGEST",
        /// A trace critique projection names a content field the caller may not read (MEDULLA-DECISION-ENGINE-R133.7.3).
        TraceProjectionUnauthorized => "TRACE_PROJECTION_UNAUTHORIZED",
        /// A trace critique cursor belongs to another root, snapshot, revision or kind filter (MEDULLA-DECISION-ENGINE-R133.7.3).
        TraceStaleCursor => "TRACE_STALE_CURSOR",
        /// A trace critique names a snapshot id or revision the root does not carry (MEDULLA-DECISION-ENGINE-R133.7.3).
        TraceSnapshotMismatch => "TRACE_SNAPSHOT_MISMATCH",
        StepDigestInvalid => "STEP_DIGEST_INVALID",
        StepOrderInvalid => "STEP_ORDER_INVALID",
        ValidityInverted => "VALIDITY_INVERTED",
        WindowContentConflict => "WINDOW_CONTENT_CONFLICT",
        WindowRunRevisionMismatch => "WINDOW_RUN_REVISION_MISMATCH",
        WorkQueueFull => "WORK_QUEUE_FULL",
        KernelInputNonfinite => "KERNEL_INPUT_NONFINITE",
        StateCovarianceInvalid => "STATE_COVARIANCE_INVALID",
        StateDimensionMismatch => "STATE_DIMENSION_MISMATCH",
        StateRetryConflict => "STATE_RETRY_CONFLICT",
        StateRevisionUnsupported => "STATE_REVISION_UNSUPPORTED",
        StateNoiseCorrelated => "STATE_NOISE_CORRELATED",
        StateTransformInvalid => "STATE_TRANSFORM_INVALID",
        StateUnitMismatch => "STATE_UNIT_MISMATCH",
        StateFactorOrder => "STATE_FACTOR_ORDER",
        StateFutureLeak => "STATE_FUTURE_LEAK",
        StateWarmup => "STATE_WARMUP",
        StateRetuneBudget => "STATE_RETUNE_BUDGET",
        StateWindowInvalid => "STATE_WINDOW_INVALID",
        StateModelUnregistered => "STATE_MODEL_UNREGISTERED",
        StateJacobianInvalid => "STATE_JACOBIAN_INVALID",
        StateDomainViolation => "STATE_DOMAIN_VIOLATION",
        StateCheckpointStale => "STATE_CHECKPOINT_STALE",
        StateSchemaUnavailable => "STATE_SCHEMA_UNAVAILABLE",
        KernelStateBudget => "KERNEL_STATE_BUDGET",
        KernelWorkBudget => "KERNEL_WORK_BUDGET",
        KernelParamInvalid => "KERNEL_PARAM_INVALID",
        KernelSingular => "KERNEL_SINGULAR",
        CarrierSignatureInvalid => "CARRIER_SIGNATURE_INVALID",
        ChildTargetTerminal => "CHILD_TARGET_TERMINAL",
        EnvelopeFieldMissing => "ENVELOPE_FIELD_MISSING",
        ChangeEnvelopeContextMismatch => "CHANGE_ENVELOPE_CONTEXT_MISMATCH",
        RevisionConflict => "REVISION_CONFLICT",
        LifecycleTransitionInvalid => "LIFECYCLE_TRANSITION_INVALID",
        LifecycleRetiredTerminal => "LIFECYCLE_RETIRED_TERMINAL",
        LifecycleStateMalformed => "LIFECYCLE_STATE_MALFORMED",
        WithdrawnNotAllowed => "WITHDRAWN_NOT_ALLOWED",
        HeadKindNotStatistical => "HEAD_KIND_NOT_STATISTICAL",
        ToolSubsetCapabilityUncoverable => "TOOL_SUBSET_CAPABILITY_UNCOVERABLE",
        ToolSubsetBudgetExceeded => "TOOL_SUBSET_BUDGET_EXCEEDED",
        CertificateModelDigestMismatch => "CERTIFICATE_MODEL_DIGEST_MISMATCH",
        CertificateBranchBudgetExceeded => "CERTIFICATE_BRANCH_BUDGET_EXCEEDED",
        AnswerRankingVerifierNamed => "ANSWER_RANKING_VERIFIER_NAMED",
        AnswerRankingTooFewCandidates => "ANSWER_RANKING_TOO_FEW_CANDIDATES",
        AnswerRankingRevisionBoundExceeded => "ANSWER_RANKING_REVISION_BOUND_EXCEEDED",
        AnswerRankingInvalidRetain => "ANSWER_RANKING_INVALID_RETAIN",
        AnswerRankingDuplicateCandidate => "ANSWER_RANKING_DUPLICATE_CANDIDATE",
        AnswerRankingUnknownCandidate => "ANSWER_RANKING_UNKNOWN_CANDIDATE",
        AnswerRankingDuplicateComparison => "ANSWER_RANKING_DUPLICATE_COMPARISON",
        AnswerRankingIncompleteComparisons => "ANSWER_RANKING_INCOMPLETE_COMPARISONS",
        ContextBudgetExhausted => "CONTEXT_BUDGET_EXHAUSTED",
        ContextBudgetTooManyItems => "CONTEXT_BUDGET_TOO_MANY_ITEMS",
        TriageNoSymbolMatch => "TRIAGE_NO_SYMBOL_MATCH",
        TriageNoOwner => "TRIAGE_NO_OWNER",
        TriageInsufficientEvidence => "TRIAGE_INSUFFICIENT_EVIDENCE",
        EncodeTooManyCapabilities => "ENCODE_TOO_MANY_CAPABILITIES",
        PolicyInvalidRecord => "POLICY_INVALID_RECORD",
        PolicySparqlMaskUnsupported => "POLICY_SPARQL_MASK_UNSUPPORTED",
        PolicyCapabilityMissing => "POLICY_CAPABILITY_MISSING",
        PolicyCaptureDisabled => "POLICY_CAPTURE_DISABLED",
        PolicyTrainDisabled => "POLICY_TRAIN_DISABLED",
        PolicyLogprobsUnsupported => "POLICY_LOGPROBS_UNSUPPORTED",
        PolicySamplerMismatch => "POLICY_SAMPLER_MISMATCH",
        PolicyTrajectoryMissing => "POLICY_TRAJECTORY_MISSING",
        PolicyTrajectoryLengthMismatch => "POLICY_TRAJECTORY_LENGTH_MISMATCH",
        PolicyBlobMissing => "POLICY_BLOB_MISSING",
        PolicyRecordMissing => "POLICY_RECORD_MISSING",
        PolicyRunNotSucceeded => "POLICY_RUN_NOT_SUCCEEDED",
        PolicyCaptureIneligible => "POLICY_CAPTURE_INELIGIBLE",
        PolicyRecordTampered => "POLICY_RECORD_TAMPERED",
        PolicyEvaluationOverlapsTraining => "POLICY_EVALUATION_OVERLAPS_TRAINING",
        PolicySplitOverlap => "POLICY_SPLIT_OVERLAP",
        PolicySubjectUnsupported => "POLICY_SUBJECT_UNSUPPORTED",
        /// A query policy of a graph binds the caller, and the method or the form of the request is not one that applies it (MEDULLA-FEDERATED-QUERY-R706.13).
        PolicyRewriteUnsupportedQuery => "POLICY_REWRITE_UNSUPPORTED_QUERY",
        /// A `QueryPolicy` or promoted classification record in the tenant graph is malformed (MEDULLA-FEDERATED-QUERY-R706.7).
        PolicyRecordInvalid => "POLICY_RECORD_INVALID",
        /// A `QueryPolicy` names a tag the tenant has not registered as a `marking:<tag>` node (MEDULLA-FEDERATED-QUERY-R706.4).
        PolicyTagUnknown => "POLICY_TAG_UNKNOWN",
        /// The row filter of a `QueryPolicy` names a column that no row and no schema of its graph knows (MEDULLA-FEDERATED-QUERY-R706.13).
        PolicyNameUnknown => "POLICY_NAME_UNKNOWN",
        /// A shape `QueryPolicy` is too large, does not parse or cannot be evaluated (MEDULLA-FEDERATED-QUERY-R706.10).
        PolicyShapeInvalid => "POLICY_SHAPE_INVALID",
        /// A result node violates a `refuse` shape `QueryPolicy`; the request returns no rows (MEDULLA-FEDERATED-QUERY-R706.10).
        PolicyViolation => "POLICY_VIOLATION",
        ClaimIllegalTransition => "CLAIM_ILLEGAL_TRANSITION",
        ClaimGuardNotMet => "CLAIM_GUARD_NOT_MET",
        ClaimNotFound => "CLAIM_NOT_FOUND",
        EvidenceNoChannel => "EVIDENCE_NO_CHANNEL",
        EvidenceWeightOutOfRange => "EVIDENCE_WEIGHT_OUT_OF_RANGE",
        /// A proof receipt is malformed, is off the `process` channel or has `supports: false` (MEDULLA-DECISION-ENGINE-R652.10).
        ProofReceiptInvalid => "PROOF_RECEIPT_INVALID",
        /// A `pass` proof receipt whose proof still holds an unfinished step (MEDULLA-DECISION-ENGINE-R652.10).
        ProofSorryPresent => "PROOF_SORRY_PRESENT",
        /// A claim's content is not a formalization the prover backend admits
        /// — a testimony record, an empirical measurement, or unformalized
        /// natural language (MEDULLA-LEAN-JUSTIFICATION-R002). The claim's
        /// evidence class is left unchanged.
        ClaimNotDecidable => "CLAIM_NOT_DECIDABLE",
        /// Prover backend work exhausted the `reasoning.prover_max_steps`
        /// derivation budget; the pass returns a partial proof, never a
        /// silent full proof (MEDULLA-LEAN-JUSTIFICATION-R004).
        ProverBudgetExceeded => "PROVER_BUDGET_EXCEEDED",
        /// The prover backend is unavailable: the door endpoint or the
        /// toolchain pin is absent, the door is unreachable, the connector
        /// refused its toolchain (`TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`)
        /// or the check timed out (`CHECK_TIMEOUT`); prior justification
        /// state is served unchanged (MEDULLA-LEAN-JUSTIFICATION-R001/R004).
        ProverUnavailable => "PROVER_UNAVAILABLE",
        /// A claimed proof digest does not verify against the check the
        /// backend reported — the pack payload verification's actual digest
        /// mismatch (MEDULLA-LEAN-JUSTIFICATION-R005). Reserved for it: a
        /// `sorry`-marked proof travels as its failing receipt, never refused
        /// with this code (MEDULLA-LEAN-JUSTIFICATION-R007 rule 5).
        ProofDigestMismatch => "PROOF_DIGEST_MISMATCH",
        /// A read whose serving generation differs from the generation the
        /// proof was checked under refuses this code, and never silently
        /// drops the claim to unproven (MEDULLA-LEAN-JUSTIFICATION-R003;
        /// MEDULLA-FEDERATED-QUERY-R006).
        ProofGenerationStale => "PROOF_GENERATION_STALE",
        /// The lean-mcp connector's own tool-level refusal, passed through to
        /// the caller unchanged — never a prover refusal code and never a
        /// result (MEDULLA-LEAN-JUSTIFICATION-R001/R007; CONN-LEAN-MCP-R001):
        /// the declaration needs the file that holds it.
        DeclarationNeedsFile => "DECLARATION_NEEDS_FILE",
        /// The connector's tool-level refusal passed through unchanged
        /// (MEDULLA-LEAN-JUSTIFICATION-R001; CONN-LEAN-MCP-R001): the
        /// declaration is not a plain name.
        DeclarationInvalid => "DECLARATION_INVALID",
        /// The connector's tool-level refusal passed through unchanged
        /// (MEDULLA-LEAN-JUSTIFICATION-R001; CONN-LEAN-MCP-R001): the file
        /// does not exist.
        FileNotFound => "FILE_NOT_FOUND",
        /// The connector's tool-level refusal passed through unchanged
        /// (MEDULLA-LEAN-JUSTIFICATION-R001; CONN-LEAN-MCP-R001): the project
        /// does not exist.
        ProjectNotFound => "PROJECT_NOT_FOUND",
        /// The connector's tool-level refusal passed through unchanged
        /// (MEDULLA-LEAN-JUSTIFICATION-R001; CONN-LEAN-MCP-R001): the path is
        /// outside the connector's workspace.
        PathOutsideWorkspace => "PATH_OUTSIDE_WORKSPACE",
        /// The connector's tool-level refusal passed through unchanged
        /// (MEDULLA-LEAN-JUSTIFICATION-R001; CONN-LEAN-MCP-R001): the scope
        /// holds too many theorems to audit.
        TooManyDeclarations => "TOO_MANY_DECLARATIONS",
        ArtifactSealViolation => "ARTIFACT_SEAL_VIOLATION",
        LoopNotFound => "LOOP_NOT_FOUND",
        LoopStateUnknown => "LOOP_STATE_UNKNOWN",
        LoopLeaseHeld => "LOOP_LEASE_HELD",
        LoopLeaseStale => "LOOP_LEASE_STALE",
        LoopNotClaimable => "LOOP_NOT_CLAIMABLE",
        GapNotFound => "GAP_NOT_FOUND",
        GapAlreadySettled => "GAP_ALREADY_SETTLED",
        GapNotOffered => "GAP_NOT_OFFERED",
        EnrichmentNotScheduled => "ENRICHMENT_NOT_SCHEDULED",
        CardUngrounded => "CARD_UNGROUNDED",
        CardFactUnknown => "CARD_FACT_UNKNOWN",
        InvalidConfidence => "INVALID_CONFIDENCE",
        InvalidIdentifier => "INVALID_IDENTIFIER",
        TaxonomyEmpty => "TAXONOMY_EMPTY",
        TopicExamplesTooFew => "TOPIC_EXAMPLES_TOO_FEW",
        ProjectionRuleUnknownTaxonomy => "PROJECTION_RULE_UNKNOWN_TAXONOMY",
        KnobOutOfBounds => "KNOB_OUT_OF_BOUNDS",
        VectorDimensionMismatch => "VECTOR_DIMENSION_MISMATCH",
        RatchetNoBaseline => "RATCHET_NO_BASELINE",
        BeliefClaimNotFound => "BELIEF_CLAIM_NOT_FOUND",
        BeliefPremiseMissing => "BELIEF_PREMISE_MISSING",
        ContradictionStatusOrder => "CONTRADICTION_STATUS_ORDER",
        QueryUnscopable => "QUERY_UNSCOPABLE",
        MetadataUntyped => "METADATA_UNTYPED",
        MetadataPrincipalUnknown => "METADATA_PRINCIPAL_UNKNOWN",
        MetadataSchemaInvalid => "METADATA_SCHEMA_INVALID",
        UnitOutOfScope => "UNIT_OUT_OF_SCOPE",
        LayerCycle => "LAYER_CYCLE",
        InvalidCommitDigest => "INVALID_COMMIT_DIGEST",
        CodeMapStale => "CODE_MAP_STALE",
        CodeMapInvalid => "CODE_MAP_INVALID",
        RuleVersionUnsupported => "RULE_VERSION_UNSUPPORTED",
        AdmittedRequestDigestMismatch => "ADMITTED_REQUEST_DIGEST_MISMATCH",
        AdmittedRequestTooLarge => "ADMITTED_REQUEST_TOO_LARGE",
        EffectReceiptConflict => "EFFECT_RECEIPT_CONFLICT",
        EffectReceiptMismatch => "EFFECT_RECEIPT_MISMATCH",
        GraphShardFormatUpgradeRequired => "GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED",
        IngestJobInvalid => "INGEST_JOB_INVALID",
        /// MEDULLA-IDENTITY-R761.1: a job's originator is no longer registered, or holds none of
        /// the scopes the job's authority record names; the job ends failed under this code.
        JobAuthorityRevoked => "JOB_AUTHORITY_REVOKED",
        /// MEDULLA-IDENTITY-R761.1: the originator holds some but not all of the scopes the job's
        /// authority record names; the job ends failed under this code.
        JobAuthorityNarrowed => "JOB_AUTHORITY_NARROWED",
        IngestQueueFull => "INGEST_QUEUE_FULL",
        /// MEDULLA-INGEST-WORKER-R001.9: the reason of a dead-lettered ingest task whose attempts ran out.
        IngestRetriesExhausted => "INGEST_RETRIES_EXHAUSTED",
        /// MEDULLA-INGEST-WORKER-R606.4: a batch with a blank connector, or a record with no
        /// `provenance.connector`; distinct from `ATOM_PROVENANCE_MISSING`.
        MaterializeNoProvenance => "MATERIALIZE_NO_PROVENANCE",
        /// MEDULLA-INGEST-WORKER-R001.12: the reason of a dead-lettered ingest task whose lease lapsed on every attempt.
        LeaseExpiredExhausted => "LEASE_EXPIRED_EXHAUSTED",
        /// MEDULLA-INGEST-WORKER-R700.4: a file over `ingest.reader_max_bytes`.
        ReaderTooLarge => "READER_TOO_LARGE",
        /// MEDULLA-INGEST-WORKER-R700.4: an encrypted document, never read and never skipped.
        ReaderEncrypted => "READER_ENCRYPTED",
        /// MEDULLA-INGEST-WORKER-R700.4: a media type no reader is registered for.
        ReaderUnsupportedMediaType => "READER_UNSUPPORTED_MEDIA_TYPE",
        /// MEDULLA-INGEST-WORKER-R700.4: a file the reader cannot parse.
        ReaderCorrupt => "READER_CORRUPT",
        IngestTenantMismatch => "INGEST_TENANT_MISMATCH",
        DataPrepDeclarationInvalid => "DATA_PREP_DECLARATION_INVALID",
        DataPrepDeclarationTooLarge => "DATA_PREP_DECLARATION_TOO_LARGE",
        WorkItemClaimStale => "WORK_ITEM_CLAIM_STALE",
        CheckpointFenceStale => "CHECKPOINT_FENCE_STALE",
        CheckpointMemoryRefMissing => "CHECKPOINT_MEMORY_REF_MISSING",
        CheckpointDigestMismatch => "CHECKPOINT_DIGEST_MISMATCH",
        WorkItemKindUnknown => "WORK_ITEM_KIND_UNKNOWN",
        /// MEDULLA-ORCH-VOCAB-R812.2: a stored work item status no lifecycle state names.
        WorkItemStatusUnknown => "WORK_ITEM_STATUS_UNKNOWN",
        MetastoreSpecInvalid => "METASTORE_SPEC_INVALID",
        /// MEDULLA-FEDERATED-QUERY-R077.2 and R077.6.4: a column that cannot be embedded.
        ColumnTypeUnsupported => "COLUMN_TYPE_UNSUPPORTED",
        /// MEDULLA-FEDERATED-QUERY-R077.2: a semantic binding names a column absent from its table schema.
        ColumnUnknown => "COLUMN_UNKNOWN",
        /// MEDULLA-FEDERATED-QUERY-R077.6.4: a pinned advice read whose counters belong to another schema revision.
        SchemaRevisionStale => "SCHEMA_REVISION_STALE",
        PartitionLimitExceeded => "PARTITION_LIMIT_EXCEEDED",
        SchemaIncompatible => "SCHEMA_INCOMPATIBLE",
        UnsupportedTableLayout => "UNSUPPORTED_TABLE_LAYOUT",
        TurtleInvalid => "TURTLE_INVALID",
        // MEDULLA-CQ-XSRC-R008.4: the CrossSourceQuestion refusals.
        CqXsrcItemWithoutSource => "CQ_XSRC_ITEM_WITHOUT_SOURCE",
        CqXsrcUnknownQuestion => "CQ_XSRC_UNKNOWN_QUESTION",
        ReadbackDenied => "READBACK_DENIED",
        ReadbackMismatch => "READBACK_MISMATCH",
        ReadbackPartial => "READBACK_PARTIAL",
        ReadbackStale => "READBACK_STALE",
        ProcessModelUnknown => "PROCESS_MODEL_UNKNOWN",
        SupersessionUnknownFact => "SUPERSESSION_UNKNOWN_FACT",
        /// MEDULLA-REPO-INGEST-R002.651.2: a supersession edge without its superseded mark, or the mark without its edge.
        SupersessionUnpaired => "SUPERSESSION_UNPAIRED",
        DeadLetterUnknownItem => "DEAD_LETTER_UNKNOWN_ITEM",
        /// MEDULLA-REPO-INGEST-R002.651.3: a non-ingest queue, a `limit` outside 1 to 1000, an empty
        /// `item_ids` or more than 1000 ids.
        DeadLetterRequestInvalid => "DEAD_LETTER_REQUEST_INVALID",
        /// MEDULLA-INGEST-WORKER-R605.4: a drain page ack below the stored checkpoint, or of a closed
        /// drain; nothing is enqueued or written.
        DrainCursorStale => "DRAIN_CURSOR_STALE",
        /// MEDULLA-INGEST-WORKER-R605.5: a drain id that names no drain of the verified tenant.
        DrainUnknown => "DRAIN_UNKNOWN",
        /// MEDULLA-REPO-INGEST-R006.6: a paper intake firing whose run id already holds a queue row.
        PaperIntakeDuplicateRun => "PAPER_INTAKE_DUPLICATE_RUN",
        EnvelopeSourceMissing => "ENVELOPE_SOURCE_MISSING",
        HydrationBindingMismatch => "HYDRATION_BINDING_MISMATCH",
        SkillCapabilityUnresolved => "SKILL_CAPABILITY_UNRESOLVED",
        /// A breaking skill upgrade names no declared migration (MEDULLA-TYPED-PACKS-R100.101).
        SkillBreakingNoMigration => "SKILL_BREAKING_NO_MIGRATION",
        /// A held skill admission no longer matches the consumer contract or package in force (MEDULLA-TYPED-PACKS-R100.101).
        SkillConsumerContractChanged => "SKILL_CONSUMER_CONTRACT_CHANGED",
        /// Two skill edit patches overlap, or two insertions share one point (MEDULLA-TYPED-PACKS-R100.100).
        SkillPatchOverlap => "SKILL_PATCH_OVERLAP",
        /// A skill edit patch splits a character or breaks the source's line-ending style (MEDULLA-TYPED-PACKS-R100.100).
        SkillPatchAnchorInvalid => "SKILL_PATCH_ANCHOR_INVALID",
        /// A skill edit names a source digest other than the bytes it would patch (MEDULLA-TYPED-PACKS-R100.100).
        SkillSourceStale => "SKILL_SOURCE_STALE",
        /// A skill edit span lies outside the source, or the edited source is over the bound (MEDULLA-TYPED-PACKS-R100.100).
        SkillSpanUnknown => "SKILL_SPAN_UNKNOWN",
        /// A skill migration is bound to another change or its receipt did not pass (MEDULLA-TYPED-PACKS-R100.101).
        SkillMigrationReceiptInvalid => "SKILL_MIGRATION_RECEIPT_INVALID",
        /// A skill binding no longer matches its compilation (MEDULLA-REPO-INGEST-R002.1.3).
        SkillBindingStale => "SKILL_BINDING_STALE",
        SkillCycle => "SKILL_CYCLE",
        SkillDependencyUnresolved => "SKILL_DEPENDENCY_UNRESOLVED",
        SkillSpanMissing => "SKILL_SPAN_MISSING",
        SkillStepIdDuplicate => "SKILL_STEP_ID_DUPLICATE",
        SkillStepIdMissing => "SKILL_STEP_ID_MISSING",
        SkillTypeUnsupported => "SKILL_TYPE_UNSUPPORTED",
        // Codes method contracts declared without registering them here, so the
        // served boundary reported each as an unclassified INTERNAL.
        AccessCheckUnavailable => "ACCESS_CHECK_UNAVAILABLE",
        ByteCeilingTooSmall => "BYTE_CEILING_TOO_SMALL",
        CodeAnchorUnknown => "CODE_ANCHOR_UNKNOWN",
        CodeDepthExceeded => "CODE_DEPTH_EXCEEDED",
        ContextItemCostInvalid => "CONTEXT_ITEM_COST_INVALID",
        /// MEDULLA-FEDERATED-QUERY-R704.4: an `agent_ref` with no definition node in the caller's view.
        ScopeAgentUnknown => "SCOPE_AGENT_UNKNOWN",
        /// MEDULLA-FEDERATED-QUERY-R704.4: a knowledge set a scope names has no unexpired grant
        /// naming the caller for the requested operation. Access is denied by default, and an
        /// unknown set, a missing grant and an expired one answer alike.
        ResourceAccessDenied => "RESOURCE_ACCESS_DENIED",
        /// MEDULLA-FEDERATED-QUERY-R704.4: a knowledge scope names a set the caller cannot see. A set of
        /// another tenant and a set that does not exist answer this one code with one detail, so the
        /// refusal is no existence oracle.
        ScopeSetUnknown => "SCOPE_SET_UNKNOWN",
        CorpusLineageTooDeep => "CORPUS_LINEAGE_TOO_DEEP",
        CorpusRegexTooComplex => "CORPUS_REGEX_TOO_COMPLEX",
        CorpusScopeDenied => "CORPUS_SCOPE_DENIED",
        DiscoverPlannerUnconfigured => "DISCOVER_PLANNER_UNCONFIGURED",
        DocumentSetNotFound => "DOCUMENT_SET_NOT_FOUND",
        DocumentSetQueryNotReadOnly => "DOCUMENT_SET_QUERY_NOT_READ_ONLY",
        ExternalPlacementForbidden => "EXTERNAL_PLACEMENT_FORBIDDEN",
        ExpansionFanoutExceeded => "EXPANSION_FANOUT_EXCEEDED",
        ExpansionProviderFailed => "EXPANSION_PROVIDER_FAILED",
        ExpansionProviderUnconfigured => "EXPANSION_PROVIDER_UNCONFIGURED",
        ExternalKindMismatch => "EXTERNAL_KIND_MISMATCH",
        ExternalKindUnsupported => "EXTERNAL_KIND_UNSUPPORTED",
        ExternalMappingStale => "EXTERNAL_MAPPING_STALE",
        ExternalReportForged => "EXTERNAL_REPORT_FORGED",
        ExternalSourceOutOfScope => "EXTERNAL_SOURCE_OUT_OF_SCOPE",
        ExternalTermDuplicate => "EXTERNAL_TERM_DUPLICATE",
        IndexUnavailable => "INDEX_UNAVAILABLE",
        LineageEventMalformed => "LINEAGE_EVENT_MALFORMED",
        // MEDULLA-FEDERATED-QUERY-R058.7: a correction without the certify scope.
        NlCorrectionUnauthorized => "NL_CORRECTION_UNAUTHORIZED",
        // MEDULLA-FEDERATED-QUERY-R058.6: the certified-definition loop ended in a mismatch.
        NlDefinitionConflict => "NL_DEFINITION_CONFLICT",
        NlMutationRefused => "NL_MUTATION_REFUSED",
        NlPlannerUnconfigured => "NL_PLANNER_UNCONFIGURED",
        NlQueryStepsExhausted => "NL_QUERY_STEPS_EXHAUSTED",
        NlStepsInvalid => "NL_STEPS_INVALID",
        ProfileNotFound => "PROFILE_NOT_FOUND",
        ProfileNotVisible => "PROFILE_NOT_VISIBLE",
        ProfileRevisionConflict => "PROFILE_REVISION_CONFLICT",
        ProposalCursorInvalid => "PROPOSAL_CURSOR_INVALID",
        /// MEDULLA-ORCH-VOCAB-R820.2: a `RunMetrics` cursor that is not a page cursor of that read.
        CursorInvalid => "CURSOR_INVALID",
        /// MEDULLA-ORCH-VOCAB-R820.3: a usage limit knob is unset or not positive.
        UsageLimitsUnset => "USAGE_LIMITS_UNSET",
        QueryTextTooLong => "QUERY_TEXT_TOO_LONG",
        /// A `Discover` seed is absent or hidden from the caller; one code for both causes (MEDULLA-FEDERATED-QUERY-R741.2).
        SeedNotVisible => "SEED_NOT_VISIBLE",
        /// A `Discover` request names more than 64 seeds (MEDULLA-FEDERATED-QUERY-R741.2).
        SeedLimitExceeded => "SEED_LIMIT_EXCEEDED",
        /// A `Discover` hop filter has an oversized list, an empty entry or a language that is not a BCP 47 tag (MEDULLA-FEDERATED-QUERY-R741.2).
        HopFilterInvalid => "HOP_FILTER_INVALID",
        RerankKExceeded => "RERANK_K_EXCEEDED",
        RerankScorerVersionMismatch => "RERANK_SCORER_VERSION_MISMATCH",
        SourceCoverageHopBudgetInvalid => "SOURCE_COVERAGE_HOP_BUDGET_INVALID",
        SourceCoverageNoClasses => "SOURCE_COVERAGE_NO_CLASSES",
        SourceCoverageTooManyClasses => "SOURCE_COVERAGE_TOO_MANY_CLASSES",
        /// A foreign source the caller cannot see: unregistered and unshared look alike (MEDULLA-UNIFIED-DATA-PLANE-R765).
        SourceNotFound => "SOURCE_NOT_FOUND",
        /// Only the owner of a foreign source shares or unshares it (MEDULLA-UNIFIED-DATA-PLANE-R765).
        SourceOwnerRequired => "SOURCE_OWNER_REQUIRED",
        StaleSourceRevision => "STALE_SOURCE_REVISION",
        ViewportCapExceeded => "VIEWPORT_CAP_EXCEEDED",
        ViewportInvalid => "VIEWPORT_INVALID",
        VisualStateCrossTenant => "VISUAL_STATE_CROSS_TENANT",
        VisualStateStale => "VISUAL_STATE_STALE",
        LineageSqlTooLarge => "LINEAGE_SQL_TOO_LARGE",
        LineageSqlUnparseable => "LINEAGE_SQL_UNPARSEABLE",
        LineageSqlNotAQuery => "LINEAGE_SQL_NOT_A_QUERY",
        LineageDepthInvalid => "LINEAGE_DEPTH_INVALID",
        LineageCatalogAmbiguous => "LINEAGE_CATALOG_AMBIGUOUS",
        LineageCatalogMissing => "LINEAGE_CATALOG_MISSING",
        LineageImpactTooLarge => "LINEAGE_IMPACT_TOO_LARGE",
        /// A cross-source question names a class the request graph's schema does not name (MEDULLA-CQ-XSRC-R011).
        CqClassUnknown => "CQ_CLASS_UNKNOWN",
        // MEDULLA-DECISION-ENGINE-R615.6: the write-back approval queue refusals.
        InvalidWritebackIdentifier => "INVALID_WRITEBACK_IDENTIFIER",
        InvalidWritebackAsOf => "INVALID_WRITEBACK_AS_OF",
        WritebackDuplicateExternalId => "WRITEBACK_DUPLICATE_EXTERNAL_ID",
        WritebackTenantMismatch => "WRITEBACK_TENANT_MISMATCH",
        WritebackQueueTransitionRefused => "WRITEBACK_QUEUE_TRANSITION_REFUSED",
        WritebackQueueUnknown => "WRITEBACK_QUEUE_UNKNOWN",
        WritebackQueueExists => "WRITEBACK_QUEUE_EXISTS",
        WritebackProposalUnknown => "WRITEBACK_PROPOSAL_UNKNOWN",
        WritebackBelowQueueTier => "WRITEBACK_BELOW_QUEUE_TIER",
        WritebackQueueTooLarge => "WRITEBACK_QUEUE_TOO_LARGE",
        WritebackSelfApproval => "WRITEBACK_SELF_APPROVAL",
        // MEDULLA-ORCH-VOCAB-R013.7.2: walkthrough manifest refusals.
        WalkthroughRevisionStale => "WALKTHROUGH_REVISION_STALE",
        WalkthroughRefOutsideSnapshot => "WALKTHROUGH_REF_OUTSIDE_SNAPSHOT",
        WalkthroughSectionUncited => "WALKTHROUGH_SECTION_UNCITED",
        WalkthroughArtifactUnresolved => "WALKTHROUGH_ARTIFACT_UNRESOLVED",
        WalkthroughNoteOrderInvalid => "WALKTHROUGH_NOTE_ORDER_INVALID",
        WalkthroughSpanOutsideRun => "WALKTHROUGH_SPAN_OUTSIDE_RUN",
        /// MEDULLA-UNIFIED-DATA-PLANE-R701.3: a standard or asset node does not decode, or an
        /// asset names a tenant other than its node's.
        StandardsNodeInvalid => "STANDARDS_NODE_INVALID",
        /// MEDULLA-UNIFIED-DATA-PLANE-R701.3: a `standard` id with no node in the caller's tenant.
        StandardNotFound => "STANDARD_NOT_FOUND",
        /// MEDULLA-IDENTITY-R702: a policy bundle is bound to a scope that holds a different bundle.
        PolicyScopeBound => "POLICY_SCOPE_BOUND",
        /// MEDULLA-IDENTITY-R702: a policy bundle would raise its binding actor's own authority.
        PolicySelfAuthorization => "POLICY_SELF_AUTHORIZATION",
        /// MEDULLA-ENGINE-PARITY-R007.4: a wire login grant names an existing login with a
        /// different principal, kind or verifier.
        WireLoginExists => "WIRE_LOGIN_EXISTS",
        /// MEDULLA-ENGINE-PARITY-R007.4: a wire login revoke names no login.
        WireLoginUnknown => "WIRE_LOGIN_UNKNOWN",
        /// MEDULLA-IDENTITY-R700.4: an ownership plan or rollback would leave no administrator.
        OwnershipLastAdmin => "OWNERSHIP_LAST_ADMIN",
        /// MEDULLA-IDENTITY-R700.4: an ownership plan grants a role outside its own graph's three.
        OwnershipWidensTenant => "OWNERSHIP_WIDENS_TENANT",
        /// MEDULLA-IDENTITY-R700.4: no rollback record can be stored, or none is live.
        OwnershipNoRollback => "OWNERSHIP_NO_ROLLBACK",
        /// MEDULLA-IDENTITY-R741: a TOTP code's time step was already accepted.
        MfaCodeReplayed => "MFA_CODE_REPLAYED",
        /// MEDULLA-IDENTITY-R741: a TOTP code does not match the engine-held secret.
        MfaCodeInvalid => "MFA_CODE_INVALID",
        /// MEDULLA-IDENTITY-R741: too many failed codes; the detail names `retry_at_ms`.
        MfaLocked => "MFA_LOCKED",
        /// MEDULLA-IDENTITY-R741: the principal holds no TOTP enrolment the op can act on.
        MfaEnrollmentRequired => "MFA_ENROLLMENT_REQUIRED",
        /// MEDULLA-SRC-AUTH-R011.3: a node write named a `content_origin` that is not a known origin.
        ContentOriginUnknown => "CONTENT_ORIGIN_UNKNOWN",
        /// MEDULLA-SRC-AUTH-R011.3: an untrusted-to-trusted change had no operator approval id.
        TrustMarkDowngradeRefused => "TRUST_MARK_DOWNGRADE_REFUSED",
        /// MEDULLA-SRC-AUTH-R011.3: a write set a reserved trust-mark field without a valid mark.
        TrustMarkFieldsReserved => "TRUST_MARK_FIELDS_RESERVED",
        /// MEDULLA-DURABLE-KERNEL-R876.4: a neighborhood depth outside 1 to 3.
        NeighborhoodDepthExceeded => "NEIGHBORHOOD_DEPTH_EXCEEDED",
        /// MEDULLA-DURABLE-KERNEL-R876.4: a missing or zero `per_node_limit` or `total_limit`.
        NeighborhoodLimitRequired => "NEIGHBORHOOD_LIMIT_REQUIRED",
        /// MEDULLA-DURABLE-KERNEL-R876.4: a `total_limit` above 5,000.
        NeighborhoodLimitExceeded => "NEIGHBORHOOD_LIMIT_EXCEEDED",
        /// MEDULLA-DURABLE-KERNEL-R876.4: an `exclude` list above 5,000 ids.
        NeighborhoodExcludeTooLarge => "NEIGHBORHOOD_EXCLUDE_TOO_LARGE",
        /// MEDULLA-DURABLE-KERNEL-R876.4: the graph revision moved since the cursor was issued.
        NeighborhoodCursorStale => "NEIGHBORHOOD_CURSOR_STALE",
        /// MEDULLA-DURABLE-KERNEL-R876.4: the node does not exist, or the caller may not read it.
        NodeNotFound => "NODE_NOT_FOUND",
        /// MEDULLA-UNIFIED-DATA-PLANE-R941: a create named an id that the graph already holds.
        NodeIdExists => "NODE_ID_EXISTS",
        // Refusals a served method contract declares and its owning crate raises as a named constant.
        AnswerInvalid => "ANSWER_INVALID",
        AssetNotFound => "ASSET_NOT_FOUND",
        AssignmentEnded => "ASSIGNMENT_ENDED",
        AssignmentUnknown => "ASSIGNMENT_UNKNOWN",
        CatalogQueryEmpty => "CATALOG_QUERY_EMPTY",
        CatalogQueryTooLong => "CATALOG_QUERY_TOO_LONG",
        DefectClosed => "DEFECT_CLOSED",
        DefectUnknown => "DEFECT_UNKNOWN",
        DeliveryNotFound => "DELIVERY_NOT_FOUND",
        DeliveryNoQuestion => "DELIVERY_NO_QUESTION",
        EditStatusEngineOwned => "EDIT_STATUS_ENGINE_OWNED",
        FeedbackEventInvalid => "FEEDBACK_EVENT_INVALID",
        FeedbackProposalUnknown => "FEEDBACK_PROPOSAL_UNKNOWN",
        FeedbackSourceUnknown => "FEEDBACK_SOURCE_UNKNOWN",
        LifecycleKindUnknown => "LIFECYCLE_KIND_UNKNOWN",
        NodeBodyStale => "NODE_BODY_STALE",
        NodeBodyUnavailable => "NODE_BODY_UNAVAILABLE",
        OntologyHierarchyCycle => "ONTOLOGY_HIERARCHY_CYCLE",
        ParitySampleInvalid => "PARITY_SAMPLE_INVALID",
        ParityTablesInvalid => "PARITY_TABLES_INVALID",
        PushdownNotInMatrix => "PUSHDOWN_NOT_IN_MATRIX",
        QuestionTooLong => "QUESTION_TOO_LONG",
        ReportEvidenceMissing => "REPORT_EVIDENCE_MISSING",
        SchemaContextClassAmbiguous => "SCHEMA_CONTEXT_CLASS_AMBIGUOUS",
        SchemaContextSourceUnknown => "SCHEMA_CONTEXT_SOURCE_UNKNOWN",
        SchemaContextTableUnknown => "SCHEMA_CONTEXT_TABLE_UNKNOWN",
        SchemaContextUnmapped => "SCHEMA_CONTEXT_UNMAPPED",
        /// MEDULLA-FEDERATED-QUERY-R007: a source wakeup names a binding the semantic owner does not hold.
        SemanticBindingAbsent => "SEMANTIC_BINDING_ABSENT",
        /// A source-dirty wakeup fails the owner's scope, topic, tenant or payload checks.
        SemanticSourceWakeupRejected => "SEMANTIC_SOURCE_WAKEUP_REJECTED",
        /// The authoritative source read for a wakeup was refused.
        SemanticSourceReadRejected => "SEMANTIC_SOURCE_READ_REJECTED",
        /// An authoritative source page fails its own validation.
        SemanticSourcePageInvalid => "SEMANTIC_SOURCE_PAGE_INVALID",
        /// An authoritative source page carries a revision that is not canonical.
        SemanticSourceRevisionMalformed => "SEMANTIC_SOURCE_REVISION_MALFORMED",
        /// An authoritative source page belongs to another source authority than the binding.
        SemanticSourceAuthorityMismatch => "SEMANTIC_SOURCE_AUTHORITY_MISMATCH",
        /// An authoritative source page is older than the binding head.
        SemanticSourceRevisionStale => "SEMANTIC_SOURCE_REVISION_STALE",
        /// MEDULLA-FEDERATED-QUERY-R756.1: the engine stage worker has no bound text embedder.
        SemanticWorkerNoEmbedder => "SEMANTIC_WORKER_NO_EMBEDDER",
        /// The source revision moved since the stage worker claimed its lease.
        SemanticWorkerSourceStale => "SEMANTIC_WORKER_SOURCE_STALE",
        /// The lease fence or epoch refused a stage worker completion.
        SemanticWorkerLeaseLost => "SEMANTIC_WORKER_LEASE_LOST",
        /// A stage builder or the embedder failed.
        SemanticWorkerStageFailed => "SEMANTIC_WORKER_STAGE_FAILED",
        /// A stage ran past `semantic_worker.stage_timeout_ms`.
        SemanticWorkerStageTimeout => "SEMANTIC_WORKER_STAGE_TIMEOUT",
        /// A cap deferred stage worker work.
        SemanticWorkerBackpressure => "SEMANTIC_WORKER_BACKPRESSURE",
        /// A stage lease of a generation the binding head has moved past was fenced and dropped.
        SemanticWorkerGenerationSuperseded => "SEMANTIC_WORKER_GENERATION_SUPERSEDED",
        /// MEDULLA-CONTRACT-R070.11: the atomic exchange of two names that the generation
        /// registry needs does not exist on this platform.
        DirectStateExchangeUnavailable => "DIRECT_STATE_EXCHANGE_UNAVAILABLE",
        /// MEDULLA-CONTRACT-R070.11: a path bound to an open descriptor does not exist on this platform.
        DirectStateDescriptorPathUnavailable => "DIRECT_STATE_DESCRIPTOR_PATH_UNAVAILABLE",
        /// MEDULLA-CONTRACT-R070.11: the access list of a private directory could not be read or set.
        DirectStateAclUnavailable => "DIRECT_STATE_ACL_UNAVAILABLE",
        /// MEDULLA-CONTRACT-R070.11: SQLite file import and export need descriptor containment,
        /// which this platform does not provide.
        SqliteFileTransferUnavailable => "SQLITE_FILE_TRANSFER_UNAVAILABLE",
        /// MEDULLA-CONTRACT-R070.11: semantic index activation and promotion need no-follow file
        /// identity that this platform does not provide.
        SemanticIndexPlatformUnsupported => "SEMANTIC_INDEX_PLATFORM_UNSUPPORTED",
        /// MEDULLA-CONTRACT-R070.11: the private staging root for an offline store upgrade cannot be made.
        StoreUpgradeStagingUnavailable => "STORE_UPGRADE_STAGING_UNAVAILABLE",
        /// MEDULLA-IDENTITY-R779: a read names an argument map the caller's view does not hold.
        ArgumentMapNotFound => "ARGUMENT_MAP_NOT_FOUND",
        /// MEDULLA-FEDERATED-QUERY-R700.5: an evaluation names semantics the engine does not have.
        ArgumentMapInvalidSemantics => "ARGUMENT_MAP_INVALID_SEMANTICS",
        /// MEDULLA-IDENTITY-R779: no such channel for this caller, absent or closed to it.
        ChannelNotFound => "CHANNEL_NOT_FOUND",
        /// MEDULLA-IDENTITY-R779: the caller registered no continuous query of this name.
        ContinuousQueryNotFound => "CONTINUOUS_QUERY_NOT_FOUND",
        /// MEDULLA-IDENTITY-R779: the graph holds no edge index of this name.
        EdgeIndexNotFound => "EDGE_INDEX_NOT_FOUND",
        /// MEDULLA-IDENTITY-R779: no such pipeline model or served version in the caller's view.
        MiningModelNotFound => "MINING_MODEL_NOT_FOUND",
    }
}
