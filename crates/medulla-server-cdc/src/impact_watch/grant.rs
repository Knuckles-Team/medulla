//! The impact watch's graph access: `service:impact-watch` may read and write
//! exactly the graphs the operator opted in (`MEDULLA_IMPACT_ON_WRITE`),
//! one engine-provisioned role per graph (`impact-watch:<graph>`).

use medulla_isolation::isolation::IsolationLayer;
use medulla_server_api_knob_config::service_grant::ServiceGraphGrant;

/// The service principal the watch writeback rides as its acting host (the
/// writeback itself acts as the watch node's writer, MEDULLA-PLACEMENT-
/// R790.3); this standing graph grant still names it until the R762 sweep.
pub(crate) const WATCH_ACTOR: &str = "service:impact-watch";

const GRANT: ServiceGraphGrant<'static> = ServiceGraphGrant {
    actor: WATCH_ACTOR,
    role_prefix: "impact-watch",
    unbootstrapped: "IMPACT_WATCH_POLICY_UNBOOTSTRAPPED",
};

/// Let [`WATCH_ACTOR`] read and write exactly `graph`. Idempotent.
pub fn ensure(isolation: &mut IsolationLayer, graph: &str) -> Result<(), String> {
    GRANT.ensure(isolation, graph)
}
