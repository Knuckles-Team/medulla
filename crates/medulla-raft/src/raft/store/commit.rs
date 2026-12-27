use super::*;
#[cfg(all(feature = "modality-serving", feature = "raft", feature = "streaming"))]
use medulla_server_cdc::cdc::CdcStateExt;

pub(super) struct MutationBatchCommitArgs<'a> {
    pub(super) req: &'a RaftRequest,
    pub(super) persistence: &'a Arc<dyn PersistenceBackend>,
    pub(super) durable_method: Method,
    pub(super) descriptor: medulla_protocol_types::mutation_batch::MutationStateDescriptor,
    pub(super) batch_id: &'a str,
    pub(super) expected_principal: &'a str,
    pub(super) source_version: u64,
    pub(super) created_at_ms: u64,
    pub(super) state_msgpack: Vec<u8>,
    pub(super) result: Vec<u8>,
    pub(super) origin_method: Option<&'static str>,
}

/// One ordinary mutation, staged from the durable pre-image and not yet committed.
pub(super) struct StagedOrdinaryMutation {
    pub(super) snapshot: medulla_graph_core::graph::GraphSnapshot,
    /// What was written to the graph before the staged copy was made.
    pub(super) since: medulla_graph_core::graph::WritesSeen,
    /// The rows the mutation changes. They are what is committed, so the row rules of the
    /// applier judge a replicated write as they judge any other, and rows it leaves alone
    /// (a record, a claimed WorkItem) stay as they are.
    pub(super) rows: medulla_kernel::graph_delta::GraphRowDelta,
    pub(super) source_version: u64,
    pub(super) result: Option<ResultPayload>,
}

impl MedullaStore {
    /// Ordinary (non-native, non-ChangeEnvelope) replicated graph mutation:
    /// idempotent-replay check, then stage from the durable pre-image, apply,
    /// compile into a MutationBatch, and commit (CX WB1-MEDULLA-01 CCN reduction).
    /// Pure extract-method from `apply_request`'s tail, byte-identical
    /// behaviour, no signature change.
    /// The durable receipt method for this replicated command: the modality
    /// command's own receipt method when one is present (a modality-serving
    /// build), else the plain graph method (CX WB1-MEDULLA-01 CCN reduction). Pure
    /// extract-method, byte-identical behaviour.
    pub(super) fn compute_durable_method(
        graph_method: &Option<Method>,
        #[cfg(feature = "modality-serving")] modality_command: Option<
            &medulla_raft_command::modality::SanitizedModalityRaftCommand,
        >,
    ) -> Result<Method, String> {
        #[cfg(feature = "modality-serving")]
        {
            modality_command
                .map(medulla_raft_command::modality::SanitizedModalityRaftCommand::receipt_method)
                .or_else(|| graph_method.clone())
                .ok_or_else(|| "replicated native command has no receipt method".to_string())
        }
        #[cfg(not(feature = "modality-serving"))]
        graph_method
            .clone()
            .ok_or_else(|| "replicated native command has no receipt method".to_string())
    }

