/// `envelope` with the engine's verdict on its writer (MEDULLA-IDENTITY-R760.8). An envelope is
/// a client's own batch, so its mark is always the one of the request, or of the log entry, that
/// is served now.
pub(super) fn marked(
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> medulla_protocol_types::change_envelope::ChangeEnvelope {
    let mut envelope = envelope.clone();
    envelope
        .mutation
        .mark_record_writes(medulla_kernel::kernel::dispatch_support::record_writes());
    envelope
}

/// Both envelope admissions use the same writer command and durable receipt.
/// The caller supplies the optional repository budget and its distinct error
/// wording; neither path can bypass the shard routing guard in `enqueue`.
pub(super) async fn commit_one_envelope(
    backend: &super::RedbBackend,
    graph_fname: &str,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    committed_at_ms: u64,
    source_budget: Option<medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority>,
    label: &str,
    dropped: &str,
) -> Result<medulla_protocol_types_result_contract::change_envelope::ChangeEnvelopeCommit, String> {
    let (done, rx) = tokio::sync::oneshot::channel();
    let cmd = super::Cmd::ChangeEnvelopeCommit {
        payload: Box::new(super::ChangeEnvelopePayload {
            graph: graph_fname.to_string(),
            envelope: marked(envelope),
            committed_at_ms,
            write_count: super::backend_write_ledger::current_write_count(graph_fname)?,
            source_budget,
            sent: super::commands::SentUnder::now(),
        }),
        done,
    };
    backend.enqueue(graph_fname, cmd, label).await?;
    let committed = rx.await.map_err(|_| dropped.to_string())?;
    if committed.is_ok() {
        medulla_server_api::state::SemanticWake::signal_for_batch(&envelope.mutation);
    }
    super::backend_write_ledger::noted(graph_fname, committed)
}

macro_rules! persistence_envelopes {
    ($next:ident { $($methods:tt)* }) => {
    $next! {
    $($methods)*
        async fn commit_change_envelope(
            &self,
            graph_fname: &str,
            envelope: &ChangeEnvelope,
            committed_at_ms: u64,
        ) -> Result<ChangeEnvelopeCommit, String> {
            super::trait_envelopes::commit_one_envelope(
                self,
                graph_fname,
                envelope,
                committed_at_ms,
                None,
                "commit_change_envelope",
                "redb writer dropped ChangeEnvelope completion",
            )
            .await
        }

        async fn commit_repository_change_envelope(
            &self,
            graph_fname: &str,
            envelope: &ChangeEnvelope,
            authority: medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority,
            committed_at_ms: u64,
        ) -> Result<ChangeEnvelopeCommit, String> {
            super::trait_envelopes::commit_one_envelope(
                self,
                graph_fname,
                envelope,
                committed_at_ms,
                Some(authority),
                "commit_repository_change_envelope",
                "redb writer dropped repository ChangeEnvelope completion",
            )
            .await
        }

        #[cfg(feature = "raft")]
        async fn commit_repository_enrichment_top_up(
            &self,
            graph_fname: &str,
            transition: medulla_store::redb_store::enrichment_top_up::EnrichmentTopUpTransition,
            committed_at_ms: u64,
        ) -> Result<MutationBatchCommit, String> {
            let (done, rx) = oneshot::channel();
            let cmd = Cmd::RepositoryEnrichmentTopUp {
                graph: graph_fname.to_string(),
                transition: Box::new(transition),
                committed_at_ms,
                done,
            };
            self.enqueue(graph_fname, cmd, "commit_repository_enrichment_top_up").await?;
            rx.await.map_err(|_| "redb writer dropped enrichment top-up completion".to_string())?
        }

        async fn commit_change_envelopes(
            &self,
            graph_fname: &str,
            envelopes: &[ChangeEnvelope],
            committed_at_ms: u64,
        ) -> Result<Vec<ChangeEnvelopeCommit>, (usize, String)> {
            let (done, rx) = oneshot::channel();
            let cmd = Cmd::ChangeEnvelopesCommit {
                payload: Box::new(ChangeEnvelopesPayload {
                    graph: graph_fname.to_string(),
                    envelopes: envelopes.iter().map(super::trait_envelopes::marked).collect(),
                    committed_at_ms,
                    write_count: super::backend_write_ledger::current_write_count(graph_fname)
                        .map_err(|refusal| (0, refusal))?,
                    sent: super::commands::SentUnder::now(),
                }),
                done,
            }
            .held();
            let send_result = if self.catalog.is_some() {
                let guard = self.routing_epoch.clone().read_owned().await;
                let tx = self.shard_for(graph_fname).tx.clone();
                tokio::task::spawn_blocking(move || {
                    let _routing = guard;
                    tx.send(cmd).map_err(|_| ())
                })
                .await
            } else {
                let tx = self.shard_for(graph_fname).tx.clone();
                tokio::task::spawn_blocking(move || tx.send(cmd).map_err(|_| ())).await
            };
            send_result
                .map_err(|e| (0usize, format!("commit_change_envelopes join error: {e}")))?
                .map_err(|_| (0usize, "redb writer thread is gone".to_string()))?;
            let committed = rx.await.map_err(|_| {
                (
                    0usize,
                    "redb writer dropped ChangeEnvelopes completion".to_string(),
                )
            })?;
            if committed.is_ok() {
                for envelope in envelopes {
                    medulla_server_api::state::SemanticWake::signal_for_batch(&envelope.mutation);
                }
            }
            super::backend_write_ledger::noted(graph_fname, committed)
        }

        async fn read_change_envelope(
            &self,
            graph_fname: &str,
            envelope_id: &str,
        ) -> Result<Option<ChangeEnvelopeRecord>, String> {
            let graph_fname = graph_fname.to_owned();
            let routing_graph = graph_fname.clone();
            let envelope_id = envelope_id.to_owned();
            self.read_snapshot(&routing_graph, move |shard, crypto| {
                read_change_envelope_record(shard, &graph_fname, &envelope_id, crypto)
            })
            .await
        }

        async fn read_content_version(
            &self,
            graph_fname: &str,
            tenant: &str,
            object_id: &str,
        ) -> Result<Option<ContentVersion>, String> {
            let graph_fname = graph_fname.to_owned();
            let routing_graph = graph_fname.clone();
            let tenant = tenant.to_owned();
            let object_id = object_id.to_owned();
            self.read_snapshot(&routing_graph, move |shard, crypto| {
                read_content_version_record(shard, &tenant, &graph_fname, &object_id, crypto)
            })
            .await
        }

        async fn read_change_cursor(
            &self,
            graph_fname: &str,
            tenant: &str,
            source: &str,
            partition: &str,
        ) -> Result<Option<ChangeCursor>, String> {
            let graph_fname = graph_fname.to_owned();
            let routing_graph = graph_fname.clone();
            let tenant = tenant.to_owned();
            let source = source.to_owned();
            let partition = partition.to_owned();
            self.read_snapshot(&routing_graph, move |shard, crypto| {
                read_change_cursor_record(shard, &tenant, &graph_fname, &source, &partition, crypto)
            })
            .await
        }
    }
    };
}

pub(crate) use persistence_envelopes;
