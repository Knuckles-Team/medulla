use serde::{Deserialize, Serialize};

use medulla_protocol_types::protocol::Method;
use medulla_server_api::api::reentry::TransactionParticipantPhase;

#[cfg(feature = "modality-serving")]
use crate::modality::SanitizedModalityRaftCommand;
use medulla_server_request_identity::raft_authority::deserialize_required_option;
use medulla_server_request_identity::raft_authority::opaque_scope_is_valid;

mod catalog;
mod sealed;

use catalog::native_domain;
pub use catalog::NativeMutationDomain;
pub use catalog::NATIVE_CONSENSUS_METHODS;
use catalog::NATIVE_DOMAIN_CONSTRUCTORS;
pub use sealed::SealedNativeMethod;

/// The largest sealed native command envelope: the plaintext limit plus the
/// sealing overhead. Exposed to the Raft transport's tests, which prove it fits
/// inside one Raft frame payload.
#[cfg(any(test, feature = "test-support"))]
pub const MAX_SEALED_NATIVE_COMMAND_BYTES: usize =
    sealed::MAX_REPLICATED_COMMAND_PAYLOAD_BYTES + sealed::MAX_SEALED_NATIVE_COMMAND_OVERHEAD_BYTES;

#[cfg(test)]
mod tests;

