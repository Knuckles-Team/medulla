use super::*;
use medulla_work_store::redb_store::work_item::lease_holder::{refuse_foreign_lease, LEASE_HOLDER};

/// The worker name, the epoch and the fence of the item are words everybody who reads it can say.
// spec: MEDULLA-IDENTITY-R760.41
#[test]
fn a_lane_serves_who_holds_the_lease_of_its_work_item_only() {
    let fixture = NativeLaneFixture::new(policy());
    let item = fixture.reserve.work_item_id.clone();
    fixture
        .with_write("lane-lease-holder", |write| {
            let graph = write.graph(TEST_GRAPH)?;
            let mut nodes = graph.open_scoped_table(NODES)?;
            let mut row: serde_json::Value = {
                let stored = nodes.get((TEST_GRAPH, item.as_str()))?.expect("the item");
                rmp_serde::from_slice(stored.value()).unwrap()
            };
            row[LEASE_HOLDER] = "ada".into();
            let row = rmp_serde::to_vec_named(&row).unwrap();
            nodes.insert((TEST_GRAPH, item.as_str()), row.as_slice())?;
            Ok(())
        })
        .expect("the claim of ada");
    let commit = |caller: &str, method: Method| {
        commit_development_lane(
            &fixture.shard,
            TEST_GRAPH,
            &method,
            TEST_NOW,
            DurableCrypto::none(),
            &|method, items| {
                refuse_foreign_lease(
                    TEST_GRAPH,
                    method,
                    Some(caller),
                    items,
                    DurableCrypto::none(),
                )
            },
        )
    };
    let reserve = || fixture.reserve_method("reserve:holder");
    let refused = commit("bea", reserve()).expect_err("bea holds no lease");
    assert!(refused.starts_with("LEASE_HELD_BY_ANOTHER"), "{refused}");
    let accepted: DevelopmentLaneResult = fixture.decode(&commit("ada", reserve()).unwrap());
    assert!(accepted.hold.is_some());
    // The answer of a repeated act holds the lane, so it is refused as well.
    let replayed = commit("bea", reserve()).expect_err("the replay is the holder's");
    assert!(replayed.starts_with("LEASE_HELD_BY_ANOTHER"), "{replayed}");
}
