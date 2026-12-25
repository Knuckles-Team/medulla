//! Shared fixture: a commit of the user-table store as the server makes it for a request, on the
//! rights its caller holds (MEDULLA-IDENTITY-R760.29). Included with `#[path]` by the tests and
//! benches that drive `TableStore::commit_txn_batch` directly.
#![allow(dead_code)]

use medulla_protocol_types::mutation_batch::{MutationBatch, MutationBatchCommit};
use medulla_semantic_index::{commit_rights::CommitRights, unreadable::Watched};
use medulla_table_catalog::TableTxn;
use medulla_table_store::tables::store::TableStore;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

/// The rights of a caller that lost none of them.
struct Standing;

impl CommitRights for Standing {
    fn still_stand(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Run `commit` as the work of a request on `rights`.
pub fn on_rights<T>(rights: Arc<dyn CommitRights>, commit: impl FnOnce() -> T) -> T {
    let request = Watched::new(async move { commit() }).on_rights(Some(rights));
    let mut request = std::pin::pin!(request);
    match request
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready((answer, _)) => answer,
        Poll::Pending => unreachable!("a commit does not wait for anything"),
    }
}

/// Run `commit` as the work of a request whose caller holds its rights.
pub fn served<T>(commit: impl FnOnce() -> T) -> T {
    on_rights(Arc::new(Standing), commit)
}

/// The commits of a store, each as the work of its own request.
pub struct Requests<'a>(&'a TableStore);

/// [`Requests`] of a store.
pub trait AsRequest {
    fn as_request(&self) -> Requests<'_>;
}

impl AsRequest for TableStore {
    fn as_request(&self) -> Requests<'_> {
        Requests(self)
    }
}

type Committed = Result<MutationBatchCommit, String>;

impl Requests<'_> {
    pub fn commit_txn_batch(&self, txn: &TableTxn, batch: &MutationBatch, at: u64) -> Committed {
        served(|| self.0.commit_txn_batch(txn, batch, at))
    }

    pub fn commit_txn_batch_retrying(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        at: u64,
        max_retries: u32,
    ) -> Committed {
        served(|| {
            self.0
                .commit_txn_batch_retrying(txn, batch, at, max_retries)
        })
    }

    pub fn commit_txn_batch_result(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        result: Vec<u8>,
        at: u64,
    ) -> Committed {
        served(|| self.0.commit_txn_batch_result(txn, batch, result, at))
    }
}
