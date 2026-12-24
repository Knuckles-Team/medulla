//! The lists of the policy door (MEDULLA-FEDERATED-QUERY-R706.13).

use super::*;

/// The methods that refuse when a policy binds the caller, one a line.
const REFUSED: &str = include_str!("refused_methods.txt");

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn every_method_has_one_entry() {
    let refused: Vec<&str> = REFUSED.lines().collect();
    assert!(refused.is_sorted(), "refused_methods.txt is sorted");
    let mut wrong = Vec::new();
    for name in Method::variant_names() {
        let computes = !READS_A_SERIES.contains(name)
            && medulla_capabilities::method_descriptors()
                .find(|method| method.id.as_str() == *name)
                .is_some_and(|method| COMPUTATIONS.contains(&method.policy.authz_action));
        let entries = [
            GOVERNED.contains(name),
            PLAIN_WRITES.contains(name),
            WITHOUT_ROWS.contains(name),
            computes,
            refused.contains(name),
        ];
        if entries.iter().filter(|entry| **entry).count() != 1 {
            wrong.push(*name);
        }
    }
    assert!(
        wrong.is_empty(),
        "a method belongs in exactly one list of the policy door; it is refused under a policy \
         until it is shown that it keeps the policies: {wrong:?}"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn the_graphs_a_method_names_are_found_at_any_depth() {
    ANY_POLICY.store(true, std::sync::atomic::Ordering::Release);
    let method = Method::BeginTxn {
        graph: Some("other".to_string()),
        isolation: None,
    };
    assert!(named_graphs(&method).contains("other"));
    let batches = vec![("third", serde_bytes::ByteBuf::from(vec![0x90]))];
    let method = Method::MultiGraphBatchUpdate {
        batches_msgpack: rmp_serde::to_vec_named(&batches).unwrap(),
    };
    assert!(named_graphs(&method).contains("third"));
}
