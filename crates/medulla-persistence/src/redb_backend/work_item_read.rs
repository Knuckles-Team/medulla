//! EH-219 typed WorkItem reads, served off the writer shard's MVCC snapshot
//! through [`RedbBackend::read_snapshot`] -- never the writer channel.
//!
//! Inherent on the concrete backend rather than on `PersistenceBackend`: only
//! the redb authority holds native WorkItem rows, and the handler reaches it
//! through `PersistenceBackend::as_redb`, failing closed on any other backend.

use medulla_work_types_orchestration::{
    control_lease::ControlLeasePage, control_lease::ControlLeaseView,
    control_lease::ListControlLeasesRequest,
};
use medulla_work_types_orchestration::{
    work_item_read::WorkItemListRequest, work_item_read::WorkItemOutcomeView,
    work_item_read::WorkItemPage, work_item_read::WorkItemTransitionPage,
    work_item_read::WorkItemView,
};
use medulla_work_types_orchestration::{
    work_market::GapListRequest, work_market::GapPage, work_market::GapView,
};

use super::RedbBackend;
use medulla_work_types_orchestration::run_publication::{PublishingCaller, RunPublisher};

/// A snapshot read keyed by `(graph, tenant, id)` -- the shape of every typed
/// tenant-bound point read below.
type TenantPointRead<T> = for<'a> fn(
    &'a medulla_store::redb_store::Shard,
    &str,
    &str,
    &str,
    medulla_store::redb_store::DurableCrypto<'a>,
) -> Result<T, String>;

/// A snapshot listing keyed by `(graph, request)`.
type TenantListRead<Q, T> = for<'a> fn(
    &'a medulla_store::redb_store::Shard,
    &str,
    &Q,
    medulla_store::redb_store::DurableCrypto<'a>,
) -> Result<T, String>;

impl RedbBackend {
    async fn tenant_point_read<T: Send + 'static>(
        &self,
        graph_fname: &str,
        tenant: &str,
        id: &str,
        read: TenantPointRead<T>,
    ) -> Result<T, String> {
        let graph = graph_fname.to_owned();
        let tenant = tenant.to_owned();
        let id = id.to_owned();
        self.read_snapshot(graph_fname, move |shard, crypto| {
            read(shard, &graph, &tenant, &id, crypto)
        })
        .await
    }

    /// `GetWorkItem`: the caller's view of one row, `None` when no WorkItem
    /// with this id belongs to `tenant`.
    pub async fn read_work_item(
        &self,
        graph_fname: &str,
        tenant: &str,
        work_item_id: &str,
    ) -> Result<Option<WorkItemView>, String> {
        let read: TenantPointRead<_> = medulla_work_store::redb_store::work_item::read_work_item;
        self.tenant_point_read(graph_fname, tenant, work_item_id, read)
            .await
    }

    /// `ListWorkItemTransitions`: one page of the transition ledger of `tenant`'s WorkItem,
    /// `None` when no such WorkItem belongs to `tenant` (MEDULLA-DURABLE-KERNEL-R028.2.1).
    pub async fn list_work_item_transitions(
        &self,
        graph_fname: &str,
        tenant: &str,
        work_item_id: &str,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<Option<WorkItemTransitionPage>, String> {
        let (graph, tenant, work_item_id) = (
            graph_fname.to_owned(),
            tenant.to_owned(),
            work_item_id.to_owned(),
        );
        self.read_snapshot(graph_fname, move |shard, crypto| {
            medulla_work_store::redb_store::work_item::list_work_item_transitions(
                shard,
                &graph,
                &tenant,
                &work_item_id,
                cursor.as_deref(),
                limit,
                crypto,
            )
        })
        .await
    }

    /// `GetWorkItemOutcome`: a WorkItem of `tenant` and its committed provenance.
    pub async fn read_work_item_outcome(
        &self,
        graph_fname: &str,
        tenant: &str,
        work_item_id: &str,
    ) -> Result<Option<WorkItemOutcomeView>, String> {
        let read: TenantPointRead<_> =
            medulla_work_store::redb_store::work_item::read_work_item_outcome;
        self.tenant_point_read(graph_fname, tenant, work_item_id, read)
            .await
    }

    /// `GetControlLease`: one native control lease of `tenant`.
    pub async fn read_control_lease(
        &self,
        graph_fname: &str,
        tenant: &str,
        lease_id: &str,
    ) -> Result<Option<ControlLeaseView>, String> {
        let read: TenantPointRead<_> =
            medulla_work_store::redb_store::work_item::read_control_lease;
        self.tenant_point_read(graph_fname, tenant, lease_id, read)
            .await
    }

    /// `ListControlLeases`: one bounded, tenant-bound page.
    pub async fn list_control_leases(
        &self,
        graph_fname: &str,
        request: ListControlLeasesRequest,
    ) -> Result<ControlLeasePage, String> {
        let read: TenantListRead<_, _> =
            medulla_work_store::redb_store::work_item::list_control_leases;
        self.tenant_list_read(graph_fname, request, read).await
    }

    /// `GapGet`: one canonical Gap of `tenant`.
    pub async fn read_gap(
        &self,
        graph_fname: &str,
        tenant: &str,
        gap_id: &str,
    ) -> Result<Option<GapView>, String> {
        let read: TenantPointRead<_> = medulla_work_store::redb_store::work_item::read_gap;
        self.tenant_point_read(graph_fname, tenant, gap_id, read)
            .await
    }

    /// `GapList`: one bounded, tenant-bound page of Gaps.
    pub async fn list_gaps(
        &self,
        graph_fname: &str,
        request: GapListRequest,
    ) -> Result<GapPage, String> {
        let read: TenantListRead<_, _> = medulla_work_store::redb_store::work_item::list_gaps;
        self.tenant_list_read(graph_fname, request, read).await
    }

    /// `ListWorkItems`: one bounded, tenant-bound page.
    pub async fn list_work_items(
        &self,
        graph_fname: &str,
        request: WorkItemListRequest,
    ) -> Result<WorkItemPage, String> {
        let read: TenantListRead<_, _> = medulla_work_store::redb_store::work_item::list_work_items;
        self.tenant_list_read(graph_fname, request, read).await
    }

    async fn tenant_list_read<Q: Send + 'static, T: Send + 'static>(
        &self,
        graph_fname: &str,
        request: Q,
        read: TenantListRead<Q, T>,
    ) -> Result<T, String> {
        let graph = graph_fname.to_owned();
        self.read_snapshot(graph_fname, move |shard, crypto| {
            read(shard, &graph, &request, crypto)
        })
        .await
    }
}

