use super::*;

#[cfg(feature = "raft")]
struct TransactionSubmission<'a> {
    multi: &'a Arc<medulla_raft::raft::multi::MultiRaft>,
    authority: &'a CarrierAuthority,
    request_id: u64,
    coordinator_id: &'a str,
    operation: &'a str,
    group_id: medulla_direct_state::direct_state::GroupId,
    placement_epoch: u64,
    fencing_token: Option<u64>,
    graph_type: medulla_protocol_contracts::support_04::GraphType,
    command: medulla_raft_command::command::NativeMutationCommand,
}

/// One engine-native consensus command proposed under a verified carrier's
/// authority: its opaque batch identity, the graph route it is keyed on, and
/// the placement fence of the group that must commit it.
#[cfg(feature = "raft")]
pub struct CarrierNativeCommand<'a> {
    pub multi: &'a Arc<medulla_raft::raft::multi::MultiRaft>,
    pub authority: &'a CarrierAuthority,
    pub request_id: u64,
    pub attempt_nonce: Option<medulla_method_contract::contract::Nonce>,
    pub batch_id: String,
    pub graph_name: String,
    pub graph_type: medulla_protocol_contracts::support_04::GraphType,
    pub group_id: medulla_direct_state::direct_state::GroupId,
    pub placement_epoch: u64,
    pub fencing_token: Option<u64>,
    pub command: medulla_raft_command::command::NativeMutationCommand,
}

/// Commit `proposal` through its group, stamped now, under the carrier's
/// verified authority, and return the state machine's response.
#[cfg(feature = "raft")]
pub async fn commit_carrier_native_command(
    proposal: CarrierNativeCommand<'_>,
) -> Result<medulla_raft::raft::RaftResponse, String> {
    let asks = asks_the_caller(&proposal.command);
    let committed_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let mutation = medulla_server_request_identity::raft_authority::RaftMutationContext::from_verified_request(
        proposal.batch_id,
        proposal.request_id,
        proposal.attempt_nonce,
        proposal.authority.tenant_scope(),
        proposal.authority.actor_scope().to_string(),
        false,
        medulla_server_request_identity::raft_authority::RaftMutationTiming {
            placement_epoch: proposal.placement_epoch,
            fencing_token: proposal.fencing_token,
            created_at_ms: committed_at_ms,
        },
    )?;
    let request = medulla_raft_command::request::RaftRequest {
        graph_fname: medulla_kernel::persist::sanitize(&proposal.graph_name),
        graph_name: proposal.graph_name,
        graph_type: proposal.graph_type,
        command: medulla_raft_command::command::ReplicatedMutation::Native {
            command: proposal.command,
        },
        committed_at_ms,
        mutation,
    };
    if asks {
        medulla_server_api::request_scope::admit_rights()?;
    }
    proposal
        .multi
        .client_write_group(proposal.group_id, request)
        .await
}

/// Whether `command` is proposed on the rights its caller still holds
/// (MEDULLA-IDENTITY-R760.29). What ends a transaction or a publication that was decided is not:
/// it has to finish on every group, whoever began it.
#[cfg(feature = "raft")]
fn asks_the_caller(command: &medulla_raft_command::command::NativeMutationCommand) -> bool {
    use medulla_raft_command::command::NativeMutationCommand as Command;
    use medulla_server_api::api::reentry::TransactionParticipantPhase as Phase;
    match command {
        Command::TransactionParticipant { phase, .. } => matches!(phase, Phase::Prepare),
        Command::TransactionDecision { commit, .. } => *commit,
        Command::TransactionFinalize { .. } => false,
        #[cfg(feature = "jobs")]
        Command::JobPublicationFinalize { .. } => false,
        _ => true,
    }
}

#[cfg(feature = "raft")]
async fn submit_consensus_transaction_command(
    submission: TransactionSubmission<'_>,
) -> Result<bool, String> {
    let TransactionSubmission {
        multi,
        authority,
        request_id,
        coordinator_id,
        operation,
        group_id,
        placement_epoch,
        fencing_token,
        graph_type,
        command,
    } = submission;
    let route_key = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "raft-consensus-transaction-route",
        coordinator_id,
        operation,
    );
    let batch_id = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "raft-consensus-transaction-command",
        coordinator_id,
        operation,
    );
    let response = commit_carrier_native_command(CarrierNativeCommand {
        multi,
        authority,
        request_id,
        attempt_nonce: None,
        batch_id,
        graph_name: route_key,
        graph_type,
        group_id,
        placement_epoch,
        fencing_token,
        command,
    })
    .await?;
    if let Some(error) = response.native_error {
        return Err(error);
    }
    match response.native_result {
        Some(ResultPayload::Bool(value)) => Ok(value),
        _ => Err("consensus transaction command returned an invalid result".to_string()),
    }
}

