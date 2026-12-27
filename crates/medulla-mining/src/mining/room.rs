//! The memory and the steps one mining call may take (MEDULLA-FEDERATED-QUERY-R770.1).
//!
//! What a call holds grows faster than what it sends: every pair of its rows, every subset of its
//! items, a number in the request. A kernel whose need follows from its input is admitted before
//! it starts ([`Room::admit`]). A search whose need shows on the way counts what it keeps and
//! stops when the room is used up ([`Room::within`]). Neither gives a part of an answer.

use std::cell::Cell;

use super::{anomaly, classify, cluster, forecast, reduce, text};

/// What one call may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// Bytes held at one time.
    pub bytes: u64,
    /// Steps taken.
    pub steps: u64,
}

/// What a kernel needs for its input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Needs {
    /// Bytes held at one time.
    pub bytes: f64,
    /// Steps taken.
    pub steps: f64,
}

/// The bytes of one number.
const NUMBER: f64 = 8.0;
/// The bytes a kept list takes beside its items.
const LIST: usize = 64;
/// The bytes of an item in an answer, where it is a text.
const ITEM: usize = 48;

thread_local! {
    /// The room left on this thread, while a search runs in [`Room::within`].
    static LEFT: Cell<Option<Room>> = const { Cell::new(None) };
}

/// Puts the room of an outer call back.
struct Outer(Option<Room>);

impl Drop for Outer {
    fn drop(&mut self) {
        LEFT.with(|left| left.set(self.0));
    }
}

fn take(bytes: u64, steps: u64) {
    LEFT.with(|left| {
        if let Some(room) = left.get() {
            left.set(Some(Room {
                bytes: room.bytes.saturating_sub(bytes),
                steps: room.steps.saturating_sub(steps),
            }));
        }
    });
}

/// Count a kept list of `items`; `false` when the room is used up.
pub(super) fn keep(items: usize) -> bool {
    take(list(items), 1);
    !used_up()
}

/// Give back `count` lists of `items` each.
pub(super) fn give_back(count: usize, items: usize) {
    let bytes = list(items).saturating_mul(count as u64);
    LEFT.with(|left| {
        if let Some(room) = left.get().filter(|room| room.bytes > 0) {
            left.set(Some(Room {
                bytes: room.bytes.saturating_add(bytes),
                ..room
            }));
        }
    });
}

/// Count `steps`; `false` when the room is used up.
pub(super) fn work(steps: usize) -> bool {
    take(0, steps as u64);
    !used_up()
}

/// Whether the room of this thread is used up. A thread without a room is never.
pub(super) fn used_up() -> bool {
    LEFT.with(|left| {
        left.get()
            .is_some_and(|room| room.bytes == 0 || room.steps == 0)
    })
}

fn list(items: usize) -> u64 {
    (items.saturating_mul(ITEM).saturating_add(LIST)) as u64
}

impl Room {
    fn refuse(&self, bytes: bool) -> String {
        let (most, unit, setting) = match bytes {
            true => (self.bytes, "bytes", "mining.memory_bytes"),
            false => (self.steps, "steps", "mining.steps"),
        };
        format!(
            "ALGORITHM_LIMIT_EXCEEDED: the call needs more than {most} {unit} ({setting}); send \
             fewer rows, a higher support or a smaller number"
        )
    }

    /// Refuse a kernel that needs more than this room.
    pub fn admit(&self, needs: Needs) -> Result<(), String> {
        // `<=` is false for a need that is not a number.
        let fits = |need: f64, most: u64| need <= most as f64;
        match (fits(needs.bytes, self.bytes), fits(needs.steps, self.steps)) {
            (true, true) => Ok(()),
            (bytes, _) => Err(self.refuse(!bytes)),
        }
    }

    /// Run `search` in this room. A search that used it up is refused.
    pub fn within<T>(self, search: impl FnOnce() -> T) -> Result<T, String> {
        let _outer = Outer(LEFT.with(|left| left.replace(Some(self))));
        let found = search();
        let left = LEFT.with(Cell::get).unwrap_or(self);
        match used_up() {
            true => Err(self.refuse(left.bytes == 0)),
            false => Ok(found),
        }
    }
}

fn shape(rows: &[Vec<f64>]) -> (f64, f64) {
    (rows.len() as f64, rows.first().map_or(0, Vec::len) as f64)
}

/// What `count` rounds over `size` rows and edges need.
pub fn rounds(count: usize, size: usize) -> Needs {
    Needs {
        bytes: 0.0,
        steps: count as f64 * size as f64,
    }
}

