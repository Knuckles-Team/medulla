//! Which methods a caller may name, directly or inside a carrier.
//!
//! Some methods are engine-internal: the engine dispatches them to itself
//! after its own admission (EH-346's `PolicyEvolutionStore` is the kernel write
//! behind `PolicyEvolution`). A caller may never name one, neither as the
//! request method nor as an operation inside a carrier -- a `ChangeEnvelope`'s
//! `MutationBatch` is the one wire shape that nests whole `Method`s.
//!
//! A carrier additionally commits its operations through the generic graph-row
//! applier, which holds no native authority. A method that commits through a
//! dedicated native kernel (WorkItem submission/lease/resource, capacity
//! leases, control leases) is therefore refused inside a carrier as well: the
//! carrier would either bypass that kernel's rules or silently do nothing.

use super::{Method, MethodWriteFamily};

/// Why a carrier may not dispatch an inner method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarrierRefusal {
    /// The contract classifies the method as engine-internal.
    EngineInternal,
    /// The method commits only through a dedicated native kernel.
    NativeAuthority,
}

impl CarrierRefusal {
    fn reason(self) -> &'static str {
        match self {
            Self::EngineInternal => "engine-internal",
            Self::NativeAuthority => "native-authority",
        }
    }
}

/// The typed error prefix of every carrier refusal.
pub const CARRIER_REFUSAL_CODE: &str = "CARRIER_INNER_METHOD_REFUSED";
/// The typed error prefix of a caller naming an engine-internal method.
pub const ENGINE_INTERNAL_CODE: &str = "ENGINE_INTERNAL_METHOD";

impl Method {
    /// Whether a caller may name this method at all. Engine-internal methods
    /// are dispatched only by the engine itself.
    pub fn is_wire_callable(&self) -> bool {
        !matches!(
            self,
            Self::PolicyEvolutionStore { .. } | Self::SyncMemorySnapshotStore { .. }
        )
    }

    /// Why a carrier must refuse this method as an inner operation, if it must.
    pub fn carrier_refusal(&self) -> Option<CarrierRefusal> {
        if !self.is_wire_callable() {
            return Some(CarrierRefusal::EngineInternal);
        }
        match self.write_family() {
            Some(
                MethodWriteFamily::WorkItemSubmission
                | MethodWriteFamily::WorkItemLease
                | MethodWriteFamily::WorkItemResource
                | MethodWriteFamily::CapacityLease,
            ) => Some(CarrierRefusal::NativeAuthority),
            Some(
                MethodWriteFamily::GraphElement
                | MethodWriteFamily::MemoryScene
                | MethodWriteFamily::Broker,
            )
            | None => None,
        }
    }

    /// The typed refusal a carrier answers for this inner method, if any.
    pub fn carrier_refusal_message(&self) -> Option<String> {
        let name = self.tag_name();
        self.carrier_refusal()
            .map(|refusal| format!("{CARRIER_REFUSAL_CODE}: {name} ({})", refusal.reason()))
    }

    /// The typed refusal for a caller naming an engine-internal method.
    pub fn engine_internal_message(&self) -> Option<String> {
        let name = self.tag_name();
        (!self.is_wire_callable()).then(|| format!("{ENGINE_INTERNAL_CODE}: {name}"))
    }
}

/// The served method one `Batch` operation stands for (MEDULLA-DURABLE-KERNEL-R871): its
/// policy supplies the scope the caller must hold for that operation.
impl From<&medulla_query_types::wire::BatchOperation> for Method {
    fn from(operation: &medulla_query_types::wire::BatchOperation) -> Self {
        use medulla_query_types::wire::BatchOperation;
        match operation {
            BatchOperation::CreateNodeIfAbsent {
                node_id,
                properties_msgpack,
            } => Self::CreateNodeIfAbsent {
                node_id: node_id.clone(),
                properties_msgpack: properties_msgpack.clone(),
            },
            BatchOperation::CompareAndSetNodeFields {
                node_id,
                conditions_msgpack,
                updates_msgpack,
            } => Self::CompareAndSetNodeFields {
                node_id: node_id.clone(),
                conditions_msgpack: conditions_msgpack.clone(),
                updates_msgpack: updates_msgpack.clone(),
            },
            BatchOperation::ClaimNext {
                label,
                updates_msgpack,
            } => Self::ClaimNext {
                label: label.clone(),
                updates_msgpack: updates_msgpack.clone(),
            },
            BatchOperation::Reinforce {
                node_id,
                now_ms,
                weight,
            } => Self::Reinforce {
                node_id: node_id.clone(),
                now_ms: *now_ms,
                weight: *weight,
            },
            BatchOperation::GetNodeProperties { node_id } => Self::GetNodeProperties {
                node_id: node_id.clone(),
            },
        }
    }
}
