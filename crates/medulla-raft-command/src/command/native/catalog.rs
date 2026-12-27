use medulla_protocol_types::protocol::Method;

use super::{NativeMutationCommand, SealedNativeMethod};

/// One declarative inventory of every public method with a native Raft command.
///
/// Each entry generates both the stable public method-name catalog and the
/// classifier used to construct the sealed command. Feature attributes apply to
/// classifier patterns only: the name inventory deliberately describes the
/// complete protocol schema in every build.
macro_rules! native_method_catalog {
    ($consumer:ident) => {
        $consumer! {
            record DecaySweep => GraphState,
            record TouchNodes => GraphState,
            record FromMsgpack => GraphState,
            record Reconcile => GraphState,
            record ApplyMutation => GraphState,
            record PruneByLifecycle => GraphState,
            unit ClearLedger => GraphState,
            record ApplyLedger => GraphState,
            record CompactNodesByType => GraphState,
            #[cfg(feature = "epistemic")]
            record RecomputeMaterialization => GraphState,
            record Sql => GraphState,
            write CypherQuery => GraphState,
            #[cfg(feature = "graphql")]
            record GraphQl => GraphState,
            #[cfg(feature = "reasoning")]
            record RunDatalogReasoning => GraphState,
            #[cfg(feature = "reasoning")]
            record RunTemporalRules => GraphState,
            record IcvConfigure => GraphState,
            record GraphSchema => GraphState,
            #[cfg(feature = "security")]
            record AuditAppend => GraphState,

            record BeginTxn => Transaction,
            record TxnAddNode => Transaction,
            record TxnRemoveNode => Transaction,
            record TxnAddEdge => Transaction,
            record TxnRemoveEdge => Transaction,
            record TxnCas => Transaction,
            record TxnAddEmbedding => Transaction,
            record TxnBlobRef => Transaction,
            #[cfg(feature = "tsdb")]
            record TxnAddMeasurement => Transaction,
            #[cfg(feature = "owl")]
            record TxnAxiom => Transaction,
            #[cfg(feature = "sparql")]
            record TxnConstruct => Transaction,
            #[cfg(feature = "query")]
            record TxnPlanWriteback => Transaction,
            #[cfg(feature = "epistemic")]
            record TxnMaterializeBelief => Transaction,
            record Commit => Transaction,
            record Rollback => Transaction,

            record ClaimWorkItem => WorkItem,
            record SubmitWorkItem => WorkItem,
            record SubmitWorkItems => WorkItem,
            record MintWorkItemClaimCapability => WorkItem,
            record RenewWorkItemLease => WorkItem,
            record CommitWorkItemResult => WorkItem,
            record CancelWorkItem => WorkItem,
            record RecoverWorkItemLease => WorkItem,
            record DeleteRunCheckpoints => WorkItem,
            record DeferWorkItem => WorkItem,
            record CasWorkItemMetadata => WorkItem,
            record PublishCurrentPlan => WorkItem,
            record IssueHostStartGrant => WorkItem,
            record ApproveSourceQuery => WorkItem,
            record PublishRunCheckpoint => WorkItem,
            record MarkWorkItemEffectStarted => WorkItem,
            record RecordEffectReceipt => WorkItem,
            record SubmitAdmittedRequest => WorkItem,
            record IssueControlLease => WorkItem,
            record TransitionControlLease => WorkItem,
            record PolicyEvolutionStore => WorkItem,
            record GapUpsert => WorkItem,
            record GapTransition => WorkItem,
            record GapSettle => WorkItem,
            record WorkOfferPut => WorkItem,
            record RetireSealedRecord => WorkItem,
            record ReserveWorkItemResources => WorkItem,
            record ReleaseWorkItemResources => WorkItem,
            record ReclaimWorkItemResources => WorkItem,
            record UpdateResourceHost => WorkItem,
            record AcquireCapacity => WorkItem,
            record RenewCapacity => WorkItem,
            record ReleaseCapacity => WorkItem,
            record StartCapacity => WorkItem,
            record RevokeCapacity => WorkItem,
            record ReclaimExpiredCapacity => WorkItem,
            record UpdateCapacityCell => WorkItem,
            record ThrottleCapacityCell => WorkItem,

            #[cfg(feature = "blob")]
            record BlobBegin => Blob,
            #[cfg(feature = "blob")]
            record BlobChunkPut => Blob,
            #[cfg(feature = "blob")]
            record BlobCommit => Blob,
            #[cfg(feature = "blob")]
            unit BlobGc => Blob,
            #[cfg(feature = "blob")]
            record BlobRef => Blob,
            #[cfg(feature = "blob")]
            record BlobUnref => Blob,
            #[cfg(feature = "blob")]
            record MediaPut => Blob,
            #[cfg(feature = "blob")]
            record MediaTombstone => Blob,

            #[cfg(feature = "kv")]
            record KvPut => KeyValue,
            #[cfg(feature = "kv")]
            record KvDelete => KeyValue,
            #[cfg(feature = "kv")]
            record KvCas => KeyValue,
            #[cfg(feature = "kv")]
            record KvDeclareNamespace => KeyValue,

            #[cfg(feature = "tsdb")]
            record TsAppend => TimeSeries,
            #[cfg(feature = "tsdb")]
            record TsEvict => TimeSeries,
            #[cfg(feature = "tsdb")]
            record TsDeleteSeries => TimeSeries,
            #[cfg(feature = "tsdb")]
            record TsDefineSeries => TimeSeries,
            #[cfg(feature = "tsdb")]
            record TsDefineStateSpace => TimeSeries,

            #[cfg(feature = "jobs")]
            record AnalyticsJob => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record TaskQueueEnqueue => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record IngestEnqueue => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record StartSourceDrain => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record TaskQueueClaim => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record SetSchedulerConfig => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record TaskQueueAck => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record DeadLetterRedrive => AnalyticsJob,
            #[cfg(feature = "jobs")]
            record TaskQueueRenew => AnalyticsJob,
            #[cfg(feature = "sqlite-file")]
            record ImportSqliteFile => SqliteCatalog,

            record CreateChannel => SessionControl,
            record JoinChannel => SessionControl,
            record LeaveChannel => SessionControl,
            record CloseChannel => SessionControl,
            record SendMessage => SessionControl,
            #[cfg(feature = "federation")]
            record RegisterForeignSource => SessionControl,
            #[cfg(feature = "federation")]
            record RegisterGraphView => SessionControl,
            #[cfg(feature = "federation")]
            record ShareForeignSource => SessionControl,
            #[cfg(feature = "federation")]
            record UnshareForeignSource => SessionControl,
            #[cfg(feature = "federation")]
            record ForeignSourceDetach => SessionControl,
            #[cfg(feature = "wasm-udf")]
            record RegisterUdf => SessionControl,
            #[cfg(feature = "streaming")]
            record RegisterContinuousQuery => SessionControl,
            #[cfg(feature = "streaming")]
            record DropContinuousQuery => SessionControl,
            #[cfg(feature = "streaming")]
            record RegisterTrigger => SessionControl,
            #[cfg(feature = "streaming")]
            record DropTrigger => SessionControl,
            #[cfg(all(feature = "streaming", feature = "stream"))]
            record CepSubscribe => SessionControl,
            #[cfg(all(feature = "streaming", feature = "stream"))]
            record CepUnsubscribe => SessionControl,

            record RegisterIdentity => Identity,
            record RbacAdmin => Identity,
            record RbacElevation => Identity,
            record Identity => Identity,
            record GovernedChange => Identity,

            record Reshard => ClusterAdmin,
            record CatalogAssign => ClusterAdmin,
            record CatalogReassign => ClusterAdmin,
            record CatalogRemove => ClusterAdmin,
            record RebalanceExecute => ClusterAdmin,
            record Restore => ClusterAdmin,
            record ReleaseHold => ClusterAdmin,
            #[cfg(feature = "compute-dist")]
            record CreateMatView => ClusterAdmin,
            #[cfg(feature = "compute-dist")]
            record RefreshMatView => ClusterAdmin,
            #[cfg(feature = "matview")]
            record PlanMatViewDefine => ClusterAdmin,
            #[cfg(feature = "matview")]
            record PlanMatViewRefresh => ClusterAdmin,
            #[cfg(feature = "matview")]
            record PlanMatViewDrop => ClusterAdmin,

            record CreateGraph => GraphLifecycle,
            record DeleteGraph => GraphLifecycle,
            record ApplyMultisigMutation => Multisig,
            #[cfg(feature = "statechart")]
            record Statechart => Statechart,

            record ReserveDevelopmentLane => GraphState,
            record RenewDevelopmentLane => GraphState,
            record ObserveDevelopmentLane => GraphState,
            record FinishDevelopmentLane => GraphState,
            record CleanupDevelopmentLane => GraphState,
            record UpdateDevelopmentLaneQuota => GraphState,

            // MEDULLA-FINANCE-PRIMITIVES-R004.3.2.9: the leader-checked finance
            // record put; replica apply re-reads the head before its one upsert.
            record FinanceRecordPut => FinanceRecordPut,
        }
    };
}

