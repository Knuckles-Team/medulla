//! The tenant observer event log on the durable backend (MEDULLA-IDENTITY-R023.16).
//!
//! An append is a shard-writer command on the tenant's own log scope; a list is a typed snapshot
//! read off the writer thread.

use super::*;
use medulla_persistence_shardops::writer_reply::await_writer_reply;
use medulla_protocol_types_result_contract::result_contract::observer::{
    ObserverDraft, ObserverKind, ObserverPage,
};
use medulla_store::redb_store::observer_log;

impl RedbBackend {
    /// Append `draft` to the observer log of the verified `tenant`; answers the sequence it took.
    pub async fn observer_append(&self, tenant: &str, draft: ObserverDraft) -> Result<u64, String> {
        draft.validate()?;
        let scope = observer_log::observer_scope(tenant);
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.enqueue(
            &scope,
            Cmd::ObserverAppend {
                tenant: tenant.to_string(),
                draft,
                at_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
                retention: observer_log::retention_from_env(),
                reply,
            },
            "observer_append",
        )
        .await?;
        tokio::task::spawn_blocking(move || await_writer_reply(&rx, "observer_append"))
            .await
            .map_err(|error| format!("observer_append join error: {error}"))??
    }

    /// One page of the observer log of the verified `tenant`, ascending by sequence.
    pub async fn observer_list(
        &self,
        tenant: &str,
        kinds: Option<Vec<ObserverKind>>,
        after_seq: Option<u64>,
        limit: usize,
    ) -> Result<ObserverPage, String> {
        let scope = observer_log::observer_scope(tenant);
        let tenant = tenant.to_string();
        self.read_snapshot(&scope, move |shard, _| {
            observer_log::list(shard, &tenant, kinds.as_deref(), after_seq, limit)
        })
        .await
    }
}