#[cfg(feature = "raft")]
#[derive(Clone, Copy)]
enum TransactionConsensusPhase {
    Decision,
    Finalize,
}

#[cfg(feature = "raft")]
impl TransactionConsensusPhase {
    fn operation(self, commit: bool) -> &'static str {
        match (self, commit) {
            (Self::Decision, true) => "decision-commit",
            (Self::Decision, false) => "decision-abort",
            (Self::Finalize, true) => "finalize-commit",
            (Self::Finalize, false) => "finalize-abort",
        }
    }

    fn command(
        self,
        coordinator_id: &str,
        commit: bool,
    ) -> medulla_raft_command::command::NativeMutationCommand {
        match self {
            Self::Decision => {
                medulla_raft_command::command::NativeMutationCommand::TransactionDecision {
                    coordinator_id: coordinator_id.to_string(),
                    commit,
                }
            }
            Self::Finalize => {
                medulla_raft_command::command::NativeMutationCommand::TransactionFinalize {
                    coordinator_id: coordinator_id.to_string(),
                    commit,
                }
            }
        }
    }
}

#[cfg(feature = "raft")]
struct TransactionPhaseSubmission<'a> {
    phase: TransactionConsensusPhase,
    multi: &'a Arc<medulla_raft::raft::multi::MultiRaft>,
    authority: &'a CarrierAuthority,
    request_id: u64,
    coordinator_id: &'a str,
    control_group: medulla_direct_state::direct_state::GroupId,
    control_epoch: u64,
    control_fence: Option<u64>,
    graph_type: medulla_protocol_contracts::support_04::GraphType,
    commit: bool,
}

#[cfg(feature = "raft")]
async fn submit_consensus_transaction_phase(
    submission: TransactionPhaseSubmission<'_>,
) -> Result<bool, String> {
    let TransactionPhaseSubmission {
        phase,
        multi,
        authority,
        request_id,
        coordinator_id,
        control_group,
        control_epoch,
        control_fence,
        graph_type,
        commit,
    } = submission;
    submit_consensus_transaction_command(TransactionSubmission {
        multi,
        authority,
        request_id,
        coordinator_id,
        operation: phase.operation(commit),
        group_id: control_group,
        placement_epoch: control_epoch,
        fencing_token: control_fence,
        graph_type,
        command: phase.command(coordinator_id, commit),
    })
    .await
}

#[cfg(feature = "raft")]
async fn abort_consensus_transaction(
    coordination: &TransactionCoordination<'_>,
    coordinator_id: &str,
    participants: &[medulla_handler_txn::txn::ConsensusTransactionParticipant],
) -> Result<bool, String> {
    let decided = submit_consensus_transaction_phase(TransactionPhaseSubmission {
        phase: TransactionConsensusPhase::Decision,
        multi: coordination.multi,
        authority: coordination.authority,
        request_id: coordination.request_id,
        coordinator_id,
        control_group: coordination.control_group,
        control_epoch: coordination.control_epoch,
        control_fence: coordination.control_fence,
        graph_type: coordination.control_graph_type,
        commit: false,
    })
    .await?;
    if decided {
        return Err("consensus transaction abort received a commit decision".to_string());
    }
    // Abort every participant in the frozen fanout, including a participant whose
    // PREPARE reply was lost after its command committed. The abort command is
    // idempotent when no durable intent exists.
    for participant in participants {
        let command =
            medulla_raft_command::command::NativeMutationCommand::transaction_participant(
                medulla_server_api::api::reentry::TransactionParticipantPhase::Abort,
                coordinator_id.to_string(),
                participant.participant_id,
                None,
                coordination.server_secret,
            )?;
        let operation = format!("abort-{}", participant.participant_id);
        if !submit_consensus_transaction_command(TransactionSubmission {
            multi: coordination.multi,
            authority: coordination.authority,
            request_id: coordination.request_id,
            coordinator_id,
            operation: &operation,
            group_id: participant.group_id,
            placement_epoch: participant.placement_epoch,
            fencing_token: participant.fencing_token,
            graph_type: participant.graph_type,
            command,
        })
        .await?
        {
            return Err("consensus participant abort was not applied".to_string());
        }
    }
    submit_consensus_transaction_phase(TransactionPhaseSubmission {
        phase: TransactionConsensusPhase::Finalize,
        multi: coordination.multi,
        authority: coordination.authority,
        request_id: coordination.request_id,
        coordinator_id,
        control_group: coordination.control_group,
        control_epoch: coordination.control_epoch,
        control_fence: coordination.control_fence,
        graph_type: coordination.control_graph_type,
        commit: false,
    })
    .await
}

