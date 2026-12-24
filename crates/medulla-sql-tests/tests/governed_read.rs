//! A read under query policies answers what a graph without the held back values answers, however
//! the statement is spelled (MEDULLA-FEDERATED-QUERY-R706.13).
#![cfg(feature = "sql")]

use std::collections::HashMap;
use std::sync::Arc;

use medulla_graph_core::graph::GraphView;
use medulla_sql::sql::{exec_governed_read, exec_sql_typed_with_tables, CancellationToken};
use medulla_sql_lang::sql::governed_read::{governed_read, ColumnMask, ReadRules};
use medulla_sql_lang::sql::typed_result::TypedQueryResult;
use medulla_table_store::tables::TableStore;
use serde_json::{json, Value};

const FILTER: &str = "region = 'eu'";

/// Four rows, two of them in the region that may be read; `held` drops the others and masks the
/// secret column before anything is asked.
fn graph(held: bool) -> GraphView {
    let mut rows: HashMap<String, Arc<Vec<u8>>> = HashMap::new();
    for (id, region) in [("a", "eu"), ("b", "eu"), ("c", "us"), ("d", "us")] {
        if held && region != "eu" {
            continue;
        }
        let secret = if held {
            "[REDACTED]".to_owned()
        } else {
            format!("raw-{id}")
        };
        let row = json!({
            "region": region, "secret": secret, "note": format!("n{id}"), "x": 1,
            "Mixed Case": format!("m{id}"),
        });
        rows.insert(
            id.to_owned(),
            Arc::new(rmp_serde::to_vec_named(&row).unwrap()),
        );
    }
    GraphView {
        node_properties: rows,
        ..Default::default()
    }
}

/// What `sql` answers under the policies.
fn governed(view: &GraphView, store: &TableStore, sql: &str) -> Result<TypedQueryResult, String> {
    let mask = |column: &str| (column == "secret").then_some(ColumnMask::Redact);
    let rules = ReadRules {
        mask: &mask,
        row_filters: vec![FILTER],
    };
    let read = governed_read(sql, &rules).map_err(str::to_owned)?;
    exec_governed_read(view, store, &read, &CancellationToken::new())
}

