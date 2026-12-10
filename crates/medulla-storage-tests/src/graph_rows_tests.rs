use medulla_storage::owner::graph_rows::*;
use medulla_storage::owner::graph_shard as shard;
use medulla_storage::owner::row_key::OwnerRowScope;
use medulla_storage::owner::row_key::OwnerRowScopeStart;
use medulla_storage::physical::manifest::TableScope;
use redb::{TableDefinition, TableHandle};

struct Names(Vec<String>);

impl GraphTableVisitor for Names {
    fn visit<K, V>(&mut self, definition: TableDefinition<'static, K, V>) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: OwnerRowScope + OwnerRowScopeStart<'k>,
        V: redb::Value + 'static,
    {
        self.0.push(definition.name().to_string());
        Ok(())
    }
}

#[test]
fn visits_exactly_the_registry_serving_tables() {
    let mut visited = Names(Vec::new());
    visit_graph_scoped_tables(&mut visited).unwrap();
    let mut expected: Vec<String> = medulla_storage::owner::registry::owner_table_names(
        medulla_storage::OwnerLayout::GraphShard,
    )
    .iter()
    .filter(|name| shard::scope(name) == Some(TableScope::Serving))
    .map(|name| name.to_string())
    .collect();
    visited.0.sort();
    expected.sort();
    assert_eq!(visited.0, expected);
}