/// Engine-native commands whose durable effect is not reducible to a GraphCore
/// mutation. New native stores must add a typed variant and deterministic replica
/// apply/snapshot support before clustered dispatch may acknowledge them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NativeMutationCommand {
    /// One source `ChangeEnvelope`, committed through its native redb
    /// transaction as a single Raft entry.
    ChangeEnvelope {
        /// The sealed change envelope.
        sealed_envelope: SealedNativeMethod,
        /// Present only for an engine-attested repository enrichment source.
        /// Sealed with the envelope so every replica seeds the same budget.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sealed_repository_budget: Option<SealedNativeMethod>,
    },
    /// Engine-owned, graph-scoped enrichment pause. The outbox lease remains
    /// local; only the budget owner row is replicated.
    EnrichmentPark {
        /// The sealed enrichment budget park record.
        sealed_park: SealedNativeMethod,
    },
    /// Sealed, engine-owned budget revision. Replica apply must atomically
    /// supersede the old outbox position and publish the replacement intent.
    EnrichmentTopUp {
        /// The sealed enrichment budget top-up transition.
        sealed_transition: SealedNativeMethod,
    },
    /// One served document/media mutation, carried as its bounded,
    /// authenticated sanitized command.
    #[cfg(feature = "modality-serving")]
    ServedModality {
        /// The sanitized modality command.
        command: Box<SanitizedModalityRaftCommand>,
    },
    /// One graph participant in the engine-owned prepare/decision/commit protocol.
    /// Prepare/commit carry the same sealed canonical plan; abort carries no plan.
    TransactionParticipant {
        /// The protocol phase this command drives.
        phase: TransactionParticipantPhase,
        /// The coordinating transaction's id.
        coordinator_id: String,
        /// This participant's index within the transaction.
        participant_id: u64,
        /// The sealed canonical plan; present for prepare and commit, absent for abort.
        #[serde(deserialize_with = "deserialize_required_option")]
        sealed_plan: Option<SealedNativeMethod>,
    },
    /// Atomic transaction outcome recorded in the control group's consensus log.
    TransactionDecision {
        /// The coordinating transaction's id.
        coordinator_id: String,
        /// `true` to commit, `false` to abort.
        commit: bool,
    },
    /// Terminalize the prepared parent only after all decided participants finish.
    TransactionFinalize {
        /// The coordinating transaction's id.
        coordinator_id: String,
        /// `true` to commit, `false` to abort.
        commit: bool,
    },
    /// Commit a scheduler-prepared analytics result in its target graph group.
    #[cfg(feature = "jobs")]
    JobPublicationCommit {
        /// The scheduler coordinator's id.
        coordinator_id: String,
        /// The sealed publication plan.
        sealed_plan: SealedNativeMethod,
    },
    /// Terminalize the scheduler row only after target-group commit succeeds.
    #[cfg(feature = "jobs")]
    JobPublicationFinalize {
        /// The scheduler coordinator's id.
        coordinator_id: String,
        /// The sealed target-group commit receipt.
        sealed_receipt: SealedNativeMethod,
    },
    /// Engine-owned cluster-node self-report. This is intentionally not a public
    /// wire [`Method`]: only Raft startup can construct the typed command.
    NodeInfo {
        /// The sealed node self-report.
        sealed_info: SealedNativeMethod,
    },
    /// Graph-adjacent state whose deterministic kernel is not `GraphCore` alone
    /// (query catalogs, ICV policy, or an explicitly materialized state image).
    GraphState {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Named OCC staging and commit coordination.
    Transaction {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Durable work-item lease/result transitions.
    /// Resource reservations and host-capacity updates use this same sealed
    /// command domain so their result-producing native apply path is ordered
    /// with the WorkItem lifecycle without introducing a second authority.
    WorkItem {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Content-addressed blob cursor/chunk/refcount transitions.
    #[cfg(feature = "blob")]
    Blob {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Namespaced key/value transitions.
    #[cfg(feature = "kv")]
    KeyValue {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Time-series append transitions.
    #[cfg(feature = "tsdb")]
    TimeSeries {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Durable analytics-job state-machine transitions.
    #[cfg(feature = "jobs")]
    AnalyticsJob {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Durable native statechart definition/instance transitions (CONCEPT:INT-P2-2),
    /// structurally identical to `AnalyticsJob` above -- own `statecharts.redb`,
    /// not graph-scoped.
    #[cfg(feature = "statechart")]
    Statechart {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// SQLite catalog import transitions.
    #[cfg(feature = "sqlite-file")]
    SqliteCatalog {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Channel, federation, UDF, streaming, trigger, and CEP control state.
    SessionControl {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Identity and RBAC policy state.
    Identity {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Cluster-wide catalog, reshard, restore, and materialized-view state.
    ClusterAdmin {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Graph registry lifecycle and multi-graph parent coordination.
    GraphLifecycle {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// Threshold-authorized mutation translation.
    Multisig {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
    /// One leader-checked finance record put (MEDULLA-FINANCE-PRIMITIVES-R004.3.2.9).
    /// The sealed `Method::FinanceRecordPut` carries the tenant, kind, schema
    /// version, validated record and `expected_head`; replica apply re-reads the
    /// stored head and writes the one upsert only when it still equals
    /// `expected_head`, else it answers `RECORD_HEAD_CONFLICT` and writes nothing.
    FinanceRecordPut {
        /// The sealed public method this domain replicates.
        sealed_method: SealedNativeMethod,
    },
}

/// One exhaustive layout for the typed command envelope. Both accessors are
/// generated from this map so a new variant cannot silently escape either its
/// domain or sealed-payload classification.
macro_rules! native_command_layout {
    ($consumer:ident) => {
        $consumer! {
            unsealed {
                ChangeEnvelope => None;
                EnrichmentPark => None;
                EnrichmentTopUp => None;
                #[cfg(feature = "modality-serving")]
                ServedModality => None;
                TransactionParticipant => Some(NativeMutationDomain::Transaction);
                TransactionDecision => Some(NativeMutationDomain::Transaction);
                TransactionFinalize => Some(NativeMutationDomain::Transaction);
                #[cfg(feature = "jobs")]
                JobPublicationCommit => Some(NativeMutationDomain::AnalyticsJob);
                #[cfg(feature = "jobs")]
                JobPublicationFinalize => Some(NativeMutationDomain::AnalyticsJob);
                NodeInfo => Some(NativeMutationDomain::ClusterAdmin);
            }
            sealed {
                GraphState => NativeMutationDomain::GraphState;
                Transaction => NativeMutationDomain::Transaction;
                WorkItem => NativeMutationDomain::WorkItem;
                #[cfg(feature = "blob")]
                Blob => NativeMutationDomain::Blob;
                #[cfg(feature = "kv")]
                KeyValue => NativeMutationDomain::KeyValue;
                #[cfg(feature = "tsdb")]
                TimeSeries => NativeMutationDomain::TimeSeries;
                #[cfg(feature = "jobs")]
                AnalyticsJob => NativeMutationDomain::AnalyticsJob;
                #[cfg(feature = "statechart")]
                Statechart => NativeMutationDomain::Statechart;
                #[cfg(feature = "sqlite-file")]
                SqliteCatalog => NativeMutationDomain::SqliteCatalog;
                SessionControl => NativeMutationDomain::SessionControl;
                Identity => NativeMutationDomain::Identity;
                ClusterAdmin => NativeMutationDomain::ClusterAdmin;
                GraphLifecycle => NativeMutationDomain::GraphLifecycle;
                Multisig => NativeMutationDomain::Multisig;
                FinanceRecordPut => NativeMutationDomain::FinanceRecordPut;
            }
        }
    };
}

macro_rules! declare_native_command_accessors {
    (
        unsealed {
            $( $(#[$unsealed_attribute:meta])* $unsealed_variant:ident => $domain:expr; )+
        }
        sealed {
            $( $(#[$sealed_attribute:meta])* $sealed_variant:ident => $sealed_domain:path; )+
        }
    ) => {
        fn command_domain(command: &NativeMutationCommand) -> Option<NativeMutationDomain> {
            match command {
                $(
                    $(#[$unsealed_attribute])*
                    NativeMutationCommand::$unsealed_variant { .. } => $domain,
                )+
                $(
                    $(#[$sealed_attribute])*
                    NativeMutationCommand::$sealed_variant { .. } => Some($sealed_domain),
                )+
            }
        }

        fn sealed_method(command: &NativeMutationCommand) -> Option<&SealedNativeMethod> {
            match command {
                $(
                    $(#[$unsealed_attribute])*
                    NativeMutationCommand::$unsealed_variant { .. } => None,
                )+
                $(
                    $(#[$sealed_attribute])*
                    NativeMutationCommand::$sealed_variant { sealed_method } => Some(sealed_method),
                )+
            }
        }
    };
}

native_command_layout!(declare_native_command_accessors);

fn validate_coordinator(coordinator_id: &str, error: &str) -> Result<(), String> {
    if opaque_scope_is_valid(coordinator_id) {
        Ok(())
    } else {
        Err(error.to_string())
    }
}

fn validate_transaction_participant(
    phase: TransactionParticipantPhase,
    coordinator_id: &str,
    sealed_plan: Option<&SealedNativeMethod>,
) -> Result<(), String> {
    validate_coordinator(
        coordinator_id,
        "transaction participant coordinator is invalid",
    )?;
    match (phase, sealed_plan) {
        (TransactionParticipantPhase::Prepare, Some(plan))
        | (TransactionParticipantPhase::Commit, Some(plan)) => plan.validate_shape(),
        (TransactionParticipantPhase::Abort, None) => Ok(()),
        _ => Err("transaction participant command has an invalid plan shape".to_string()),
    }
}

fn validate_command_shape(command: &NativeMutationCommand) -> Result<(), String> {
    match command {
        NativeMutationCommand::TransactionParticipant {
            phase,
            coordinator_id,
            sealed_plan,
            ..
        } => validate_transaction_participant(*phase, coordinator_id, sealed_plan.as_ref()),
        NativeMutationCommand::TransactionDecision { coordinator_id, .. }
        | NativeMutationCommand::TransactionFinalize { coordinator_id, .. } => {
            validate_coordinator(coordinator_id, "transaction coordinator is invalid")
        }
        #[cfg(feature = "jobs")]
        NativeMutationCommand::JobPublicationCommit {
            coordinator_id,
            sealed_plan,
        }
        | NativeMutationCommand::JobPublicationFinalize {
            coordinator_id,
            sealed_receipt: sealed_plan,
        } => {
            validate_coordinator(coordinator_id, "job publication coordinator is invalid")?;
            sealed_plan.validate_shape()
        }
        NativeMutationCommand::NodeInfo { sealed_info } => sealed_info.validate_shape(),
        NativeMutationCommand::EnrichmentPark { sealed_park } => sealed_park.validate_shape(),
        NativeMutationCommand::EnrichmentTopUp { sealed_transition } => {
            sealed_transition.validate_shape()
        }
        _ => sealed_method(command).map_or(Ok(()), SealedNativeMethod::validate_shape),
    }
}

impl NativeMutationCommand {
    pub(crate) fn validate_shape(&self) -> Result<(), String> {
        validate_command_shape(self)
    }

    /// Convert only an explicitly inventoried public mutation into its bounded,
    /// encrypted native consensus domain. There is no raw public-method variant.
    pub fn from_public_method(method: Method, server_secret: &str) -> Result<Self, Box<Method>> {
        let Some(domain) = native_domain(&method) else {
            return Err(Box::new(method));
        };
        let sealed_method = match SealedNativeMethod::new_native(server_secret, &method) {
            Ok(value) => value,
            Err(_) => return Err(Box::new(method)),
        };
        Ok(NATIVE_DOMAIN_CONSTRUCTORS[domain as usize](sealed_method))
    }

    /// The sealed native domain this command replicates under, or `None` for a
    /// command that carries no public method.
    pub fn domain(&self) -> Option<NativeMutationDomain> {
        command_domain(self)
    }

    /// Decrypt the public method a domain command carries and check it belongs to
    /// that domain; `None` for a command that carries no public method.
    pub fn open_public_method(&self, server_secret: &str) -> Result<Option<Method>, String> {
        let Some(sealed) = sealed_method(self) else {
            return Ok(None);
        };
        let method = sealed.open(server_secret)?;
        if native_domain(&method) != self.domain() {
            return Err("native Raft command method is outside its declared domain".to_string());
        }
        Ok(Some(method))
    }
}

impl NativeMutationCommand {
    /// Validate and authenticate a persisted native-history command without
    /// applying it. Snapshot install runs this over the complete history before
    /// replaying the first entry, so an invalid encrypted tail cannot leave a
    /// valid prefix applied.
    pub fn validate_replay_authentication(&self, server_secret: &str) -> Result<(), String> {
        validate_command_shape(self)?;
        match self {
            Self::TransactionParticipant { .. } => {
                self.open_transaction_plan(server_secret)?;
            }
            Self::TransactionDecision { .. } | Self::TransactionFinalize { .. } => {}
            #[cfg(feature = "jobs")]
            Self::JobPublicationCommit { .. } | Self::JobPublicationFinalize { .. } => {
                self.open_job_publication_payload(server_secret)?;
            }
            Self::NodeInfo { .. } => {
                self.open_node_info(server_secret)?;
            }
            _ => {
                self.open_public_method(server_secret)?
                    .ok_or_else(|| "native history command is not replayable".to_string())?;
            }
        }
        Ok(())
    }

    /// Build one sealed participant command for the transaction protocol.
    pub fn transaction_participant(
        phase: TransactionParticipantPhase,
        coordinator_id: String,
        participant_id: u64,
        plan: Option<&[u8]>,
        server_secret: &str,
    ) -> Result<Self, String> {
        let sealed_plan = match plan {
            Some(bytes) => Some(SealedNativeMethod::seal_value(
                server_secret,
                &bytes.to_vec(),
            )?),
            None => None,
        };
        let command = Self::TransactionParticipant {
            phase,
            coordinator_id,
            participant_id,
            sealed_plan,
        };
        validate_command_shape(&command)?;
        Ok(command)
    }

    /// Build the sealed cluster-node self-report command.
    pub fn node_info(
        info: &medulla_persistence::node_info_store::NodeInfo,
        server_secret: &str,
    ) -> Result<Self, String> {
        let command = Self::NodeInfo {
            sealed_info: SealedNativeMethod::seal_value(server_secret, info)?,
        };
        command.validate_shape()?;
        Ok(command)
    }

    /// Decrypt the node self-report this command carries.
    pub fn open_node_info(
        &self,
        server_secret: &str,
    ) -> Result<medulla_persistence::node_info_store::NodeInfo, String> {
        match self {
            Self::NodeInfo { sealed_info } => sealed_info.open_value(server_secret),
            _ => Err("command is not a cluster node-info self-report".to_string()),
        }
    }

    /// Decrypt the participant plan this command carries; `None` for an abort.
    pub fn open_transaction_plan(&self, server_secret: &str) -> Result<Option<Vec<u8>>, String> {
        match self {
            Self::TransactionParticipant {
                sealed_plan: Some(plan),
                ..
            } => plan.open_value(server_secret).map(Some),
            Self::TransactionParticipant {
                sealed_plan: None, ..
            } => Ok(None),
            _ => Err("command is not a transaction participant".to_string()),
        }
    }

    /// Build the sealed command that commits an analytics result in its target group.
    #[cfg(feature = "jobs")]
    pub fn job_publication_commit(
        coordinator_id: String,
        plan: &[u8],
        server_secret: &str,
    ) -> Result<Self, String> {
        let command = Self::JobPublicationCommit {
            coordinator_id,
            sealed_plan: SealedNativeMethod::seal_value(server_secret, &plan.to_vec())?,
        };
        validate_command_shape(&command)?;
        Ok(command)
    }

    /// Build the sealed command that terminalizes the scheduler row after the commit.
    #[cfg(feature = "jobs")]
    pub fn job_publication_finalize(
        coordinator_id: String,
        receipt: &[u8],
        server_secret: &str,
    ) -> Result<Self, String> {
        let command = Self::JobPublicationFinalize {
            coordinator_id,
            sealed_receipt: SealedNativeMethod::seal_value(server_secret, &receipt.to_vec())?,
        };
        validate_command_shape(&command)?;
        Ok(command)
    }

    /// Decrypt the plan or receipt a job publication command carries.
    #[cfg(feature = "jobs")]
    pub fn open_job_publication_payload(&self, server_secret: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::JobPublicationCommit { sealed_plan, .. } => sealed_plan.open_value(server_secret),
            Self::JobPublicationFinalize { sealed_receipt, .. } => {
                sealed_receipt.open_value(server_secret)
            }
            _ => Err("command is not a job publication command".to_string()),
        }
    }
}