/// What clustering `rows` needs.
pub fn cluster_needs(rows: &[Vec<f64>], algorithm: cluster::Algorithm) -> Needs {
    let (n, d) = shape(rows);
    let pairs = n * n;
    match algorithm {
        cluster::Algorithm::Dbscan { .. } => Needs {
            // Every point may put its whole neighborhood into the queue.
            bytes: pairs * NUMBER,
            steps: pairs * d,
        },
        cluster::Algorithm::Hierarchical { .. } => Needs {
            bytes: pairs * NUMBER,
            steps: pairs * d + pairs * n / 6.0,
        },
        cluster::Algorithm::Gmm { k, max_iter, .. } => {
            let k = (k as f64).min(n);
            Needs {
                bytes: (n * k + 2.0 * k * d) * NUMBER,
                steps: n * k * d * (max_iter as f64 + 1.0),
            }
        }
        cluster::Algorithm::KMedoids { k, max_iter } => {
            let k = (k as f64).min(n);
            Needs {
                bytes: pairs * NUMBER,
                steps: pairs * d + pairs * k + pairs * k * (max_iter as f64).min(n),
            }
        }
    }
}

/// What scoring `rows` for anomalies needs.
pub fn anomaly_needs(rows: &[Vec<f64>], algorithm: anomaly::Algorithm) -> Needs {
    let (n, d) = shape(rows);
    let pairs = Needs {
        bytes: n * n * NUMBER,
        steps: n * n * (d + n.max(2.0).log2()),
    };
    match algorithm {
        anomaly::Algorithm::ZScoreMad => Needs {
            bytes: n * NUMBER,
            steps: n * d,
        },
        anomaly::Algorithm::IsolationForest {
            n_trees,
            sample_size,
            ..
        } => {
            let trees = n_trees as f64;
            let sample = (sample_size as f64).min(n);
            Needs {
                bytes: trees * sample * 2.0 * 6.0 * NUMBER,
                steps: trees * n * sample.max(2.0).log2(),
            }
        }
        anomaly::Algorithm::Lof { .. } | anomaly::Algorithm::OneClassSvm { .. } => pairs,
        anomaly::Algorithm::MatrixProfileDiscord { .. } => Needs {
            bytes: 8.0 * n * NUMBER,
            steps: n * n,
        },
    }
}

/// What fitting a classifier over `rows` of `classes` needs.
pub fn classify_needs(rows: &[Vec<f64>], classes: usize, algorithm: classify::Algorithm) -> Needs {
    let (n, d) = shape(rows);
    let c = classes as f64;
    let epochs = match algorithm {
        classify::Algorithm::Logistic { epochs, .. }
        | classify::Algorithm::LinearSvc { epochs, .. } => epochs as f64,
        _ => 1.0,
    };
    Needs {
        bytes: (n * d + 2.0 * c * (d + 1.0)) * NUMBER,
        steps: n * d * c * epochs,
    }
}

/// What reducing `rows` to `components` columns needs.
pub fn reduce_needs(rows: &[Vec<f64>], components: usize, algorithm: reduce::Algorithm) -> Needs {
    let (n, d) = shape(rows);
    let k = components as f64;
    let square = |side: f64| side * side * NUMBER;
    match algorithm {
        reduce::Algorithm::TruncatedSvd | reduce::Algorithm::Lda => Needs {
            bytes: 4.0 * square(d) + n * k.min(d) * NUMBER,
            steps: n * d * d + 10.0 * d * d * d,
        },
        reduce::Algorithm::Umap { epochs, .. } | reduce::Algorithm::Tsne { epochs, .. } => Needs {
            bytes: 4.0 * square(n) + 3.0 * n * k * NUMBER,
            steps: n * n * (d + k * epochs as f64),
        },
    }
}

/// What forecasting `horizon` points after `n` values needs.
pub fn forecast_needs(n: usize, algorithm: forecast::Algorithm, horizon: usize) -> Needs {
    let (n, h) = (n as f64, horizon as f64);
    // The orders of the model, the longest season and the number of differences.
    let (orders, period, differences) = match algorithm {
        forecast::Algorithm::Arima { p, d, q } => (p as f64 + q as f64 + 1.0, 0.0, d as f64),
        forecast::Algorithm::HoltWinters { period, .. } | forecast::Algorithm::Stl { period } => {
            (1.0, period as f64, 0.0)
        }
    };
    Needs {
        bytes: (8.0 * h + (differences + 8.0) * n + period + (n + 3.0 * orders) * orders) * NUMBER,
        steps: h * (orders + differences)
            + n * (period.min(n) + differences + orders * orders)
            + orders * orders * orders,
    }
}

