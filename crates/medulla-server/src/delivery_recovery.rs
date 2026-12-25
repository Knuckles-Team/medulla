//! The boot recovery of deliveries (MEDULLA-SDLC-R019.13).
//!
//! Once, after the listeners bind, every resident graph is read for deliveries whose running
//! assignment lost its lease while the engine was down. The pass no longer mints a service
//! actor: the delivery record names the sender that mandated it, and each sender's recovery
//! runs under that sender's captured authority record (MEDULLA-PLACEMENT-R790.3, the
//! Delivery-recovery row), minted the way the job runner mints a job's context, with
//! `engine:delivery-recovery` riding as the acting host. The boot step and a delivery's own
//! feedback recovery are one code path: the same `recover_deliveries_at_boot`, the same
//! `recover_assignments`, the same new pending assignment with its recovery note and the same
//! one-batch commit — now committed by the sender, not by a standing identity. A record that
//! names no sender names no originator: the pass leaves it alone. A second pass changes
//! nothing, because a replaced assignment is already ended.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_types_contract::engine_hold_machine::EngineWork;
use tokio::sync::RwLock;

/// The acting host the recovery's captured contexts record (MEDULLA-PLACEMENT-R790.3):
/// the engine's own recovery name, beside the delivery's sender as the principal.
pub const DELIVERY_RECOVERY_ACTOR: &str = "engine:delivery-recovery";

static CALLS: AtomicU64 = AtomicU64::new(0);

/// The context one sender's recovery runs under: the sender — the principal the delivery
/// record's mandate names — under the authority record captured for it holding exactly the
/// row's scope set, with [`DELIVERY_RECOVERY_ACTOR`] as the acting host. No fixed service
/// actor is minted and no standing grant is provisioned.
#[cfg(feature = "jobs")]
fn originator_context(originator: &str, tenant: &str) -> Result<VerifiedRequestContext, String> {
    if originator.trim().is_empty() {
        return Err(
            "DELIVERY_RECOVERY_NO_ORIGINATOR: the delivery record names no sender; the recovery is refused"
                .to_string(),
        );
    }
    let authority = medulla_jobs::actor_authority::actor_authority(
        originator,
        tenant,
        medulla_jobs::actor_authority::DELIVERY_RECOVERY_SCOPES,
    )
    .map_err(|error| format!("the delivery recovery authority was not captured: {error:?}"))?;
    Ok(VerifiedRequestContext::acting_for_job(
        &authority,
        DELIVERY_RECOVERY_ACTOR,
    ))
}

/// The fail-closed answer of a build that carries no job authority: without the `jobs`
/// feature there is no captured originator record to mint from, and a recovery never falls
/// back to a service actor (MEDULLA-PLACEMENT-R790.3), so every step is refused with a
/// typed code.
#[cfg(not(feature = "jobs"))]
fn originator_context(_originator: &str, _tenant: &str) -> Result<VerifiedRequestContext, String> {
    Err(
        "DELIVERY_RECOVERY_NO_JOB_AUTHORITY: this build carries no job authority (the \"jobs\" feature is off); the recovery is refused"
            .to_string(),
    )
}

/// Recover the deliveries of every resident graph once. Answers how many deliveries changed; a
/// graph that refuses is logged and the others still recover.
pub async fn run_once(state: &Arc<RwLock<ServerState>>) -> u32 {
    let (graphs, anonymous) = {
        let current = state.read().await;
        let graphs: Vec<String> = current
            .registry
            .all_entries()
            .iter()
            .map(|entry| entry.name.clone())
            .collect();
        (graphs, current.local_anonymous)
    };
    let mut changed = 0;
    for graph in graphs {
        if anonymous {
            // The anonymous local owner is the engine's own local identity: the pass runs
            // under it, as it always has.
            let key = format!(
                "delivery-recovery:{graph}:{}",
                CALLS.fetch_add(1, Ordering::Relaxed)
            );
            let context = VerifiedRequestContext::anonymous_local(Some(key));
            match medulla_server_router_arms_request_boundary::dispatch::router::sdlc::recover_deliveries_at_boot(
                state, &graph, &context,
            )
            .await
            {
                Ok(count) => changed += count,
                Err(error) => {
                    tracing::warn!(%graph, %error, "delivery recovery refused for the graph");
                }
            }
            continue;
        }
        // The discovery read names the senders whose deliveries hold a running assignment;
        // one recovery runs per distinct sender, under that sender's own captured authority.
        let candidates =
            medulla_server_router_arms_request_boundary::dispatch::router::sdlc::boot_delivery_candidates(
                state, &graph,
            )
            .await;
        let mut senders: BTreeSet<(String, String)> = BTreeSet::new();
        for delivery in candidates {
            if delivery.mandate.actor.trim().is_empty() {
                // A record written before the mandate named a sender names no originator:
                // an originator-caused actor never runs without one
                // (MEDULLA-PLACEMENT-R790.3), so the pass leaves the delivery alone.
                continue;
            }
            senders.insert((delivery.mandate.actor.clone(), delivery.tenant.clone()));
        }
        for (originator, tenant) in senders {
            let context = match originator_context(&originator, &tenant) {
                Ok(context) => context,
                Err(error) => {
                    tracing::warn!(%graph, %originator, %error, "delivery recovery has no originator context");
                    continue;
                }
            };
            match medulla_server_router_arms_request_boundary::dispatch::router::sdlc::recover_deliveries_at_boot(
                state, &graph, &context,
            )
            .await
            {
                Ok(count) => changed += count,
                Err(error) => {
                    tracing::warn!(%graph, %originator, %error, "delivery recovery refused for the sender");
                }
            }
        }
    }
    changed
}