macro_rules! declare_native_consensus_methods {
    ($( $(#[$attribute:meta])* $shape:ident $variant:ident => $domain:ident, )+) => {
        /// Public mutation tags with an explicit engine-native consensus command.
        ///
        /// The clustered-admission proof joins this complete protocol inventory
        /// with graph, fan-out, and self-routed commands.
        pub const NATIVE_CONSENSUS_METHODS: &[&str] = &[
            $(stringify!($variant),)+
        ];
    };
}

native_method_catalog!(declare_native_consensus_methods);

macro_rules! native_domains {
    ($consumer:ident) => {
        $consumer! {
            GraphState,
            Transaction,
            WorkItem,
            #[cfg(feature = "blob")]
            Blob,
            #[cfg(feature = "kv")]
            KeyValue,
            #[cfg(feature = "tsdb")]
            TimeSeries,
            #[cfg(feature = "jobs")]
            AnalyticsJob,
            #[cfg(feature = "statechart")]
            Statechart,
            #[cfg(feature = "sqlite-file")]
            SqliteCatalog,
            SessionControl,
            Identity,
            ClusterAdmin,
            GraphLifecycle,
            Multisig,
            FinanceRecordPut,
        }
    };
}

macro_rules! declare_native_domains {
    ($( $(#[$attribute:meta])* $domain:ident, )+) => {
        /// The sealed native consensus domain a public mutation is replicated
        /// under; each domain names one `NativeMutationCommand` variant.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(usize)]
        pub enum NativeMutationDomain {
            $(
                #[doc = concat!(
                    "Replicated as `NativeMutationCommand::",
                    stringify!($domain),
                    "`."
                )]
                $(#[$attribute])*
                $domain,
            )+
        }

        pub(super) const NATIVE_DOMAIN_CONSTRUCTORS: &[
            fn(SealedNativeMethod) -> NativeMutationCommand
        ] = &[
            $(
                $(#[$attribute])*
                |sealed_method| NativeMutationCommand::$domain { sealed_method },
            )+
        ];
    };
}

native_domains!(declare_native_domains);

macro_rules! native_method_pattern {
    (record $variant:ident) => {
        Method::$variant { .. }
    };
    (unit $variant:ident) => {
        Method::$variant
    };
    (write $variant:ident) => {
        Method::$variant {
            mode: medulla_protocol_types::protocol::CypherMode::Write,
            ..
        }
    };
}

macro_rules! declare_native_domain_classifier {
    ($( $(#[$attribute:meta])* $shape:ident $variant:ident => $domain:ident, )+) => {
        pub(super) fn native_domain(method: &Method) -> Option<NativeMutationDomain> {
            match method {
                $(
                    $(#[$attribute])*
                    native_method_pattern!($shape $variant) => Some(NativeMutationDomain::$domain),
                )+
                _ => None,
            }
        }
    };
}

native_method_catalog!(declare_native_domain_classifier);

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R062
    /// Graph schema attach replicates through the existing `GraphState` native
    /// route: the catalog records `GraphSchema` under `GraphState`, the sealed
    /// command reports that domain, and it round-trips byte-for-byte with the
    /// public method -- no new sealed payload variant is added.
    #[test]
    fn graph_schema_records_replicate_as_graph_state() {
        let op = medulla_catalog_types::graph_schema::GraphSchemaOp::Attach {
            source_id: "admin:r062".to_string(),
            shapes_ttl: None,
            ontology_ttl: Some("@prefix owl: <http://www.w3.org/2002/07/owl#> .".to_string()),
            if_composed_digest: None,
        };
        let method = Method::GraphSchema { op: Box::new(op) };
        let expected = rmp_serde::to_vec_named(&method).unwrap();
        let command = NativeMutationCommand::from_public_method(method, "r062-key")
            .expect("GraphSchema has a native command");
        assert_eq!(command.domain(), Some(NativeMutationDomain::GraphState));
        let opened = command
            .open_public_method("r062-key")
            .unwrap()
            .expect("public native method opens");
        assert_eq!(rmp_serde::to_vec_named(&opened).unwrap(), expected);
    }
}