/// What mining `docs` needs.
pub fn text_needs(docs: &[Vec<String>], algorithm: text::Algorithm) -> Needs {
    let words: f64 = docs.iter().map(|doc| doc.len() as f64).sum();
    let n = docs.len() as f64;
    let vocabulary = || {
        let terms: std::collections::HashSet<&String> = docs.iter().flatten().collect();
        terms.len() as f64
    };
    match algorithm {
        text::Algorithm::Tfidf => Needs {
            bytes: words * LIST as f64,
            steps: words,
        },
        text::Algorithm::Lda { k, iterations, .. } => {
            let (k, v) = (k as f64, vocabulary());
            Needs {
                bytes: (words + 3.0 * k * (n + v + 1.0)) * NUMBER,
                steps: words * k * (iterations as f64 + 1.0),
            }
        }
        text::Algorithm::Nmf { k, iterations, .. } => {
            let (k, v) = (k as f64, vocabulary());
            Needs {
                bytes: (n * v + 3.0 * k * (n + v) + k * k) * NUMBER,
                steps: n * v * k * (iterations as f64 + 1.0),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{association, sequence, subgraph};
    use super::*;

    const ROOM: Room = Room {
        bytes: 1 << 20,
        steps: 1_000_000,
    };

    /// Run `search` on the stack of a small thread.
    fn on_a_small_stack<T: Send + 'static>(search: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(search)
            .unwrap()
            .join()
            .unwrap()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R770.1
    #[test]
    fn a_short_request_can_not_ask_for_every_subset() {
        // One row of 200 items has two to the power of 200 subsets, all with full support.
        let row: Vec<String> = (0..200).map(|n| n.to_string()).collect();
        for algorithm in [
            association::Algorithm::Apriori,
            association::Algorithm::FpGrowth,
            association::Algorithm::Eclat,
        ] {
            let refused = ROOM.within(|| {
                association::mine_labeled(std::slice::from_ref(&row), 0.5, 0.5, algorithm)
            });
            let refused = refused.unwrap_err();
            assert!(refused.contains("ALGORITHM_LIMIT_EXCEEDED"), "{refused}");
        }
        for algorithm in [sequence::Algorithm::PrefixSpan, sequence::Algorithm::Gsp] {
            let refused = ROOM
                .within(|| sequence::mine_labeled(std::slice::from_ref(&row), 0.5, algorithm))
                .unwrap_err();
            assert!(refused.contains("(mining."), "{refused}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R770.1
    #[test]
    fn a_long_pattern_is_found_on_a_small_stack() {
        // The pattern grows by one item a level, 3,000 levels deep.
        let same = vec![vec!["a".to_owned(); 3_000]];
        let found = on_a_small_stack(move || {
            sequence::mine_labeled(&same, 1.0, sequence::Algorithm::PrefixSpan)
        });
        assert_eq!(found.len(), 3_000);
        let row: Vec<u32> = (0..3_000).collect();
        let small = Room {
            bytes: 1 << 26,
            steps: u64::MAX,
        };
        for algorithm in [
            association::Algorithm::Eclat,
            association::Algorithm::FpGrowth,
        ] {
            let row = row.clone();
            let refused = on_a_small_stack(move || {
                small.within(|| association::mine(std::slice::from_ref(&row), 1.0, 1.0, algorithm))
            });
            assert!(refused.is_err());
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R770.1
    #[test]
    fn a_large_pattern_of_a_graph_is_refused_and_a_small_one_found() {
        let star = |leaves: usize| {
            let edges: Vec<_> = (1..=leaves)
                .map(|leaf| (0, leaf, "to".to_owned()))
                .collect();
            subgraph::HostGraph::build(vec!["n".to_owned(); leaves + 1], &edges)
        };
        let found = ROOM
            .within(|| subgraph::mine_gspan(&star(5), 0.1, 2))
            .unwrap();
        assert_eq!(found, subgraph::mine_gspan(&star(5), 0.1, 2));
        assert!(!found.is_empty());
        // Ten edges of a star with 60 leaves lie in it in more ways than can be counted.
        assert!(ROOM
            .within(|| subgraph::mine_gspan(&star(60), 0.0, 10))
            .is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R770.1
    #[test]
    fn a_number_in_a_request_is_admitted_before_it_is_held() {
        let rows = vec![vec![1.0, 2.0]; 20];
        let docs = vec![vec!["a".to_owned(), "b".to_owned()]];
        let huge = usize::MAX;
        let needs = [
            forecast_needs(10, forecast::Algorithm::Stl { period: 2 }, huge),
            forecast_needs(
                10,
                forecast::Algorithm::Arima {
                    p: 1,
                    d: 0,
                    q: huge,
                },
                1,
            ),
            forecast_needs(
                10,
                forecast::Algorithm::Arima {
                    p: huge,
                    d: huge,
                    q: huge,
                },
                1,
            ),
            anomaly_needs(
                &rows,
                anomaly::Algorithm::IsolationForest {
                    n_trees: huge,
                    sample_size: 8,
                    seed: 1,
                },
            ),
            cluster_needs(
                &rows,
                cluster::Algorithm::Gmm {
                    k: 2,
                    max_iter: huge,
                    seed: 1,
                },
            ),
            text_needs(
                &docs,
                text::Algorithm::Nmf {
                    k: huge,
                    iterations: 1,
                    seed: 1,
                },
            ),
            classify_needs(
                &rows,
                2,
                classify::Algorithm::Logistic {
                    lr: 0.1,
                    epochs: huge,
                    l2: 0.0,
                },
            ),
        ];
        for needs in needs {
            assert!(ROOM.admit(needs).is_err(), "{needs:?}");
        }
        let small = anomaly::Algorithm::Lof { k: 3 };
        assert_eq!(ROOM.admit(anomaly_needs(&rows, small)), Ok(()));
        let many = vec![vec![1.0]; 1_000];
        assert!(ROOM.admit(anomaly_needs(&many, small)).is_err());
    }
}
