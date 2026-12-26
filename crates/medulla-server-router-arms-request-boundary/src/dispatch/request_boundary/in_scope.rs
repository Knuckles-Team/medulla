//! The scope a served request is answered in: what it was admitted to, and the answer when the
//! store refused a commit of it (MEDULLA-IDENTITY-R760.29).

use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::request_scope::{self, Admitted};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use std::future::Future;
use tokio::sync::RwLock;

/// What the caller of a request was admitted to.
pub enum Admission {
    /// To write. The store asks the rights of the caller again when the write is its turn.
    ToWrite,
    /// To read: a commit is refused.
    ToRead,
    /// To read in the turn of a writer. The store asks the rights of the caller there, and a
    /// commit is refused.
    ToReadInTurn,
    /// A replicated apply, which was admitted where it was proposed.
    Replicated,
}

/// Run `answer` for `caller` on what it was admitted to. `graph` is the graph the request writes
/// rows of, when it writes one.
pub async fn answered(
    state: &RwLock<ServerState>,
    req_id: u64,
    caller: &VerifiedRequestContext,
    admission: Admission,
    graph: Option<&str>,
    answer: impl Future<Output = Response>,
) -> Response {
    let agent = caller.agent_id();
    let admitted = match admission {
        Admission::ToWrite => {
            Admitted::ToWrite(request_scope::held_when_judged(state, caller).await)
        }
        Admission::ToReadInTurn => {
            Admitted::ToReadInTurn(request_scope::held_when_judged(state, caller).await)
        }
        Admission::ToRead => Admitted::ToRead,
        Admission::Replicated => Admitted::Replicated,
    };
    let (response, unreadable) = request_scope::watched_as(admitted, async {
        let response = answer.await;
        if response.error.is_none() {
            return response;
        }
        // MEDULLA-DURABLE-KERNEL-R086.13: a commit refused for an unreadable row answers with
        // that refusal, also when a handler wrapped it.
        if let Some(refusal) = request_scope::refused_for_rows() {
            return Response::err(req_id, refusal);
        }
        match request_scope::refused_for_rights() {
            Some(refusal) => {
                Response::err(req_id, lost_right(state, Some(agent), graph, refusal).await)
            }
            None => response,
        }
    })
    .await;
    if unreadable {
        return Response::err(req_id, request_scope::VECTORS_UNREADABLE);
    }
    response
}

/// The answer to a write that `refusal` stopped because its caller lost a right while it waited
/// (MEDULLA-IDENTITY-R760.29). When the caller no longer writes `graph`, sending the request again
/// can not help, so it is told that instead.
async fn lost_right(
    state: &RwLock<ServerState>,
    caller: Option<&str>,
    graph: Option<&str>,
    refusal: String,
) -> String {
    use medulla_server_api::request_scope::JUDGED_ANEW;
    let Some(graph) = graph.filter(|_| refusal.contains(JUDGED_ANEW)) else {
        return refusal;
    };
    let write = medulla_isolation::isolation::AccessLevel::Write;
    let state = state.read().await;
    let denied = medulla_server_auth::access::graph_denial(&state, caller, graph, write);
    match (denied, refusal.split_once(": ")) {
        (Some(denied), Some((_, reason))) => {
            format!("{denied}: {}", reason.replace(JUDGED_ANEW, ""))
        }
        _ => refusal,
    }
}
