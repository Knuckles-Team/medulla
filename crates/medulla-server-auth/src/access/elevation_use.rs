//! One entry in the audit log for each use of an elevation (MEDULLA-IDENTITY-R779.3).

use medulla_isolation::isolation::{AccessLevel, AccessQuery};

/// What an elevation allowed: its id, the graph and the access.
type ElevationUse = (String, String, AccessLevel);

tokio::task_local! {
    /// The uses of an elevation the request now served has recorded.
    static ELEVATION_USES: std::cell::RefCell<Vec<ElevationUse>>;
}

/// Serve `request`, which records each use of an elevation once: the door of the graph right
/// records it, and what asks the same again later in the request does not.
pub async fn one_entry_for_each_use<F: std::future::Future>(request: F) -> F::Output {
    ELEVATION_USES.scope(Default::default(), request).await
}

/// Whether this request has not recorded the use yet. The write right covers the read. Outside a
/// request, and in a task of its own, every use is recorded.
pub(super) fn first_use(elevation_id: &str, query: &AccessQuery<'_>) -> bool {
    ELEVATION_USES
        .try_with(|uses| {
            let mut uses = uses.borrow_mut();
            let recorded = uses.iter().any(|(id, graph, access)| {
                id == elevation_id
                    && graph == query.graph_name
                    && (*access == query.access || *access == AccessLevel::Write)
            });
            if !recorded {
                let graph = query.graph_name.to_string();
                uses.push((elevation_id.to_string(), graph, query.access));
            }
            !recorded
        })
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R779.3
    #[tokio::test]
    async fn a_request_records_each_use_of_an_elevation_once() {
        let first = |graph_name: &str, access| {
            let query = AccessQuery {
                agent_id: "alice",
                graph_name,
                graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
                graph_owner: None,
                access,
                now_ms: 0,
            };
            first_use("elevation", &query)
        };
        let request = async {
            assert!(first("one", AccessLevel::Read));
            assert!(!first("one", AccessLevel::Read));
            assert!(first("one", AccessLevel::Write));
            assert!(!first("one", AccessLevel::Read));
            assert!(first("two", AccessLevel::Read));
        };
        one_entry_for_each_use(request).await;
        one_entry_for_each_use(async { assert!(first("one", AccessLevel::Read)) }).await;
        // Outside a request every use is recorded.
        assert!(first("one", AccessLevel::Read) && first("one", AccessLevel::Read));
    }
}