/// An owner-bound point read over one authoritative graph snapshot.
type OwnerPointRead<T> = for<'a> fn(
    &'a medulla_store::redb_store::Shard,
    &str,
    &str,
    &str,
    &str,
    medulla_store::redb_store::DurableCrypto<'a>,
) -> Result<T, String>;

impl RedbBackend {
    async fn owner_point_read<T: Send + 'static>(
        &self,
        graph_fname: &str,
        tenant: &str,
        run_id: &str,
        actor: &str,
        read: OwnerPointRead<T>,
    ) -> Result<T, String> {
        let (graph, tenant, run_id, actor) = (
            graph_fname.to_owned(),
            tenant.to_owned(),
            run_id.to_owned(),
            actor.to_owned(),
        );
        self.read_snapshot(graph_fname, move |shard, crypto| {
            read(shard, &graph, &tenant, &run_id, &actor, crypto)
        })
        .await
    }

    pub async fn read_run_work_item(
        &self,
        graph_fname: &str,
        tenant: &str,
        run_id: &str,
        actor: &str,
    ) -> Result<Option<medulla_work_types_orchestration::work_item_read::RunWorkItemView>, String>
    {
        self.owner_point_read(
            graph_fname,
            tenant,
            run_id,
            actor,
            medulla_work_store::redb_store::work_item::read_run_admission,
        )
        .await
    }

    pub async fn read_session_usage(
        &self,
        graph_fname: &str,
        tenant: &str,
        context_id: &str,
        actor: &str,
    ) -> Result<medulla_work_types::run_usage::SessionUsage, String> {
        self.owner_point_read(
            graph_fname,
            tenant,
            context_id,
            actor,
            medulla_work_store::redb_store::work_item::read_session_usage,
        )
        .await
    }

    /// What `caller` is to the run whose plan it publishes (MEDULLA-IDENTITY-R760.41).
    pub async fn current_plan_publisher(
        &self,
        graph_fname: &str,
        tenant: &str,
        run_id: &str,
        caller: PublishingCaller,
    ) -> Result<Option<RunPublisher>, String> {
        let graph = graph_fname.to_owned();
        let (tenant, run_id) = (tenant.to_owned(), run_id.to_owned());
        self.read_snapshot(graph_fname, move |shard, crypto| {
            medulla_work_store::redb_store::work_item::current_plan::publisher(
                shard, &graph, &tenant, &run_id, &caller, crypto,
            )
        })
        .await
    }

    pub async fn read_current_plan(
        &self,
        graph_fname: &str,
        tenant: &str,
        run_id: &str,
        actor: &str,
    ) -> Result<Option<medulla_decision_outcome_types::current_plan::CurrentPlanSnapshot>, String>
    {
        self.owner_point_read(
            graph_fname,
            tenant,
            run_id,
            actor,
            |shard, graph, tenant, run_id, actor, crypto| {
                medulla_work_store::redb_store::work_item::current_plan::read_current(
                    shard,
                    graph,
                    tenant,
                    run_id,
                    actor,
                    crypto,
                    medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
                )
            },
        )
        .await
    }
}

