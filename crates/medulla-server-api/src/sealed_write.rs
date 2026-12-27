//! A write over more than one graph or store that was admitted, sealed and not finished
//! (MEDULLA-DURABLE-KERNEL-R034.2).
//!
//! The rights of the caller are judged once, before the plan is sealed. When the process stops, or
//! a store refuses, between the parts, the engine finishes exactly the sealed plan for that caller.
//! The seal therefore says who the caller was.

use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_api_knob_config::server_context::ServerContext;

/// The caller a sealed plan was admitted for. It stands only inside the sealed bytes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealedCaller {
    /// The verified tenant.
    pub tenant: String,
    /// The opaque id under which the ledgers name the principal.
    pub principal: String,
    /// The effective agent, which owns the rows the plan creates.
    pub agent: String,
}

impl SealedCaller {
    /// The caller of a verified request.
    pub fn of(authority: &CarrierAuthority) -> Self {
        Self {
            tenant: authority.log_owner().0.to_string(),
            principal: authority.actor_scope().to_string(),
            agent: authority.agent_id().to_string(),
        }
    }

    /// The context in which the engine finishes the sealed plan of this caller. It is used only
    /// inside [`medulla_kernel::kernel::dispatch_support::finish_admitted_write`].
    pub fn context(&self, server: &ServerContext, receipt_id: &str) -> VerifiedRequestContext {
        VerifiedRequestContext::finishing_sealed_write(
            server,
            [&self.tenant, &self.principal, &self.agent],
            format!("finish-sealed-write:{receipt_id}"),
        )
    }
}

/// The place that keeps a sealed plan, and so the code that finishes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealedKind {
    /// A transaction over one or more graphs.
    Transaction,
    /// A SPARQL update over several graphs.
    SparqlUpdate,
    /// A SQL transaction over a graph and the user tables.
    SqlTransaction,
    /// A curation proposal in the decision store and in its graph.
    CurationProposal,
}

impl SealedKind {
    /// The name in the audit records.
    pub fn name(self) -> &'static str {
        match self {
            Self::Transaction => "transaction",
            Self::SparqlUpdate => "sparql_update",
            Self::SqlTransaction => "sql_transaction",
            Self::CurationProposal => "curation_proposal",
        }
    }
}

/// Which parts of a sealed write are stored. Only a write that is stored in part is finished
/// without its caller: one that is stored nowhere is half in no graph, and its caller may have
/// been told a refusal and have sent it again as another write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SealedProgress {
    /// The graphs or stores that have the write.
    pub written: Vec<String>,
    /// Those that have not, or that do not say.
    pub missing: Vec<String>,
}

impl SealedProgress {
    /// The refusal that a caller gets for a write the engine gave up because of `cause`.
    pub fn refusal(&self, cause: &str) -> String {
        let names = |parts: &[String]| {
            let quoted: Vec<String> = parts.iter().map(|part| format!("'{part}'")).collect();
            quoted.join(", ")
        };
        if self.written.is_empty() {
            return format!(
                "ENGINE_UNAVAILABLE: the commit was given up and wrote nothing ({cause})"
            );
        }
        format!(
            "TRANSACTION_PARTIALLY_COMMITTED: the engine could not finish the commit: written: {}; \
             missing: {} ({cause}); the commit has ended and a repeat answers the same",
            names(&self.written),
            names(&self.missing)
        )
    }
}
