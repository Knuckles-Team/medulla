//! The rights a write was admitted on, asked again where it commits (MEDULLA-IDENTITY-R760.29).
//!
//! A write may wait between its admission and its commit. Where the wait ends it asks here: as
//! long as the stored policy has the revision it was admitted on, that is one comparison. After
//! a change it compares what the caller held then with what it holds now. A caller that lost
//! nothing goes on, whatever it gained; one that lost something sends the write again, and the
//! new admission judges it on what is stored then.

use std::sync::Arc;
use std::time::Instant;

use medulla_identity_core_types::acl::AgentRole;
use medulla_identity_core_types::identity::ScopeClassifier;
use medulla_semantic_index::commit_rights::{CommitRights, JUDGED_ANEW};

use super::{RbacAuthoritySnapshot, RbacPolicyStore};

/// The refusal of every delegation that can not be used, whatever the reason.
pub const DELEGATION_UNUSABLE: &str = "DELEGATION_INVALID: the agent-run delegation is not active";
const POLICY_UNREADABLE: &str =
    "ENGINE_UNAVAILABLE: the stored rights can not be read; this step is not stored";

/// The agent-run delegation a request acts under.
pub struct ActingDelegation {
    pub id: String,
    pub tenant: String,
    pub scopes: &'static (dyn ScopeClassifier + Sync),
}

struct AdmittedRights {
    store: Arc<dyn RbacPolicyStore>,
    /// `None` when the store could not be read at admission: nothing may commit on that.
    held: Option<RbacAuthoritySnapshot>,
    agent: String,
    delegation: Option<ActingDelegation>,
    admitted_ms: u64,
    since: Instant,
    /// Whether the caller held an elevation, which ends by the clock without a new revision.
    timed: bool,
}

/// What `agent` was admitted on at `admitted_ms`, held against `store` at each commit.
pub(crate) fn admitted(
    store: Arc<dyn RbacPolicyStore>,
    agent: &str,
    delegation: Option<ActingDelegation>,
    admitted_ms: u64,
) -> Arc<dyn CommitRights> {
    let held = store.authority_snapshot().ok();
    let timed = held.as_ref().is_some_and(|held| {
        held.policy()
            .elevations()
            .active_for(agent, admitted_ms)
            .next()
            .is_some()
    });
    Arc::new(AdmittedRights {
        store,
        held,
        agent: agent.to_string(),
        delegation,
        admitted_ms,
        since: Instant::now(),
        timed,
    })
}

impl AdmittedRights {
    /// The clock of the admission, moved on by the time that passed since.
    fn now_ms(&self) -> u64 {
        let waited = u64::try_from(self.since.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.admitted_ms.saturating_add(waited)
    }

    fn stand_at(&self, now_ms: u64) -> Result<(), String> {
        let held = self.held.as_ref().ok_or(POLICY_UNREADABLE)?;
        let ends_by_clock = self.timed || self.delegation.is_some();
        if !ends_by_clock
            && self
                .store
                .current_version()
                .is_ok_and(|revision| revision == held.revision())
        {
            return Ok(());
        }
        let now = self
            .store
            .authority_snapshot()
            .map_err(|_| POLICY_UNREADABLE)?;
        if let Some(delegation) = &self.delegation {
            let record = self
                .store
                .delegation(&delegation.id)
                .map_err(|_| POLICY_UNREADABLE)?;
            now.policy()
                .identity_store()
                .delegated_actor(record, &delegation.tenant, now_ms, delegation.scopes)
                .ok_or(DELEGATION_UNUSABLE)?;
        }
        match lost(held, &now, &self.agent, self.admitted_ms, now_ms) {
            None => Ok(()),
            Some(right) => Err(refusal(&right)),
        }
    }
}

/// The delegation of a run that a process works on for its submitter.
struct RunDelegation {
    store: Arc<dyn RbacPolicyStore>,
    delegation: ActingDelegation,
    submitter: String,
    admitted_ms: u64,
    since: Instant,
}

/// The delegation `submitter` gave to a run, to be asked where the state of the run is written:
/// it is not withdrawn and not over, its person is active and holds every right it names
/// (MEDULLA-IDENTITY-R760.41).
pub fn of_a_run(
    store: Arc<dyn RbacPolicyStore>,
    delegation: ActingDelegation,
    submitter: String,
    admitted_ms: u64,
) -> Arc<dyn CommitRights> {
    Arc::new(RunDelegation {
        store,
        delegation,
        submitter,
        admitted_ms,
        since: Instant::now(),
    })
}

impl CommitRights for RunDelegation {
    fn still_stand(&self) -> Result<(), String> {
        let waited = u64::try_from(self.since.elapsed().as_millis()).unwrap_or(u64::MAX);
        let now_ms = self.admitted_ms.saturating_add(waited);
        let now = self
            .store
            .authority_snapshot()
            .map_err(|_| POLICY_UNREADABLE)?;
        let ActingDelegation { id, tenant, scopes } = &self.delegation;
        let record = self.store.delegation(id).map_err(|_| POLICY_UNREADABLE)?;
        now.policy()
            .identity_store()
            .delegated_actor(record, tenant, now_ms, *scopes)
            .filter(|actor| actor.principal == self.submitter)
            .map(drop)
            .ok_or_else(|| DELEGATION_UNUSABLE.to_string())
    }
}

impl CommitRights for AdmittedRights {
    fn still_stand(&self) -> Result<(), String> {
        self.stand_at(self.now_ms())
    }
}

/// The refusal of a write whose caller lost `right` while it waited.
pub(crate) fn refusal(right: &str) -> String {
    format!(
        "WRITE_CONFLICT: the caller lost {right} while the write waited; this step is not \
         stored{JUDGED_ANEW}"
    )
}

/// The first right `agent` held in `held` and does not hold in `now`.
fn lost(
    held: &RbacAuthoritySnapshot,
    now: &RbacAuthoritySnapshot,
    agent: &str,
    held_ms: u64,
    now_ms: u64,
) -> Option<String> {
    let unchanged = held.policy_digest() == now.policy_digest()
        && held.identity_digest() == now.identity_digest();
    let Some(before) = held.identities().get(agent) else {
        // It may have been known in between, when the write was judged.
        let unknown = !unchanged && !now.identities().contains_key(agent);
        return unknown.then(|| "its identity".to_string());
    };
    let elevations = now.policy().elevations();
    let ended = held
        .policy()
        .elevations()
        .active_for(agent, held_ms)
        .any(|lease| {
            !elevations
                .active_for(agent, now_ms)
                .any(|kept| kept.elevation_id == lease.elevation_id)
        });
    if ended {
        return Some("an elevation".to_string());
    }
    if unchanged {
        return None;
    }
    let Some(after) = now.identities().get(agent) else {
        return Some("its identity".to_string());
    };
    if after.role != before.role && after.role != AgentRole::System {
        return Some("its kind of identity".to_string());
    }
    let gone = |before: &[String], after: &[String]| {
        before.iter().find(|name| !after.contains(name)).cloned()
    };
    if let Some(team) = gone(&before.teams, &after.teams) {
        return Some(format!("the team '{team}'"));
    }
    if let Some(role) = gone(&before.roles, &after.roles) {
        return Some(format!("the role '{role}'"));
    }
    let kept = held.policy().kept_by(now.policy(), &after.roles);
    (!kept).then(|| "a grant of its roles".to_string())
}