impl RedbBackend {
    /// What `caller` is to the run whose checkpoint it publishes (MEDULLA-IDENTITY-R760.41).
    pub async fn checkpoint_publisher(
        &self,
        graph_fname: &str,
        request: medulla_work_types::run_checkpoint::GetRunCheckpointRequest,
        caller: PublishingCaller,
    ) -> Result<Option<RunPublisher>, String> {
        let graph = graph_fname.to_owned();
        self.read_snapshot(graph_fname, move |shard, crypto| {
            medulla_work_store::redb_store::work_item::checkpoint::publisher(
                shard, &graph, &request, &caller, crypto,
            )
        })
        .await
    }
    pub async fn read_run_checkpoint(
        &self,
        graph_fname: &str,
        request: medulla_work_types::run_checkpoint::GetRunCheckpointRequest,
        actor: &str,
    ) -> Result<Option<medulla_work_types::run_checkpoint::RunCheckpointRead>, String> {
        let (graph, actor) = (graph_fname.to_owned(), actor.to_owned());
        self.read_snapshot(graph_fname, move |shard, crypto| {
            medulla_work_store::redb_store::work_item::checkpoint::read_current(
                shard,
                &graph,
                &request,
                &actor,
                crypto,
                medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
            )
        })
        .await
    }

    /// `GetEffectReceipt` (MEDULLA-DURABLE-KERNEL-R820.3).
    pub async fn read_effect_receipt(
        &self,
        graph_fname: &str,
        key: medulla_work_types_orchestration::work_item_read::EffectRecordKey,
    ) -> Result<Option<medulla_work_types_orchestration::work_item_read::EffectReceipt>, String>
    {
        let graph = graph_fname.to_owned();
        self.read_snapshot(graph_fname, move |shard, crypto| {
            medulla_work_store::redb_store::work_item::effect::read_effect_receipt(
                shard, &graph, &key, crypto,
            )
        })
        .await
    }

    /// `GetAdmittedRequest` (MEDULLA-DURABLE-KERNEL-R820.3).
    pub async fn read_admitted_request(
        &self,
        graph_fname: &str,
        key: medulla_work_types_orchestration::work_item_read::EffectRecordKey,
    ) -> Result<
        Option<medulla_work_types_orchestration::work_item_read::AdmittedRequestRecord>,
        String,
    > {
        let graph = graph_fname.to_owned();
        self.read_snapshot(graph_fname, move |shard, crypto| {
            medulla_work_store::redb_store::work_item::effect::read_admitted_request(
                shard, &graph, &key, crypto,
            )
        })
        .await
    }

    /// `TraceCritique` (MEDULLA-DECISION-ENGINE-R133.7.3): one page of a stored
    /// recursive trace, read off one snapshot for `query.tenant`.
    pub async fn read_trace_critique(
        &self,
        graph_fname: &str,
        query: medulla_decision_program_types::decision::recursive_trace::TraceCritiqueQuery,
        reader: medulla_work_types_orchestration::work_item_read::WorkItemReader,
        content_authorized: bool,
        page_limit: u32,
    ) -> Result<medulla_decision_program_types::decision::recursive_trace::TraceCritiquePage, String>
    {
        let graph = graph_fname.to_owned();
        self.read_snapshot(graph_fname, move |shard, crypto| {
            medulla_work_store::redb_store::work_item::read_trace_critique(
                shard,
                &graph,
                &query,
                &reader,
                content_authorized,
                page_limit,
                crypto,
            )
        })
        .await
    }
}
