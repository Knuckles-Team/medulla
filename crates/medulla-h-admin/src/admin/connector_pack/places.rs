//! The places of the imports that run side by side (MEDULLA-TYPED-PACKS-R041.9).
//!
//! A tenant has a share of the places. The others are lent: while no other tenant waits, one that
//! has more to import takes them too, all but one, so a tenant that arrives finds a place. As soon
//! as another tenant waits, each place that becomes free goes to the tenants below their share
//! first, and among those to the one that holds the fewest.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use medulla_kernel::lock_recovery::LockRecovery;
use tokio::sync::oneshot;

/// The places of one process.
pub(super) struct Places {
    share: usize,
    state: Mutex<State>,
}

struct State {
    free: usize,
    tenants: HashMap<String, Tenant>,
    /// Counts the arrivals, so that of two equal tenants the one that waits longer comes first.
    arrivals: u64,
}

#[derive(Default)]
struct Tenant {
    held: usize,
    waiting: VecDeque<(u64, oneshot::Sender<Place>)>,
}

/// One place. Dropping it gives it back.
pub(super) struct Place {
    places: Arc<Places>,
    tenant: String,
}

impl Drop for Place {
    fn drop(&mut self) {
        let freed = {
            let mut state = self.places.state.lock_or_panic("import places");
            state.free += 1;
            if let Some(tenant) = state.tenants.get_mut(&self.tenant) {
                tenant.held = tenant.held.saturating_sub(1);
            }
            Places::hand_out(&self.places, &mut state)
        };
        give(freed);
    }
}

type Given = (oneshot::Sender<Place>, Place);

/// Hand the places to those who wait for them. One whose request is gone gives its place back, so
/// this must not run under the lock.
fn give(places: Vec<Given>) {
    for (waiting, place) in places {
        drop(waiting.send(place));
    }
}

impl Places {
    /// `total` places, of which each tenant has a share of `share`.
    pub(super) fn new(total: usize, share: usize) -> Arc<Self> {
        let total = total.max(2);
        Arc::new(Self {
            // Below the total, so a tenant alone never holds every place.
            share: share.clamp(1, total - 1),
            state: Mutex::new(State {
                free: total,
                tenants: HashMap::new(),
                arrivals: 0,
            }),
        })
    }

    /// Take a place for an import of `tenant`, or wait for one.
    pub(super) async fn take(self: &Arc<Self>, tenant: &str) -> Result<Place, String> {
        let (waiting, given) = oneshot::channel();
        let places = {
            let mut state = self.state.lock_or_panic("import places");
            state.arrivals += 1;
            let arrival = state.arrivals;
            let own = state.tenants.entry(tenant.to_string()).or_default();
            own.waiting.push_back((arrival, waiting));
            Self::hand_out(self, &mut state)
        };
        give(places);
        given
            .await
            .map_err(|_| "ENGINE_UNAVAILABLE: the import places are gone".to_string())
    }

    /// The places that can be handed out now, with those who get them.
    fn hand_out(places: &Arc<Self>, state: &mut State) -> Vec<Given> {
        let mut given = Vec::new();
        while state.free > 0 {
            for tenant in state.tenants.values_mut() {
                tenant.waiting.retain(|(_, waiting)| !waiting.is_closed());
            }
            state
                .tenants
                .retain(|_, tenant| tenant.held > 0 || !tenant.waiting.is_empty());
            let next = state
                .tenants
                .iter()
                .filter_map(|(name, tenant)| {
                    let (arrival, _) = tenant.waiting.front()?;
                    Some((tenant.held, *arrival, name))
                })
                .min();
            let Some((held, _, name)) = next else {
                break;
            };
            // The last place is never lent.
            if held >= places.share && state.free < 2 {
                break;
            }
            let name = name.clone();
            let Some(tenant) = state.tenants.get_mut(&name) else {
                break;
            };
            let Some((_, waiting)) = tenant.waiting.pop_front() else {
                break;
            };
            tenant.held += 1;
            state.free -= 1;
            let place = Place {
                places: Arc::clone(places),
                tenant: name,
            };
            given.push((waiting, place));
        }
        given
    }

