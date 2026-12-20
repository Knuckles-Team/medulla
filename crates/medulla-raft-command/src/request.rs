//! The application request replicated through Raft: one typed command bound to
//! its graph and its verified mutation authority.

use serde::{Deserialize, Serialize};

use medulla_direct_state::direct_state::GroupId;
use medulla_server_api_knob_config::RaftMutationContext;

use crate::command::{NativeMutationCommand, ReplicatedMutation};

/// The application request replicated through Raft: one typed command targeted at
/// a named graph and bound to verified mutation authority.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RaftRequest {
    /// The SANITIZED graph file-name (the same key the persistence tier uses).
    pub graph_fname: String,
    /// Human-readable graph name (used to create the graph in the registry if a
    /// follower has never seen it). For `__commons__` both are the same.
    pub graph_name: String,
    /// The graph's type, used only when the follower must create the graph.
    pub graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    /// The typed deterministic state-machine command.
    pub command: ReplicatedMutation,
    /// Leader-selected commit time for operations whose atomic durable record
    /// includes it; ordinary mutations carry their verified boundary timestamp.
    pub committed_at_ms: u64,
    /// Universal mutation authority supplied by the verified request boundary or
    /// an explicit engine-internal constructor. It is mandatory in every log entry.
    pub mutation: RaftMutationContext,
}

impl RaftRequest {
    /// Check the request is well formed: graph names agree, the mutation
    /// authority is valid, and the command has its bounded shape.
    pub fn validate(&self) -> Result<(), String> {
        if self.graph_fname.trim().is_empty() || self.graph_name.trim().is_empty() {
            return Err("Raft request graph authority must not be empty".to_string());
        }
        if self.graph_fname != medulla_kernel::persist::sanitize(&self.graph_name) {
            return Err(
                "Raft request graph file name does not match the sanitized graph name".to_string(),
            );
        }
        self.mutation.validate()?;
        self.validate_identity_bootstrap()?;
        self.validate_command_shape()
    }

    fn validate_identity_bootstrap(&self) -> Result<(), String> {
        if self.mutation.identity_bootstrap
            && (self.graph_name != "__commons__"
                || self.graph_fname != medulla_kernel::persist::sanitize("__commons__")
                || self.mutation.tenant_scope == RaftMutationContext::internal_tenant_scope()
                || !matches!(
                    &self.command,
                    ReplicatedMutation::Native {
                        command: NativeMutationCommand::Identity { .. }
                    }
                ))
        {
            return Err(
                "Raft identity bootstrap authority is bound to a verified __commons__ identity command"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn validate_command_shape(&self) -> Result<(), String> {
        match &self.command {
            ReplicatedMutation::Graph { sealed_method } => sealed_method.validate_shape()?,
            ReplicatedMutation::Native {
                command:
                    NativeMutationCommand::ChangeEnvelope {
                        sealed_envelope,
                        sealed_repository_budget,
                    },
            } => {
                sealed_envelope.validate_shape()?;
                if let Some(budget) = sealed_repository_budget {
                    budget.validate_shape()?;
                }
            }
            #[cfg(feature = "modality-serving")]
            ReplicatedMutation::Native {
                command: NativeMutationCommand::ServedModality { .. },
            } => {}
            ReplicatedMutation::Native { command } => command.validate_shape()?,
        }
        Ok(())
    }

    /// Bind this request's graph command to its authority and the selected
    /// Raft group, refusing a fencing token for another group.
    pub fn bind_graph_command(
        &mut self,
        server_secret: &str,
        group_id: GroupId,
    ) -> Result<(), String> {
        if self
            .mutation
            .fencing_token
            .is_some_and(|token| token != group_id)
        {
            return Err("Raft mutation fencing token does not match selected group".to_string());
        }
        let mut command = self.command.clone();
        command.bind_graph_command(server_secret, self, group_id)?;
        self.command = command;
        Ok(())
    }

    /// Check this request's graph command is bound to its authority and the
    /// applying Raft group, refusing a fencing token for another group.
    pub fn validate_graph_command(
        &self,
        server_secret: &str,
        group_id: GroupId,
    ) -> Result<(), String> {
        if self
            .mutation
            .fencing_token
            .is_some_and(|token| token != group_id)
        {
            return Err("Raft mutation fencing token does not match applying group".to_string());
        }
        self.command
            .validate_graph_command(server_secret, self, group_id)
    }
}

/// openraft 0.10's `AppData` bound now requires `Display` (the log entry is
/// `Display`). A terse graph-only form is sufficient for the trace/log lines
/// openraft emits and avoids rendering command payloads.
impl std::fmt::Display for RaftRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RaftRequest(graph={})", self.graph_name)
    }
}

#[cfg(test)]
mod raft_authority_contract_tests {
    use super::*;
    use medulla_protocol_types::protocol::Method;

    #[derive(Serialize)]
    struct RequestWithoutAuthority {
        graph_fname: String,
        graph_name: String,
        graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
        command: ReplicatedMutation,
        committed_at_ms: u64,
    }