/// The control-plane consensus route a coordinator drives its decision, abort
/// and finalize records through, together with the identity every submission is
/// signed under. Bundled so each phase helper below stays inside the parameter
/// cap while still seeing the whole coordination context.
#[cfg(feature = "raft")]
struct TransactionCoordination<'a> {
    multi: &'a Arc<medulla_raft::raft::multi::MultiRaft>,
    authority: &'a CarrierAuthority,
    request_id: u64,
    server_secret: &'a str,
    control_group: medulla_direct_state::direct_state::GroupId,
    control_epoch: u64,
    control_fence: Option<u64>,
    control_graph_type: medulla_protocol_contracts::support_04::GraphType,
}

#[cfg(feature = "raft")]
impl TransactionCoordination<'_> {
    async fn abort(
        &self,
        fanout: &medulla_handler_txn::txn::ConsensusTransactionFanout,
    ) -> Result<bool, String> {
        abort_consensus_transaction(self, &fanout.coordinator_id, &fanout.participants).await
    }
}

/// Abort after a failed prepare, and turn the abort's OWN outcome into the
/// response the caller returns. `prepare_error` is `None` for a clean refusal
/// (the transaction simply did not commit) and `Some` for a submission failure;
/// the two cases report differently, exactly as the inline arms did.
#[cfg(feature = "raft")]
async fn resolve_failed_consensus_prepare(
    coordination: &TransactionCoordination<'_>,
    fanout: &medulla_handler_txn::txn::ConsensusTransactionFanout,
    prepare_error: Option<String>,
) -> Response {
    let request_id = coordination.request_id;
    match (coordination.abort(fanout).await, prepare_error) {
        (Ok(false), None) => Response::ok(request_id, ResultPayload::Bool(false)),
        (Ok(false), Some(error)) => Response::err(
            request_id,
            format!("consensus participant prepare failed: {error}"),
        ),
        (Ok(true), _) => Response::err(request_id, "consensus abort finalized as commit"),
        (Err(cleanup_error), None) => Response::err(request_id, cleanup_error),
        (Err(cleanup_error), Some(error)) => Response::err(
            request_id,
            format!("consensus participant prepare failed: {error}; abort failed: {cleanup_error}"),
        ),
    }
}

/// Phase 1: prepare every participant. Any refusal or submission failure aborts
/// the transaction and yields the caller's response.
#[cfg(feature = "raft")]
async fn prepare_consensus_participants(
    coordination: &TransactionCoordination<'_>,
    fanout: &medulla_handler_txn::txn::ConsensusTransactionFanout,
) -> Result<(), Box<Response>> {
    let request_id = coordination.request_id;
    for participant in &fanout.participants {
        let command =
            match medulla_raft_command::command::NativeMutationCommand::transaction_participant(
                medulla_server_api::api::reentry::TransactionParticipantPhase::Prepare,
                fanout.coordinator_id.clone(),
                participant.participant_id,
                Some(&participant.sealed_plan_source),
                coordination.server_secret,
            ) {
                Ok(command) => command,
                Err(error) => return Err(Box::new(Response::err(request_id, error))),
            };
        let operation = format!("prepare-{}", participant.participant_id);
        let submitted = submit_consensus_transaction_command(TransactionSubmission {
            multi: coordination.multi,
            authority: coordination.authority,
            request_id,
            coordinator_id: &fanout.coordinator_id,
            operation: &operation,
            group_id: participant.group_id,
            placement_epoch: participant.placement_epoch,
            fencing_token: participant.fencing_token,
            graph_type: participant.graph_type,
            command,
        })
        .await;
        match submitted {
            Ok(true) => {}
            Ok(false) => {
                return Err(Box::new(
                    resolve_failed_consensus_prepare(coordination, fanout, None).await,
                ))
            }
            Err(error) => {
                return Err(Box::new(
                    resolve_failed_consensus_prepare(coordination, fanout, Some(error)).await,
                ))
            }
        }
    }
    Ok(())
}

/// Phase 2: record the COMMIT decision on the control group.
#[cfg(feature = "raft")]
async fn decide_consensus_commit(
    coordination: &TransactionCoordination<'_>,
    fanout: &medulla_handler_txn::txn::ConsensusTransactionFanout,
) -> Result<(), Box<Response>> {
    let request_id = coordination.request_id;
    let decided = submit_consensus_transaction_phase(TransactionPhaseSubmission {
        phase: TransactionConsensusPhase::Decision,
        multi: coordination.multi,
        authority: coordination.authority,
        request_id,
        coordinator_id: &fanout.coordinator_id,
        control_group: coordination.control_group,
        control_epoch: coordination.control_epoch,
        control_fence: coordination.control_fence,
        graph_type: coordination.control_graph_type,
        commit: true,
    })
    .await;
    let decision_error = match decided {
        Ok(true) => return Ok(()),
        Ok(false) => {
            return Err(Box::new(Response::err(
                request_id,
                "consensus transaction was durably aborted",
            )))
        }
        Err(error) => error,
    };
    // A prior retry may already have decided ABORT. Conversely, if the
    // COMMIT reply was merely lost, the abort decision will conflict and
    // preserve the durable COMMIT. Either way this cleanup cannot reverse a
    // recorded outcome.
    Err(Box::new(match coordination.abort(fanout).await {
        Ok(false) => Response::err(
            request_id,
            format!("consensus transaction was durably aborted: {decision_error}"),
        ),
        Ok(true) => Response::err(request_id, "consensus abort finalized as commit"),
        Err(cleanup_error) => Response::err(
            request_id,
            format!(
                "consensus decision failed: {decision_error}; resolution failed: {cleanup_error}"
            ),
        ),
    }))
}