    /// Compile the durable method into a `MutationBatch`, validate it, and
    /// commit it through the universal MutationBatch kernel (CX WB1-MEDULLA-01 CCN
    /// reduction). Pure extract-method from `stage_and_commit_ordinary_mutation`,
    /// byte-identical behaviour, no signature change.
    pub(super) async fn compile_and_commit_mutation_batch(
        &self,
        args: MutationBatchCommitArgs<'_>,
    ) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
        let MutationBatchCommitArgs {
            req,
            persistence,
            durable_method,
            descriptor,
            batch_id,
            expected_principal,
            source_version,
            created_at_ms,
            state_msgpack,
            result,
            origin_method,
        } = args;
        let authority = &req.mutation;
        // Resolve BEFORE `durable_method` is moved into `compile_methods` below --
        // `compile_methods` erases it into an opaque state receipt (see
        // `redb_store::commit_mutation_batch_inner`'s doc comment), so the
        // policy-audited answer for the REAL replicated method must be captured
        // here or it becomes unrecoverable.
        let audited = medulla_capabilities::policy(&durable_method).audited;
        let batch = medulla_server_api::batch_compile::compile_methods(
            medulla_server_api::batch_compile::CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Replicated,
                batch_id,
                request_id: authority.request_id,
                attempt_nonce: authority.attempt_nonce,
                principal: Some(expected_principal),
                tenant: &authority.tenant_scope,
                graph: &req.graph_name,
                placement_epoch: authority.placement_epoch,
                idempotency_key: batch_id,
                expected_graph_version: Some(source_version),
                fencing_token: authority.fencing_token,
                created_at_ms,
                default_surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
                authoritative_state: Some(descriptor),
            },
            vec![durable_method],
        )?;
        batch.validate()?;
        persistence
            .commit_mutation_batch_state(medulla_server_api::api::persistence::StagedStateCommit {
                graph_fname: &req.graph_fname,
                batch: &batch,
                authoritative_state_msgpack: state_msgpack,
                result_msgpack: Some(&result),
                committed_at_ms: created_at_ms,
                audited,
                origin_method,
            })
            .await
    }

    pub(super) async fn stage_and_commit_ordinary_mutation(
        &self,
        req: &RaftRequest,
        core: &Arc<medulla_graph_core::graph::GraphCore>,
        persistence: &Arc<dyn PersistenceBackend>,
        graph_method: Option<Method>,
        #[cfg(feature = "modality-serving")] modality_command: Option<
            &medulla_raft_command::modality::SanitizedModalityRaftCommand,
        >,
    ) -> Result<RaftResponse, String> {
        let durable_method = Self::compute_durable_method(
            &graph_method,
            #[cfg(feature = "modality-serving")]
            modality_command,
        )?;

        if let Some(early) = self
            .try_apply_idempotent_replay(
                req,
                core,
                persistence,
                &durable_method,
                #[cfg(feature = "modality-serving")]
                modality_command,
            )
            .await?
        {
            return Ok(early);
        }

        let authority = &req.mutation;
        let batch_id = authority.batch_id.as_str();
        let expected_principal = authority.principal_fingerprint.as_str();

        let StagedOrdinaryMutation {
            snapshot: staged_snapshot,
            since,
            rows,
            source_version,
            result: graph_result,
        } = self
            .stage_ordinary_mutation_snapshot(
                req,
                core,
                persistence,
                &graph_method,
                #[cfg(feature = "modality-serving")]
                modality_command,
            )
            .await?;
        let state_msgpack = rows.to_msgpack()?;
        let result = match graph_result.as_ref() {
            Some(result) => rmp_serde::to_vec_named(result).map_err(|error| {
                format!("INTERNAL: replicated graph result serialization failed: {error}")
            })?,
            None => Self::modality_or_default_bool_result(
                #[cfg(feature = "modality-serving")]
                modality_command,
            )?,
        };
        let descriptor = medulla_protocol_types::mutation_batch::MutationStateDescriptor {
            algorithm: medulla_kernel::graph_delta::ROW_DELTA_ALGORITHM.to_string(),
            digest: hex::encode(Sha256::digest(&state_msgpack)),
            source_graph_version: source_version,
            target_graph_version: source_version.saturating_add(1),
        };
        let created_at_ms = authority.created_at_ms;
        let committed = self
            .compile_and_commit_mutation_batch(MutationBatchCommitArgs {
                req,
                persistence,
                durable_method: durable_method.clone(),
                descriptor,
                batch_id,
                expected_principal,
                source_version,
                created_at_ms,
                state_msgpack,
                result,
                origin_method: graph_method
                    .as_ref()
                    .and_then(medulla_kernel::same_as_guard::approval_origin),
            })
            .await?;
        self.finalize_ordinary_commit(
            req,
            core,
            persistence,
            &committed,
            (staged_snapshot, since),
            source_version,
        )
        .await?;
        #[cfg(all(feature = "modality-serving", feature = "streaming"))]
        self.emit_modality_cdc_if_needed(req, &committed, modality_command)
            .await;
        #[cfg(feature = "modality-serving")]
        let modality_replay = modality_command.is_some();
        #[cfg(not(feature = "modality-serving"))]
        let modality_replay = false;
        let native_result = Self::decode_replayed_graph_result(
            committed.record.result_msgpack.as_deref(),
            &durable_method,
            modality_replay,
        )?;
        Ok(RaftResponse {
            applied: true,
            native_result,
            native_commit: Some(committed),
            ..Default::default()
        })
    }

    /// Stage the ordinary mutation from the durable pre-image and apply it to
    /// the staged (never-yet-published) `GraphCore` (CX WB1-MEDULLA-01 CCN
    /// reduction). This handles the complete mutation vocabulary (including
    /// runtime-result/multi-row methods) without applying a speculative write
    /// to the serving projection. Pure extract-method, byte-identical
    /// behaviour; returns the staged snapshot, its changed rows and the source
    /// graph version instead of the whole `GraphCore` since nothing after the
    /// call site in the caller needs the live staged core, only its snapshot.
    pub(super) async fn stage_ordinary_mutation_snapshot(
        &self,
        req: &RaftRequest,
        core: &Arc<medulla_graph_core::graph::GraphCore>,
        persistence: &Arc<dyn PersistenceBackend>,
        graph_method: &Option<Method>,
        #[cfg(feature = "modality-serving")] modality_command: Option<
            &medulla_raft_command::modality::SanitizedModalityRaftCommand,
        >,
    ) -> Result<StagedOrdinaryMutation, String> {
        let since = core.writes_seen();
        let (base_snapshot, source_version, stored) = self
            .resolve_mutation_base_snapshot(req, core, persistence)
            .await?;
        // A graph without a durable image has no stored rows, so all its rows are new ones.
        let before = if stored {
            base_snapshot.clone()
        } else {
            medulla_graph_core::graph::GraphCore::new().snapshot()
        };
        let staged =
            medulla_graph_core::graph::GraphCore::from_snapshot(base_snapshot, source_version)?;
        let result = Self::apply_staged_ordinary_mutation(
            &staged,
            graph_method,
            #[cfg(feature = "modality-serving")]
            modality_command,
        )?;
        let snapshot = staged.snapshot();
        Ok(StagedOrdinaryMutation {
            rows: medulla_kernel::graph_delta::GraphRowDelta::between(&before, &snapshot)?,
            snapshot,
            since,
            source_version,
            result,
        })
    }

    /// Resolve the durable pre-image to stage the ordinary mutation from: the
    /// authoritative committed snapshot if one exists, else the resident core's
    /// own current snapshot paired with its durable mutation-graph version (CX
    /// WB1-MEDULLA-01 CCN reduction). The flag says whether the image is the committed one.
    pub(super) async fn resolve_mutation_base_snapshot(
        &self,
        req: &RaftRequest,
        core: &Arc<medulla_graph_core::graph::GraphCore>,
        persistence: &Arc<dyn PersistenceBackend>,
    ) -> Result<(medulla_graph_core::graph::GraphSnapshot, u64, bool), String> {
        match persistence
            .read_authoritative_graph_snapshot(&req.graph_fname)
            .await?
        {
            Some((snapshot, version)) => Ok((snapshot, version, true)),
            None => {
                let version = persistence
                    .read_mutation_graph_version(&req.graph_fname)
                    .await?
                    .unwrap_or_else(|| core.version());
                Ok((core.snapshot(), version, false))
            }
        }
    }

    /// Apply the replicated mutation to the staged (not-yet-published)
    /// `GraphCore` (CX WB1-MEDULLA-01 CCN reduction): a modality-serving build routes
    /// a `ServedModality` command through `add_node` directly; every other
    /// build (and every non-modality command in a modality-serving build)
    /// re-runs the ordinary typed `Method` through `mutation_apply::apply`.
    /// Pure extract-method, byte-identical behaviour.
    pub(super) fn apply_staged_ordinary_mutation(
        staged: &medulla_graph_core::graph::GraphCore,
        graph_method: &Option<Method>,
        #[cfg(feature = "modality-serving")] modality_command: Option<
            &medulla_raft_command::modality::SanitizedModalityRaftCommand,
        >,
    ) -> Result<Option<ResultPayload>, String> {
        #[cfg(feature = "modality-serving")]
        if let Some(command) = modality_command {
            staged.add_node(
                command.node_id.clone(),
                command.sealed_runtime_state.clone(),
            );
            return Ok(None);
        }
        let method = graph_method
            .as_ref()
            .ok_or_else(|| "replicated graph mutation is missing its typed method".to_string())?;
        let result = match method {
            Method::CreateNodeIfAbsent {
                node_id,
                properties_msgpack,
            } => Some(ResultPayload::Bool(staged.create_node_if_absent(
                node_id.clone(),
                properties_msgpack.clone(),
            ))),
            Method::CompareAndSetNodeFields {
                node_id,
                conditions_msgpack,
                updates_msgpack,
            } => {
                let applied = match (
                    medulla_types::msgpack::decode_property_object(conditions_msgpack),
                    medulla_types::msgpack::decode_property_object(updates_msgpack),
                ) {
                    (Ok(conditions), Ok(updates)) => {
                        staged.compare_and_set_fields(node_id, &conditions, &updates)
                    }
                    _ => false,
                };
                Some(ResultPayload::Bool(applied))
            }
            _ => {
                medulla_server_api::mutation_apply::apply(staged, method)
                    .map_err(|divergence| divergence.message())?;
                None
            }
        };
        Ok(result)
    }

    /// `Some(command) => command.result_msgpack.clone()`, else the default
    /// encoded `ResultPayload::Bool(true)` — shared by
    /// `try_apply_idempotent_replay`'s `expected_result` and
    /// `stage_and_commit_ordinary_mutation`'s `result` (CX WB1-MEDULLA-01 CCN
    /// reduction; both computed the identical expression inline before this
    /// extraction). Pure extract-method, byte-identical behaviour.
    pub(super) fn modality_or_default_bool_result(
        #[cfg(feature = "modality-serving")] modality_command: Option<
            &medulla_raft_command::modality::SanitizedModalityRaftCommand,
        >,
    ) -> Result<Vec<u8>, String> {
        #[cfg(feature = "modality-serving")]
        {
            if let Some(command) = modality_command {
                return Ok(command.result_msgpack.clone());
            }
        }
        rmp_serde::to_vec_named(
            &medulla_protocol_types_result_contract::support_04::ResultPayload::Bool(true),
        )
        .map_err(|error| error.to_string())
    }

    /// Install the committed replicated graph image (a phase-2-recovery replay)
    /// or publish the freshly-staged snapshot (CX WB1-MEDULLA-01 CCN reduction). Pure
    /// extract-method from `stage_and_commit_ordinary_mutation`'s tail,
    /// byte-identical behaviour.
    pub(super) async fn finalize_ordinary_commit(
        &self,
        req: &RaftRequest,
        core: &Arc<medulla_graph_core::graph::GraphCore>,
        persistence: &Arc<dyn PersistenceBackend>,
        committed: &medulla_protocol_types::mutation_batch::MutationBatchCommit,
        (staged_snapshot, since): (
            medulla_graph_core::graph::GraphSnapshot,
            medulla_graph_core::graph::WritesSeen,
        ),
        source_version: u64,
    ) -> Result<(), String> {
        if committed.replayed {
            self.install_authoritative_graph_snapshot(req, core, persistence)
                .await?;
        } else {
            if !core.prepare_snapshot_publish(staged_snapshot, source_version, &since)? {
                // Somebody wrote since the base was read: the staged copy lacks those rows.
                return self
                    .install_authoritative_graph_snapshot(req, core, persistence)
                    .await;
            }
            match committed.record.committed_version.graph_target() {
                Some(version) => {
                    core.mark_dirty_at(version);
                }
                None => core.mark_dirty(),
            }
        }
        Ok(())
    }

    /// Emit the served-modality CDC event for a freshly-committed (non-replayed)
    /// modality write (CX WB1-MEDULLA-01 CCN reduction). Pure extract-method from
    /// `stage_and_commit_ordinary_mutation`'s tail, byte-identical behaviour.
    #[cfg(all(feature = "modality-serving", feature = "streaming"))]
    pub(super) async fn emit_modality_cdc_if_needed(
        &self,
        req: &RaftRequest,
        committed: &medulla_protocol_types::mutation_batch::MutationBatchCommit,
        modality_command: Option<&medulla_raft_command::modality::SanitizedModalityRaftCommand>,
    ) {
        if committed.replayed {
            return;
        }
        let Some(command) = modality_command else {
            return;
        };
        let hub = self.ctx.state.read().await.cdc_hub().cloned();
        if let Some(hub) = hub.as_ref() {
            medulla_server_cdc::cdc::emit_served_modality(hub, &req.graph_name, command.modality());
        }
    }
}
