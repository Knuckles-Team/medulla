//! The login an open connection rests on (MEDULLA-IDENTITY-R789).
//!
//! A connection keeps no right of its own from its sign-in. Every listener remembers the login here
//! and asks before each statement, and while it waits for one, whether the login still stands.

use std::sync::Arc;
use std::time::Duration;

use medulla_identity_core_types::identity::WireLoginRecord;
use medulla_isolation::isolation::IsolationLayer;
use medulla_server_api::state::ServerState;
use tokio::sync::RwLock;

/// Stable refusal code of a connection whose login ended.
pub const SESSION_REVOKED: &str = "SESSION_REVOKED";

/// What the client of such a connection is told; it is the same for every listener.
pub fn session_revoked() -> String {
    format!("{SESSION_REVOKED}: the login of this connection has ended; sign in again")
}

/// The login one open connection rests on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionLogin {
    /// The name and the creation time of the login's record; `None` for an engine agent, which has
    /// none. A login that is revoked and granted anew is another login.
    record: Option<(String, u64)>,
    actor: String,
    /// Whether the engine knew the actor at the sign-in. A person who is disabled or removed is
    /// known no more.
    known: bool,
}

impl SessionLogin {
    /// The login that `actor` signed in with, by `record` or as an engine agent.
    pub fn of(isolation: &IsolationLayer, record: Option<&WireLoginRecord>, actor: &str) -> Self {
        Self {
            record: record.map(|record| (record.login.clone(), record.created_ms)),
            actor: actor.to_string(),
            known: isolation.is_registered(actor),
        }
    }

    /// Whether the login still stands: its record is active and is the one of the sign-in, and the
    /// engine did not lose its actor.
    pub fn stands(&self, isolation: &IsolationLayer) -> bool {
        self.record_stands(isolation) && (!self.known || isolation.is_registered(&self.actor))
    }

    #[cfg(feature = "security")]
    fn record_stands(&self, isolation: &IsolationLayer) -> bool {
        let Some((login, created_ms)) = &self.record else {
            return true;
        };
        isolation
            .rbac()
            .identity_store()
            .wire_login(login)
            .is_some_and(|record| record.is_active() && record.created_ms == *created_ms)
    }

    #[cfg(not(feature = "security"))]
    fn record_stands(&self, _isolation: &IsolationLayer) -> bool {
        self.record.is_none()
    }
}

/// How long a connection without a running statement may outlive its login: the time a listener
/// may keep a login record (`wire_login.cache_ttl_s`), and never less than a second.
fn period() -> Duration {
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    Duration::from_secs(knobs.wire_login_cache_ttl_s.max(1))
}

/// Return when `login` stands no more. A connection waits for this beside its client; one that has
/// not signed in yet waits for ever.
pub async fn ended(state: &Arc<RwLock<ServerState>>, login: Option<SessionLogin>) {
    let Some(login) = login else {
        return std::future::pending().await;
    };
    let mut due = tokio::time::interval(period());
    loop {
        due.tick().await;
        if !login.stands(&state.read().await.isolation) {
            return;
        }
    }
}
