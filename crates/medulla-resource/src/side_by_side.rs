//! One piece of work shared by several threads, within one bound for the whole process.

use std::sync::atomic::{AtomicUsize, Ordering};

/// How many threads help with a piece of work now, in the whole process.
static HELPERS: AtomicUsize = AtomicUsize::new(0);

/// Threads that help with a piece of work, given back when it is dropped. All work of the process
/// together has one fewer than the engine has cores; work that gets none is done on the thread
/// that asked for it.
pub struct Helpers(usize);

impl Helpers {
    /// Take up to `wanted` of them.
    pub fn take(wanted: usize) -> Self {
        let cores = crate::detect_capacity().reserved_cpus();
        let most = cores.saturating_sub(1);
        let mut taken = 0;
        let more = |held: usize| {
            taken = wanted.min(most.saturating_sub(held));
            Some(held + taken)
        };
        let _ = HELPERS.try_update(Ordering::Relaxed, Ordering::Relaxed, more);
        Self(taken)
    }

    /// How many were free.
    pub fn count(&self) -> usize {
        self.0
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        HELPERS.fetch_sub(self.0, Ordering::Relaxed);
    }
}

/// `work` over all of `items` in their order, on this thread and on the [`Helpers`] that are free.
/// A panic of `work` goes on in the thread that asked.
pub fn side_by_side<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let helpers = Helpers::take(items.len().saturating_sub(1));
    if helpers.count() == 0 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let take_all = || {
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(at) else {
                return done;
            };
            done.push((at, work(item)));
        }
    };
    let mut done = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..helpers.count())
            .map(|_| scope.spawn(take_all))
            .collect();
        let mut done = take_all();
        for thread in threads {
            match thread.join() {
                Ok(more) => done.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    });
    done.sort_unstable_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R106.34
    #[test]
    fn the_results_stand_in_the_order_of_the_items() {
        let items: Vec<usize> = (0..1_000).collect();
        let doubled = side_by_side(&items, |item| item * 2);
        assert_eq!(doubled, items.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert!(side_by_side(&[] as &[usize], |item| *item).is_empty());
    }

    // spec: MEDULLA-TYPED-PACKS-R106.34
    #[test]
    fn a_panic_reaches_the_thread_that_asked() {
        let items: Vec<usize> = (0..100).collect();
        let asked = std::panic::catch_unwind(|| {
            side_by_side(&items, |item| assert_ne!(*item, 50));
        });
        assert!(asked.is_err());
    }
}