fn told(answer: &TypedQueryResult) -> (Vec<String>, Vec<Vec<Value>>) {
    let columns = answer.columns.iter().map(|column| column.name.clone());
    let mut rows = answer.rows.clone();
    rows.sort_by_key(|row| format!("{row:?}"));
    (columns.collect(), rows)
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_governed_read_keeps_the_policies_in_every_spelling() {
    let (view, (store, _dir)) = (graph(false), TableStore::open_temp().unwrap());
    for sql in [
        "SELECT secret, id FROM nodes",
        "SELECT SECRET, \"id\" FROM NODES",
        "SELECT \"secret\" FROM public.\"nodes\" WHERE x = 1",
        "SELECT \"Mixed Case\", secret FROM nodes ORDER BY note DESC LIMIT 5",
    ] {
        let (_, rows) = told(&governed(&view, &store, sql).expect(sql));
        assert_eq!(rows.len(), 2, "{sql}");
        for row in &rows {
            assert!(row.contains(&json!("[REDACTED]")), "{sql}: {row:?}");
        }
    }
    for space in ['\u{a0}', '\u{2003}', '\u{3000}'] {
        for sql in [
            format!("SELECT secret{space}x FROM nodes"),
            format!("SELECT note FROM nodes{space}n"),
            format!(
                "SELECT note FROM nodes WHERE id{space}is{space}not{space}null{space}or{space}id = 'x'"
            ),
        ] {
            assert!(governed(&view, &store, &sql).is_err(), "{sql:?}");
        }
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_governed_read_reaches_no_view_and_no_catalog() {
    let (view, (store, _dir)) = (graph(false), TableStore::open_temp().unwrap());
    store
        .create_view("v", "SELECT secret AS open FROM nodes", false)
        .unwrap();
    let plain = exec_sql_typed_with_tables(&view, &store, "SELECT open FROM V").unwrap();
    assert_eq!(plain.rows.len(), 4);
    for sql in [
        "SELECT open FROM v",
        "SELECT open FROM V",
        "SELECT open FROM \"v\"",
        "SELECT relname FROM pg_class",
        "SELECT relname FROM pg_catalog.pg_class",
        "SELECT node_id FROM pagerank",
    ] {
        assert!(governed(&view, &store, sql).is_err(), "{sql}");
    }
}

/// A small generator, so that a failure is found again.
struct Dice(u64);

impl Dice {
    fn throw(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.throw(from.len())]
    }

    /// `word` with some of its letters in the other case.
    fn cased(&mut self, word: &str) -> String {
        if self.throw(3) > 0 {
            return word.to_owned();
        }
        word.chars()
            .map(|letter| match self.throw(2) {
                0 => letter.to_ascii_uppercase(),
                _ => letter.to_ascii_lowercase(),
            })
            .collect()
    }

    fn name(&mut self, names: &[&str]) -> String {
        let name = self.pick(names);
        let name = self.cased(name);
        match self.throw(4) {
            0 => format!("\"{name}\""),
            _ => name,
        }
    }

    fn space(&mut self) -> &'static str {
        const SPACES: [&str; 14] = [
            " ", " ", " ", " ", " ", " ", "\t", "\n", "/**/", "\u{a0}", "\u{2003}", "\u{3000}",
            "\u{200b}", "--\n",
        ];
        SPACES[self.throw(SPACES.len())]
    }

    fn statement(&mut self) -> String {
        const COLUMNS: [&str; 6] = ["secret", "id", "note", "region", "x", "Mixed Case"];
        const LITERALS: [&str; 6] = ["1", "'eu'", "'us'", "'raw-a'", "'x'' or 1 = 1 --'", "true"];
        let mut words = vec![self.cased("select"), self.name(&COLUMNS)];
        if self.throw(3) == 0 {
            words.extend([",".to_owned(), self.name(&COLUMNS)]);
        }
        if self.throw(5) == 0 {
            words.push(self.name(&["x", "o", "note"]));
        }
        words.extend([
            self.cased("from"),
            self.name(&["nodes", "nodes", "nodes", "v"]),
        ]);
        if self.throw(2) == 0 {
            words.push(self.cased("where"));
            loop {
                let (column, op) = (
                    self.name(&COLUMNS),
                    self.pick(&["=", "<>", ">", "is not null"]),
                );
                words.extend([column, op.to_owned()]);
                if op != "is not null" {
                    words.push(self.pick(&LITERALS).to_owned());
                }
                match self.throw(4) {
                    0 => words.push(self.cased("and")),
                    1 => words.push(self.cased("or")),
                    _ => break,
                }
            }
        }
        if self.throw(4) == 0 {
            words.extend([self.cased("order by"), self.name(&COLUMNS)]);
        }
        let mut text = String::new();
        for word in words {
            text += &word;
            text += self.space();
        }
        text
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_governed_read_answers_what_a_graph_without_the_held_back_values_answers() {
    let (store, _dir) = TableStore::open_temp().unwrap();
    store
        .create_view("v", "SELECT secret AS note, id FROM nodes", false)
        .unwrap();
    let (whole, held) = (graph(false), graph(true));
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let mut answered = 0;
    for _ in 0..3000 {
        let sql = dice.statement();
        let Ok(answer) = governed(&whole, &store, &sql) else {
            continue;
        };
        let wanted = exec_sql_typed_with_tables(&held, &store, &sql)
            .unwrap_or_else(|error| panic!("{sql:?} is answered only under policies: {error}"));
        assert_eq!(told(&answer), told(&wanted), "{sql:?}");
        answered += 1;
    }
    assert!(answered > 300, "only {answered} statements were answered");
}
