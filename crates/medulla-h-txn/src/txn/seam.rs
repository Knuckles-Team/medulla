//! `TxnApi` implementation: transaction behaviour that crates below the transaction handler
//! reach through the seam registry (MEDULLA-CONTRACT-R056.8).

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;

/// Transaction handler behaviour installed on the seam registry's `txn` slot.
pub struct TxnSeam;

#[async_trait::async_trait]
impl medulla_server_ops::api::query_txn::TxnApi for TxnSeam {
    #[cfg(feature = "tsdb")]
    async fn timeseries_try_handle(
        &self,
        state: &Arc<RwLock<ServerState>>,
        req_id: u64,
        authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
        graph: &str,
        placement_epoch: u64,
        fencing_token: Option<u64>,
        method: medulla_protocol_types::protocol::Method,
    ) -> Result<
        medulla_protocol_types_result_contract::support_04::Response,
        medulla_protocol_types::protocol::Method,
    > {
        crate::timeseries::try_handle(
            state,
            req_id,
            authority,
            graph,
            placement_epoch,
            fencing_token,
            method,
        )
        .await
    }

    async fn try_handle(
        &self,
        state: &Arc<RwLock<ServerState>>,
        req_id: u64,
        caller: &str,
        verified_context: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
        method: medulla_protocol_types::protocol::Method,
    ) -> Result<
        medulla_protocol_types_result_contract::support_04::Response,
        medulla_protocol_types::protocol::Method,
    > {
        super::dispatch::try_handle(state, req_id, caller, verified_context, method).await
    }

    async fn commit_cross_modal_txn_with_nonce(
        &self,
        state: &Arc<RwLock<ServerState>>,
        request_id: u64,
        caller: Option<&str>,
        coordinator_id: &str,
        txn: medulla_server_api::txn::GraphTxnState,
        attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
    ) -> Result<bool, String> {
        super::commit_modal::commit_cross_modal_txn_with_nonce(
            state,
            request_id,
            caller,
            coordinator_id,
            txn,
            attempt_nonce,
        )
        .await
    }

    #[cfg(feature = "graphql")]
    async fn commit_graphql_cross_modal(
        &self,
        ctx: medulla_server_ops::api::query_txn::txn_support::GraphQlCrossModalCommit<'_>,
    ) -> Result<bool, String> {
        super::commit_modal::commit_graphql_cross_modal(ctx).await
    }

    #[cfg(feature = "graphql")]
    async fn begin_graphql_lifecycle(
        &self,
        state: &Arc<RwLock<ServerState>>,
        req_id: u64,
        caller: &str,
        authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
        method: &medulla_protocol_types::protocol::Method,
    ) -> Result<medulla_server_ops::api::query_txn::txn_support::GraphQlLifecycleAdmission, String>
    {
        use medulla_server_ops::api::query_txn::txn_support as api;
        let admission =
            super::receipts::begin_graphql_lifecycle(state, req_id, caller, authority, method)
                .await?;
        Ok(match admission {
            super::receipts::GraphQlLifecycleAdmission::Replayed(result) => {
                api::GraphQlLifecycleAdmission::Replayed(result)
            }
            super::receipts::GraphQlLifecycleAdmission::Execute(receipt) => {
                api::GraphQlLifecycleAdmission::Execute(api::LifecycleToken(receipt))
            }
        })
    }

    #[cfg(feature = "graphql")]
    fn finish_graphql_lifecycle(
        &self,
        token: medulla_server_ops::api::query_txn::txn_support::LifecycleToken,
        result: medulla_protocol_types_result_contract::support_04::ResultPayload,
    ) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
        let receipt = token
            .0
            .downcast::<super::receipts::TxnLifecycleReceipt>()
            .map_err(|_| {
                "INTERNAL: transaction lifecycle token has an unexpected type".to_string()
            })?;
        super::receipts::finish_graphql_lifecycle(*receipt, result)
    }

    #[cfg(any(feature = "compute-dist", feature = "matview"))]
    async fn reload_matviews(&self, state: &Arc<RwLock<ServerState>>) -> Result<usize, String> {
        crate::dist_compute::reload_matviews(state).await
    }

    #[cfg(feature = "matview")]
    fn spawn_shadow_checks(&self, state: Arc<RwLock<ServerState>>) -> Result<(), String> {
        crate::matview_shadow::spawn_shadow_checks(state);
        Ok(())
    }

    #[cfg(feature = "matview")]
    async fn run_shadow_tick(
        &self,
        state: &Arc<RwLock<ServerState>>,
    ) -> Result<Vec<String>, String> {
        let outcomes =
            crate::matview_shadow::run_tick(state, crate::matview_shadow::CHECK_DEADLINE).await;
        Ok(outcomes
            .into_iter()
            .filter(|(_, outcome)| *outcome == crate::matview_shadow::ShadowOutcome::Mismatch)
            .map(|(name, _)| name)
            .collect())
    }
}
