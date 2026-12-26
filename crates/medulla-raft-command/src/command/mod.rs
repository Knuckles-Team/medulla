//! The typed, AEAD-sealed command the replicated Raft state machine accepts:
//! [`ReplicatedMutation`], its native command domains, and their sealing.

use serde::{Deserialize, Serialize};

use medulla_protocol_types::protocol::Method;
use medulla_store::redb_store::enrichment_top_up::EnrichmentTopUpTransition;

#[cfg(feature = "modality-serving")]
use crate::modality::SanitizedModalityRaftCommand;

#[cfg(test)]
mod enrichment_top_up_tests;
mod native;

#[cfg(any(test, feature = "test-support"))]
pub use native::MAX_SEALED_NATIVE_COMMAND_BYTES;
pub use native::{NativeMutationCommand, SealedNativeMethod, NATIVE_CONSENSUS_METHODS};

/// Build the same pending-source outbox record for Raft command tests in both
/// this module and its top-up child. The production decoder still validates it.
#[cfg(any(test, feature = "test-support"))]
pub fn pending_repository_intent(
    snapshot: medulla_compute_assemble::parser::enrichment_snapshot::EligibleSnapshot,
    topic: &str,
) -> medulla_mutation_types::mutation_scope::MutationOutboxIntent {
    medulla_mutation_types::mutation_scope::MutationOutboxIntent {
        topic: topic.into(),
        key: snapshot.source_envelope.clone(),
        payload: rmp_serde::to_vec_named(&serde_json::json!({
            "budget_status": "unreserved",
            "snapshot": snapshot,
        }))
        .unwrap(),
        headers: Default::default(),
    }
}

/// A deterministic command accepted by the replicated state machine.
///
/// Public RPC methods are deliberately not the Raft wire schema. Every
/// caller-controlled payload is AEAD-sealed before it reaches the log, while the
/// outer variants retain the bounded state-machine domain needed for static
/// inventory and fail-closed dispatch.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReplicatedMutation {
    /// A graph mutation applied through the universal `MutationBatch` kernel.
    Graph {
        /// The sealed graph method.
        sealed_method: SealedNativeMethod,
    },
    /// An engine-native command with its own deterministic replica apply.
    Native {
        /// The typed native command.
        command: NativeMutationCommand,
    },
}

impl ReplicatedMutation {
    /// Build an engine-owned graph command. Its distinct encrypted payload is
    /// accepted only with [`RaftMutationContext::internal`] authority; verified
    /// request carriers cannot mint that authority. Internal Raft producers are
    /// part of the trusted engine boundary and are inventoried separately from
    /// the single caller-command constructor below.
    pub fn graph(method: Method, server_secret: &str) -> Result<Self, String> {
        Ok(Self::Graph {
            sealed_method: SealedNativeMethod::new(server_secret, &method)?,
        })
    }

    /// Build the sole caller-shaped graph command. The raw method is only an
    /// in-process intermediate and must be destination-bound with
    /// [`RaftRequest::bind_graph_command`] before it reaches Raft.
    pub fn caller_graph(method: Method, server_secret: &str) -> Result<Self, String> {
        Ok(Self::Graph {
            sealed_method: SealedNativeMethod::new_caller_graph(server_secret, &method)?,
        })
    }

    /// Decrypt the graph method this command carries; `None` for a native command.
    pub fn open_graph(&self, server_secret: &str) -> Result<Option<Method>, String> {
        match self {
            Self::Graph { sealed_method } => {
                sealed_method.open_graph_method(server_secret).map(Some)
            }
            Self::Native { .. } => Ok(None),
        }
    }

    /// Bind a graph command to the request and Raft group it is replicated
    /// under; native commands are left unchanged.
    pub fn bind_graph_command(
        &mut self,
        server_secret: &str,
        request: &crate::request::RaftRequest,
        group_id: medulla_direct_state::direct_state::GroupId,
    ) -> Result<(), String> {
        match self {
            Self::Graph { sealed_method } => {
                sealed_method.bind_graph_command(server_secret, request, group_id)
            }
            Self::Native { .. } => Ok(()),
        }
    }

    /// Check a graph command against the request and Raft group applying it:
    /// an internal command must carry the internal wrapper, a caller command
    /// must be bound to this request and group.
    pub fn validate_graph_command(
        &self,
        server_secret: &str,
        request: &crate::request::RaftRequest,
        group_id: medulla_direct_state::direct_state::GroupId,
    ) -> Result<(), String> {
        match self {
            Self::Graph { sealed_method } => {
                if request.mutation.is_internal() {
                    sealed_method.validate_internal_graph(server_secret)
                } else {
                    sealed_method
                        .open_bound_graph(server_secret, request, group_id)
                        .map(|_| ())
                }
            }
            Self::Native { .. } => Ok(()),
        }
    }

    /// Build the sealed native command for one source change envelope.
    pub fn change_envelope(
        envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
        server_secret: &str,
    ) -> Result<Self, String> {
        Self::change_envelope_with_budget(envelope, None, server_secret)
    }

