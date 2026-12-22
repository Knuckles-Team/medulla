//! The stayed remainder of the typed result contract
//! (MEDULLA-CONTRACT-R076.3 row 8).
//!
//! The moved partition — the markers, the visitor machinery and every other
//! result domain — lives in medulla-protocol-types-result-contract. What stays
//! is welded to the Method registry side:
//!
//! * `query` — its `GetChangeEnvelope` result carries
//!   `change_envelope::ChangeEnvelopeRecord`, an envelope record welded to
//!   `ChangeEnvelope`, which embeds `MutationBatch`, which is welded to the
//!   `Method` enum.
//! * `storage` — its result bodies are the `storage_wire` types of
//!   medulla-protocol-types-result-contract; its markers stay with the storage methods.
//! * `visit_all` — the published enumeration order spans every domain, so it
//!   must see the stayed declarations and call into the moved ones.

pub mod query;
pub mod storage;

use medulla_protocol_types_result_contract::result_contract::ResultVisitor;

/// Hand every declared result marker to `visitor`, domain by domain.
///
/// The call order is the contract's published enumeration order and must not
/// change: the moved domains are called through the dependency edge, the two
/// stayed domains inline.
pub fn visit_all<V: ResultVisitor>(visitor: &mut V) {
    medulla_protocol_types_result_contract::result_contract::cluster::visit_cluster(visitor);
    medulla_protocol_types_result_contract::result_contract::compute::visit_compute(visitor);
    medulla_protocol_types_result_contract::result_contract::coordination::visit_coordination(
        visitor,
    );
    medulla_protocol_types_result_contract::result_contract::graph::visit_graph(visitor);
    medulla_protocol_types_result_contract::result_contract::ingestion::visit_ingestion(visitor);
    medulla_protocol_types_result_contract::result_contract::messaging::visit_messaging(visitor);
    query::visit_query(visitor);
    medulla_protocol_types_result_contract::result_contract::reasoning::visit_reasoning(visitor);
    medulla_protocol_types_result_contract::result_contract::security::visit_security(visitor);
    storage::visit_storage(visitor);
    medulla_protocol_types_result_contract::result_contract::transactions::visit_transactions(
        visitor,
    );
}