    /// How many more imports of `tenant` would start now.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn free_for(&self, tenant: &str) -> usize {
        let state = self.state.lock_or_panic("import places");
        let held = state.tenants.get(tenant).map_or(0, |tenant| tenant.held);
        let own = self.share.saturating_sub(held).min(state.free);
        own.max(state.free.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    type Taking = Pin<Box<dyn Future<Output = Result<Place, String>>>>;

    fn taking(places: &Arc<Places>, tenant: &'static str) -> Taking {
        let places = Arc::clone(places);
        let mut taking: Taking = Box::pin(async move { places.take(tenant).await });
        // The request takes its turn in the queue when it is first asked.
        if let Poll::Ready(place) = poll(&mut taking) {
            return Box::pin(std::future::ready(place));
        }
        taking
    }

    fn poll(taking: &mut Taking) -> Poll<Result<Place, String>> {
        taking
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
    }

    /// The place, when it was given.
    fn got(taking: &mut Taking) -> Option<Place> {
        match poll(taking) {
            Poll::Ready(place) => Some(place.unwrap()),
            Poll::Pending => None,
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R041.9
    #[test]
    fn a_lone_tenant_fills_the_places_and_leaves_one() {
        let places = Places::new(8, 2);
        let mut many: Vec<_> = (0..12).map(|_| taking(&places, "many")).collect();
        let held: Vec<_> = many.iter_mut().filter_map(got).collect();
        assert_eq!(held.len(), 7);
        assert_eq!(places.free_for("many"), 0);
        // One that arrives does not wait for an import of the other.
        assert_eq!(places.free_for("few"), 1);
        assert!(got(&mut taking(&places, "few")).is_some());
        // Its place is free again and still not lent.
        assert_eq!(many.iter_mut().skip(7).filter_map(got).count(), 0);
        drop(held);
    }

    // spec: MEDULLA-TYPED-PACKS-R041.9
    #[test]
    fn a_share_of_every_place_still_leaves_one() {
        for total in [1, 2, 5] {
            let places = Places::new(total, total);
            let mut many: Vec<_> = (0..8).map(|_| taking(&places, "many")).collect();
            let held: Vec<_> = many.iter_mut().filter_map(got).collect();
            assert_eq!(held.len(), total.max(2) - 1);
            assert!(got(&mut taking(&places, "few")).is_some());
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R041.9
    #[test]
    fn a_tenant_that_waits_gets_each_place_until_it_has_its_share() {
        let places = Places::new(6, 3);
        let mut many: Vec<_> = (0..20).map(|_| taking(&places, "many")).collect();
        let mut held: Vec<_> = many.iter_mut().filter_map(got).collect();
        assert_eq!(held.len(), 5);
        let mut few: Vec<_> = (0..4).map(|_| taking(&places, "few")).collect();
        let mut own: Vec<_> = few.iter_mut().take(1).filter_map(got).collect();
        assert_eq!(own.len(), 1, "the place that is not lent");
        for more in 1..3 {
            drop(held.pop());
            own.extend(few.iter_mut().skip(more).filter_map(got));
            assert_eq!(own.len(), more + 1);
        }
        // Both hold three of six: the share. Whoever gives a place back takes the next one.
        assert_eq!((held.len(), own.len()), (3, 3));
        drop(own.pop());
        assert!(got(&mut few[3]).is_some_and(|place| place.tenant == "few"));
    }

    // spec: MEDULLA-TYPED-PACKS-R041.9
    #[test]
    fn a_request_that_is_given_up_gives_its_place_on() {
        let places = Places::new(2, 1);
        let mut first = got(&mut taking(&places, "a"));
        let second = got(&mut taking(&places, "b"));
        let given_up = taking(&places, "c");
        let mut third = taking(&places, "d");
        drop(given_up);
        drop(first.take());
        assert!(got(&mut third).is_some());
        // One that was given its place and never looked.
        let unread = taking(&places, "e");
        drop(second);
        drop(unread);
        assert_eq!(places.free_for("f"), 1);
        assert_eq!(places.state.lock().unwrap().free, 2);
    }
}