    #[derive(Serialize)]
    struct RequestWithoutCommitTime {
        graph_fname: String,
        graph_name: String,
        graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
        command: ReplicatedMutation,
        mutation: RaftMutationContext,
    }

    #[derive(Serialize)]
    struct RequestWithPublicMethodField {
        graph_fname: String,
        graph_name: String,
        graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
        method: Method,
        committed_at_ms: u64,
        mutation: RaftMutationContext,
    }

    #[derive(Serialize)]
    struct MutationWithoutIdentityBootstrap {
        batch_id: String,
        request_id: u64,
        tenant_scope: String,
        principal_fingerprint: String,
        placement_epoch: u64,
        fencing_token: Option<u64>,
        created_at_ms: u64,
    }

    fn method() -> Method {
        Method::RemoveNode {
            node_id: "node".to_string(),
        }
    }

    #[test]
    fn current_request_requires_explicit_commit_and_mutation_authority_fields() {
        let mutation =
            RaftMutationContext::internal("raft-contract-test", "graph", "operation", 1, 1);
        let current = RaftRequest {
            graph_fname: "graph".to_string(),
            graph_name: "graph".to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
            command: ReplicatedMutation::graph(method(), "cluster-test-key").unwrap(),
            committed_at_ms: 1,
            mutation: mutation.clone(),
        };
        let encoded = rmp_serde::to_vec_named(&current).unwrap();
        assert!(rmp_serde::from_slice::<RaftRequest>(&encoded).is_ok());

        let missing_bootstrap_authority = MutationWithoutIdentityBootstrap {
            batch_id: mutation.batch_id.clone(),
            request_id: mutation.request_id,
            tenant_scope: mutation.tenant_scope.clone(),
            principal_fingerprint: mutation.principal_fingerprint.clone(),
            placement_epoch: mutation.placement_epoch,
            fencing_token: mutation.fencing_token,
            created_at_ms: mutation.created_at_ms,
        };
        let encoded = rmp_serde::to_vec_named(&missing_bootstrap_authority).unwrap();
        assert!(rmp_serde::from_slice::<RaftMutationContext>(&encoded).is_err());

        let missing_authority = RequestWithoutAuthority {
            graph_fname: "graph".to_string(),
            graph_name: "graph".to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
            command: ReplicatedMutation::graph(method(), "cluster-test-key").unwrap(),
            committed_at_ms: 1,
        };
        let encoded = rmp_serde::to_vec_named(&missing_authority).unwrap();
        assert!(rmp_serde::from_slice::<RaftRequest>(&encoded).is_err());

        let missing_commit_time = RequestWithoutCommitTime {
            graph_fname: "graph".to_string(),
            graph_name: "graph".to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
            command: ReplicatedMutation::graph(method(), "cluster-test-key").unwrap(),
            mutation: mutation.clone(),
        };
        let encoded = rmp_serde::to_vec_named(&missing_commit_time).unwrap();
        assert!(rmp_serde::from_slice::<RaftRequest>(&encoded).is_err());

        let obsolete_shape = RequestWithPublicMethodField {
            graph_fname: "graph".to_string(),
            graph_name: "graph".to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
            method: method(),
            committed_at_ms: 1,
            mutation,
        };
        let encoded = rmp_serde::to_vec_named(&obsolete_shape).unwrap();
        assert!(rmp_serde::from_slice::<RaftRequest>(&encoded).is_err());
    }

    fn request_for_graph(graph_name: &str, graph_fname: String) -> RaftRequest {
        RaftRequest {
            graph_fname,
            graph_name: graph_name.to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
            command: ReplicatedMutation::graph(method(), "cluster-test-key").unwrap(),
            committed_at_ms: 1,
            mutation: RaftMutationContext::internal(
                "raft-contract-test",
                graph_name,
                "graph-name-binding",
                1,
                1,
            ),
        }
    }

    #[test]
    fn request_rejects_logical_graph_names_in_the_physical_file_name_slot() {
        let hashed_graph = "x".repeat(2_048);
        for graph_name in ["a:b".to_string(), hashed_graph] {
            let graph_fname = medulla_kernel::persist::sanitize(&graph_name);
            assert_ne!(graph_name, graph_fname);
            assert!(request_for_graph(&graph_name, graph_fname.clone())
                .validate()
                .is_ok());

            let logical_name = request_for_graph(&graph_name, graph_name.clone())
                .validate()
                .expect_err("logical graph name must not be accepted as a file name");
            assert!(
                logical_name.contains("sanitized graph name"),
                "{logical_name}"
            );

            let mismatched_name = request_for_graph(
                &graph_name,
                medulla_kernel::persist::sanitize("different-graph"),
            )
            .validate()
            .expect_err("a different sanitized graph must not be accepted");
            assert!(
                mismatched_name.contains("sanitized graph name"),
                "{mismatched_name}"
            );
        }
    }
}