/// Phase 3: drive every participant to COMMIT. The decision is already durable,
/// so a failure here is reported for retry rather than aborted.
#[cfg(feature = "raft")]
async fn commit_consensus_participants(
    coordination: &TransactionCoordination<'_>,
    fanout: &medulla_handler_txn::txn::ConsensusTransactionFanout,
) -> Result<(), Box<Response>> {
    let request_id = coordination.request_id;
    for participant in &fanout.participants {
        let command =
            match medulla_raft_command::command::NativeMutationCommand::transaction_participant(
                medulla_server_api::api::reentry::TransactionParticipantPhase::Commit,
                fanout.coordinator_id.clone(),
                participant.participant_id,
                Some(&participant.sealed_plan_source),
                coordination.server_secret,
            ) {
                Ok(command) => command,
                Err(error) => return Err(Box::new(Response::err(request_id, error))),
            };
        let operation = format!("commit-{}", participant.participant_id);
        match submit_consensus_transaction_command(TransactionSubmission {
            multi: coordination.multi,
            authority: coordination.authority,
            request_id,
            coordinator_id: &fanout.coordinator_id,
            operation: &operation,
            group_id: participant.group_id,
            placement_epoch: participant.placement_epoch,
            fencing_token: participant.fencing_token,
            graph_type: participant.graph_type,
            command,
        })
        .await
        {
            Ok(true) => {}
            Ok(false) => {
                return Err(Box::new(Response::err(
                    request_id,
                    "decided consensus participant did not commit; retry will resume",
                )))
            }
            Err(error) => {
                return Err(Box::new(Response::err(
                    request_id,
                    format!("decided consensus participant commit failed: {error}"),
                )))
            }
        }
    }
    Ok(())
}

#[cfg(feature = "raft")]
pub struct TransactionExecution<'a> {
    pub state: &'a Arc<RwLock<ServerState>>,
    pub request_id: u64,
    pub authority: &'a CarrierAuthority,
    pub server_secret: &'a str,
    pub multi: Arc<medulla_raft::raft::multi::MultiRaft>,
    pub control: medulla_raft::raft::multi::RoutedRaftHandle,
    pub control_graph_type: medulla_protocol_contracts::support_04::GraphType,
    pub prepared_bytes: &'a [u8],
}

#[cfg(feature = "raft")]
pub async fn execute_consensus_transaction(execution: TransactionExecution<'_>) -> Response {
    let TransactionExecution {
        state,
        request_id,
        authority,
        server_secret,
        multi,
        control,
        control_graph_type,
        prepared_bytes,
    } = execution;
    let fanout = match medulla_handler_txn::txn::build_consensus_transaction_fanout(
        state,
        authority.agent_id(),
        prepared_bytes,
    )
    .await
    {
        Ok(fanout) => fanout,
        Err(error) => return Response::err(request_id, error),
    };
    let coordination = TransactionCoordination {
        multi: &multi,
        authority,
        request_id,
        server_secret,
        control_group: control.group_id,
        control_epoch: control.epoch,
        control_fence: control.placed.then_some(control.group_id),
        control_graph_type,
    };
    if let Err(response) = prepare_consensus_participants(&coordination, &fanout).await {
        return *response;
    }
    if let Err(response) = decide_consensus_commit(&coordination, &fanout).await {
        return *response;
    }
    if let Err(response) = commit_consensus_participants(&coordination, &fanout).await {
        return *response;
    }
    match submit_consensus_transaction_phase(TransactionPhaseSubmission {
        phase: TransactionConsensusPhase::Finalize,
        multi: coordination.multi,
        authority: coordination.authority,
        request_id,
        coordinator_id: &fanout.coordinator_id,
        control_group: coordination.control_group,
        control_epoch: coordination.control_epoch,
        control_fence: coordination.control_fence,
        graph_type: coordination.control_graph_type,
        commit: true,
    })
    .await
    {
        Ok(true) => Response::ok(request_id, ResultPayload::Bool(true)),
        Ok(false) => Response::err(request_id, "consensus transaction finalized as abort"),
        Err(error) => Response::err(request_id, error),
    }
}