    /// Build the sealed native command for one source change envelope and the
    /// repository enrichment budget it seeds, validated together.
    pub fn change_envelope_with_budget(
        envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
        source_budget: Option<&medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority>,
        server_secret: &str,
    ) -> Result<Self, String> {
        medulla_store::redb_store::enrichment_budget::validate_source_envelope(
            envelope,
            source_budget,
        )?;
        Ok(Self::Native {
            command: NativeMutationCommand::ChangeEnvelope {
                sealed_envelope: SealedNativeMethod::seal_value(server_secret, envelope)?,
                sealed_repository_budget: source_budget
                    .map(|budget| SealedNativeMethod::seal_value(server_secret, budget))
                    .transpose()?,
            },
        })
    }

    /// Decrypt and revalidate the change envelope and budget this command
    /// carries; `None` for any other command.
    pub fn open_change_envelope(
        &self,
        server_secret: &str,
    ) -> Result<
        Option<(
            medulla_protocol_types::change_envelope::ChangeEnvelope,
            Option<medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority>,
        )>,
        String,
    > {
        match self {
            Self::Native {
                command:
                    NativeMutationCommand::ChangeEnvelope {
                        sealed_envelope,
                        sealed_repository_budget,
                    },
            } => {
                let envelope = sealed_envelope.open_value(server_secret)?;
                let budget = sealed_repository_budget
                    .as_ref()
                    .map(|sealed| sealed.open_value(server_secret))
                    .transpose()?;
                medulla_store::redb_store::enrichment_budget::validate_source_envelope(
                    &envelope,
                    budget.as_ref(),
                )?;
                Ok(Some((envelope, budget)))
            }
            _ => Ok(None),
        }
    }

    /// Build the sealed native command for one validated enrichment budget
    /// top-up transition.
    pub fn enrichment_top_up(
        transition: &EnrichmentTopUpTransition,
        graph: &str,
        committed_at_ms: u64,
        server_secret: &str,
    ) -> Result<Self, String> {
        transition.validate(graph, committed_at_ms)?;
        Ok(Self::Native {
            command: NativeMutationCommand::EnrichmentTopUp {
                sealed_transition: SealedNativeMethod::seal_value(server_secret, transition)?,
            },
        })
    }

    /// Decrypt and revalidate the enrichment top-up transition this command
    /// carries for `graph` at `committed_at_ms`; `None` for any other command.
    pub fn open_enrichment_top_up(
        &self,
        graph: &str,
        committed_at_ms: u64,
        server_secret: &str,
    ) -> Result<Option<EnrichmentTopUpTransition>, String> {
        match self {
            Self::Native {
                command: NativeMutationCommand::EnrichmentTopUp { sealed_transition },
            } => {
                let transition = sealed_transition.open_value(server_secret)?;
                EnrichmentTopUpTransition::validate(&transition, graph, committed_at_ms)?;
                Ok(Some(transition))
            }
            _ => Ok(None),
        }
    }

    /// Build one internal replicated park command after a durable checkpoint
    /// determined that the next immutable unit is underfunded. No public
    /// Method variant can construct this command.
    pub fn enrichment_park(
        park: &medulla_work_types_orchestration::native_control::EnrichmentBudgetPark,
        server_secret: &str,
    ) -> Result<Self, String> {
        Self::validate_enrichment_park(park)?;
        Ok(Self::Native {
            command: NativeMutationCommand::EnrichmentPark {
                sealed_park: SealedNativeMethod::seal_value(server_secret, park)?,
            },
        })
    }

    /// Decrypt and revalidate the enrichment park this command carries; `None`
    /// for any other command.
    pub fn open_enrichment_park(
        &self,
        server_secret: &str,
    ) -> Result<
        Option<medulla_work_types_orchestration::native_control::EnrichmentBudgetPark>,
        String,
    > {
        match self {
            Self::Native {
                command: NativeMutationCommand::EnrichmentPark { sealed_park },
            } => {
                let park = sealed_park.open_value(server_secret)?;
                Self::validate_enrichment_park(&park)?;
                Ok(Some(park))
            }
            _ => Ok(None),
        }
    }

    fn validate_enrichment_park(
        park: &medulla_work_types_orchestration::native_control::EnrichmentBudgetPark,
    ) -> Result<(), String> {
        fn digest(value: &str) -> bool {
            medulla_method_contract::contract::Digest256::parse(value).is_ok()
        }
        if park.schema_version != 1
            || park.parked_at_ms == 0
            || park.source_envelope.is_empty()
            || park.source_envelope.len() > 512
            || park.source_envelope.chars().any(char::is_control)
            || !digest(&park.snapshot_digest)
            || !digest(&park.policy_digest)
            || park.page_number > park.next_index
            || park.required_units <= park.remaining_units
        {
            return Err("CONFLICT: replicated enrichment park is invalid".into());
        }
        Ok(())
    }

    /// Wrap one sanitized served-modality command for replication.
    #[cfg(feature = "modality-serving")]
    pub fn served_modality(command: SanitizedModalityRaftCommand) -> Self {
        Self::Native {
            command: NativeMutationCommand::ServedModality {
                command: Box::new(command),
            },
        }
    }

    #[cfg(test)]
    pub(crate) fn native_method(method: Method, server_secret: &str) -> Result<Self, Box<Method>> {
        NativeMutationCommand::from_public_method(method, server_secret)
            .map(|command| Self::Native { command })
    }
}