/// How often a held engine looks whether it was released.
const RELEASE_POLL: std::time::Duration = std::time::Duration::from_secs(1);

/// The pass starts assignments, so on a held engine it waits for the release
/// (MEDULLA-DURABLE-KERNEL-R862.20).
async fn wait_for_release(state: &Arc<RwLock<ServerState>>) {
    let hold = state.read().await.hold.clone();
    while !hold.allows(EngineWork::DeliveryRecovery) {
        tokio::time::sleep(RELEASE_POLL).await;
    }
}

/// Spawn the one boot pass as a background task, so it never holds the listeners up.
pub fn spawn(state: Arc<RwLock<ServerState>>) {
    tokio::spawn(medulla_server_api::request_scope::engine_work(
        "delivery recovery",
        async move {
            wait_for_release(&state).await;
            let started = std::time::Instant::now();
            let changed = run_once(&state).await;
            tracing::info!(
                changed,
                "post-bind maintenance: delivery recovery finished in {:.3}s (R019.13)",
                started.elapsed().as_secs_f64()
            );
        },
    ));
}

#[cfg(all(test, feature = "jobs"))]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[tokio::test(start_paused = true)]
    async fn the_boot_pass_waits_for_the_release_of_a_held_engine() {
        use medulla_direct_state::hold::{hold_restored, EngineHold, Release};
        let dir = tempfile::tempdir().unwrap();
        hold_restored(dir.path(), "restored", 1, 1).unwrap();
        let hold = EngineHold::open(dir.path());
        let mut server = crate::seams_install::new_state_for_test(
            "delivery-recovery-test",
            ServerState::test_isolation("delivery-recovery-test"),
        );
        server.hold = hold.clone();
        let state = Arc::new(RwLock::new(server));

        let held = tokio::time::timeout(RELEASE_POLL * 20, wait_for_release(&state)).await;
        assert!(held.is_err(), "a held engine starts no delivery");
        hold.release(Release {
            at_ms: 2,
            by: "person".into(),
            request: "request".into(),
            drop_before_ms: None,
        })
        .unwrap();
        let released = tokio::time::timeout(RELEASE_POLL * 2, wait_for_release(&state)).await;
        assert!(released.is_ok());
    }

    // spec: MEDULLA-IDENTITY-R760
    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn the_delivery_recovery_acts_as_the_records_sender_and_never_as_a_service_actor() {
        // The delivery record's mandate names the sender: the captured record holds it
        // as the originator with exactly the row's scope set, and the mint gives the
        // sender its own context — principal and agent id the sender, the recovery
        // runner as the acting host, the runner-then-sender delegation chain.
        let sender = "agent:delivery-sender";
        let authority = medulla_jobs::actor_authority::actor_authority(
            sender,
            "tenant-delivery",
            medulla_jobs::actor_authority::DELIVERY_RECOVERY_SCOPES,
        )
        .expect("the delivery row captures");
        assert_eq!(
            authority.scopes,
            vec!["lane:read".to_string(), "node:write".to_string()],
            "the record holds the sorted row set"
        );
        let context =
            originator_context(sender, "tenant-delivery").expect("the sender's context mints");
        assert_eq!(context.principal(), sender);
        assert_eq!(context.agent_id(), sender);
        assert_eq!(context.tenant(), "tenant-delivery");
        assert_eq!(context.claims().scopes, authority.scopes);
        assert_eq!(
            context.claims().delegation,
            vec![DELIVERY_RECOVERY_ACTOR.to_string(), sender.to_string()]
        );
        assert_eq!(
            context.acting_host().map(|host| host.principal.as_str()),
            Some(DELIVERY_RECOVERY_ACTOR)
        );
        // A record that names no sender names no originator: the mint answers the
        // typed refusal, and the pass leaves the record alone instead of minting
        // anyone.
        let refusal = originator_context("", "tenant-delivery").unwrap_err();
        assert!(
            refusal.contains("DELIVERY_RECOVERY_NO_ORIGINATOR"),
            "{refusal}"
        );
        assert!(originator_context("   ", "tenant-delivery").is_err());
    }
}
