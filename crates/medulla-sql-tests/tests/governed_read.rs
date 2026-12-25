//! A read under query policies answers what a graph without the held back values answers, however
//! the statement is spelled (MEDULLA-FEDERATED-QUERY-R706.13).
#![cfg(feature = "sql")]

use crate::as_request::AsRequest as _;
use std::collections::HashMap;
use std::sync::Arc;

use medulla_graph_core::graph::{GraphCore, GraphView};
use medulla_sql::sql::{exec_governed_read, exec_sql_typed_with_tables, CancellationToken};
use medulla_sql_lang::sql::governed_read::{governed_read, ColumnMask, ReadRules};
use medulla_sql_lang::sql::typed_result::TypedQueryResult;
use medulla_table_catalog::{TableTxn, TxnOp};
use medulla_table_store::tables::TableStore;
use medulla_tables::schema::{Column, ColumnType, TableSchema};
use serde_json::{json, Value};

use crate::commit_batch;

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
        const COLUMNS: [&str; 14] = [
            "secret",
            "id",
            "note",
            "region",
            "x",
            "Mixed Case",
            "born",
            "ssn",
            "phone",
            "code",
            "mixed",
            "hidden_key",
            "rank",
            "never",
        ];
        const LITERALS: [&str; 10] = [
            "1",
            "5",
            "2.5",
            "'5'",
            "'eu'",
            "'us'",
            "'raw-a'",
            "'x'' or 1 = 1 --'",
            "true",
            "'n3'",
        ];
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
                    self.pick(&["=", "<>", ">", "<=", "is not null"]),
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
        match self.throw(6) {
            0 => words.extend([self.cased("order by"), self.name(&COLUMNS)]),
            1 | 2 => {
                let limit = self.pick(&["", "limit 1", "limit 3 offset 2", "offset 4", "limit 0"]);
                words.extend([format!("order by id {} {limit}", self.pick(&["", "desc"]))]);
            }
            _ => {}
        }
        let mut text = String::new();
        for word in words {
            text += &word;
            text += self.space();
        }
        text
    }
}

/// The masks of the random statements, one of each kind.
fn mask(column: &str) -> Option<ColumnMask> {
    match column {
        "secret" => Some(ColumnMask::Redact),
        "born" => Some(ColumnMask::Null),
        "ssn" => Some(ColumnMask::Hash),
        "phone" => Some(ColumnMask::Partial),
        _ => None,
    }
}

/// What a mask of [`mask`] leaves of the value `text` of `column`.
fn shown(column: &str, text: &str) -> Value {
    match column {
        "secret" => json!("[REDACTED]"),
        "born" => Value::Null,
        "ssn" => json!(hex::encode(<sha2::Sha256 as sha2::Digest>::digest(text))),
        _ => json!(format!(
            "{}{}",
            "*".repeat(text.len() - 4),
            &text[text.len() - 4..]
        )),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum World {
    /// Every row as it is stored.
    Whole,
    /// Only the rows the filters keep.
    Visible,
    /// The same with what the masks show in place of the values.
    Held,
}

/// Rows that differ in every way a condition can tell. The filters keep those of a region other
/// than `us` with a rank below 7.
fn mixed_graph(world: World) -> GraphView {
    let core = GraphCore::new();
    let mut kept = Vec::new();
    for at in 0..24_i64 {
        let region = match at % 6 {
            0 | 1 => json!("eu"),
            2 => json!("us"),
            3 => json!("asia"),
            4 => Value::Null,
            _ => json!(7),
        };
        let rank = match at % 5 {
            0 => Value::Null,
            1 => json!("high"),
            _ => json!(at / 2),
        };
        let visible = region.as_str().is_some_and(|region| region != "us")
            && rank.as_i64().is_some_and(|rank| rank < 7);
        if !visible && world != World::Whole {
            continue;
        }
        kept.push(format!("n{at}"));
        let mut row = json!({
            "note": format!("note {at}"), "x": at % 3, "Mixed Case": format!("m{at}"),
            // A number everywhere the caller may look, a word where it may not.
            "code": if visible { json!("5") } else { json!(format!("raw-{at}")) },
            "mixed": if visible { json!(at) } else { json!(format!("word-{at}")) },
        });
        for column in ["secret", "born", "ssn", "phone"] {
            let text = format!("{column}-{at}");
            row[column] = match world {
                World::Held => shown(column, &text),
                _ => json!(text),
            };
        }
        for (column, value) in [("region", region), ("rank", rank)] {
            if !value.is_null() || at % 4 == 0 {
                row[column] = value;
            }
        }
        if !visible {
            row["hidden_key"] = json!("only here");
        }
        core.add_node(format!("n{at}"), rmp_serde::to_vec_named(&row).unwrap());
    }
    for pair in kept.windows(2) {
        let weight = rmp_serde::to_vec_named(&json!({"weight": 1})).unwrap();
        core.add_edge(pair[0].clone(), pair[1].clone(), weight)
            .unwrap();
    }
    core.analysis_snapshot()
}

fn governed_by(
    view: &GraphView,
    store: &TableStore,
    row_filters: &[&str],
    sql: &str,
) -> Result<TypedQueryResult, String> {
    let rules = ReadRules {
        mask: &mask,
        row_filters: row_filters.to_vec(),
    };
    let read = governed_read(sql, &rules).map_err(|why| format!("form: {why}"))?;
    exec_governed_read(view, store, &read, &CancellationToken::new())
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_governed_read_answers_what_a_graph_without_the_held_back_values_answers() {
    let (store, _dir) = TableStore::open_temp().unwrap();
    store
        .create_view("v", "SELECT secret AS note, id FROM nodes", false)
        .unwrap();
    let filters = ["region <> 'us'", "rank < 7"];
    let (whole, visible, held) = (
        mixed_graph(World::Whole),
        mixed_graph(World::Visible),
        mixed_graph(World::Held),
    );
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let (mut answered, mut failed) = (0, 0);
    for _ in 0..6000 {
        let sql = dice.statement();
        // The hidden rows change neither the answer nor the refusal, to the letter.
        let answer = governed_by(&whole, &store, &filters, &sql);
        let without = governed_by(&visible, &store, &filters, &sql);
        assert_eq!(
            answer.as_ref().map(told),
            without.as_ref().map(told),
            "{sql:?}"
        );
        // Nor do the masked values, against a graph and an executor that know no policy.
        let plain = exec_sql_typed_with_tables(&held, &store, &sql);
        match (answer, plain) {
            (Ok(answer), Ok(plain)) => {
                assert_eq!(told(&answer), told(&plain), "{sql:?}");
                answered += 1;
            }
            // Another form, or another table: a view, or a quoted name in another case.
            (Err(refused), _)
                if refused.starts_with("form: ") || refused.contains("other than a table") => {}
            (Err(refused), Err(_)) => {
                assert!(refused.starts_with("INVALID_ARGUMENT: "), "{refused}");
                failed += 1;
            }
            (answer, plain) => panic!("{sql:?}: {answer:?} under policies, else {plain:?}"),
        }
    }
    assert!(answered > 500 && failed > 100, "{answered} {failed}");
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_statement_that_fails_tells_no_value() {
    let (store, _dir) = TableStore::open_temp().unwrap();
    let whole = mixed_graph(World::Whole);
    let filters = ["region <> 'us'"];
    let mut refusals = std::collections::BTreeSet::new();
    for sql in [
        "SELECT id FROM nodes WHERE note = 1",
        "SELECT id FROM nodes WHERE id = 1",
        "SELECT never FROM nodes",
        "SELECT id FROM nodes ORDER BY never",
    ] {
        refusals.insert(governed_by(&whole, &store, &filters, sql).unwrap_err());
    }
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    // The word in the hidden row is never compared with the number.
    let filters = ["region <> 'us'", "rank < 7"];
    for sql in [
        "SELECT id FROM nodes WHERE code = 5",
        "SELECT id FROM nodes WHERE code < 6",
        "SELECT id FROM nodes WHERE mixed >= 0",
    ] {
        let answer = governed_by(&whole, &store, &filters, sql).expect(sql);
        assert_eq!(
            answer.rows.len(),
            mixed_graph(World::Visible).node_properties.len(),
            "{sql}"
        );
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn edges_and_tables_keep_the_policies_too() {
    let (store, _dir) = TableStore::open_temp().unwrap();
    let whole = mixed_graph(World::Whole);
    let read = |filters: &[&str], sql: &str| governed_by(&whole, &store, filters, sql);
    let all = read(&[], "SELECT src, dst FROM edges").unwrap().rows.len();
    let kept = read(&["src <> 'n1'"], "SELECT src, dst FROM edges ORDER BY src").unwrap();
    assert_eq!(kept.rows.len(), all - 1);
    assert!(!kept.rows.iter().any(|row| row[0] == json!("n1")));
    // An edge has no region, and a filter that cannot be judged keeps nothing open.
    for table in ["edges", "missing"] {
        let refused = read(&["region <> 'us'"], &format!("SELECT src FROM {table}")).unwrap_err();
        assert!(refused.starts_with("POLICY_REWRITE_UNSUPPORTED_QUERY"));
    }

    let mut txn = TableTxn::new();
    txn.push(TxnOp::CreateTable {
        schema: TableSchema::new(
            "people",
            vec![
                Column::new("id", ColumnType::BigInt, false, true),
                Column::new("region", ColumnType::Text, true, false),
                Column::new("ssn", ColumnType::BigInt, true, false),
                Column::new("code", ColumnType::Text, true, false),
            ],
        ),
        if_not_exists: false,
    });
    txn.push(TxnOp::Insert {
        table: "people".into(),
        col_order: ["id", "region", "ssn", "code"].map(Into::into).to_vec(),
        rows: vec![
            vec![json!(1), json!("eu"), json!(1234), json!("5")],
            vec![json!(2), json!("us"), json!(5678), json!("word")],
            vec![json!(3), Value::Null, json!(9), json!("word")],
            vec![json!(4), json!("eu"), Value::Null, json!("6")],
        ],
    });
    let batch = commit_batch::batch(&store, "governed-people", "idem-governed-people");
    store
        .as_request()
        .commit_txn_batch(&txn, &batch, 1)
        .unwrap();
    let kept = read(
        &["region <> 'us'"],
        "SELECT id, ssn FROM PEOPLE WHERE code > 4 ORDER BY id DESC",
    )
    .unwrap();
    assert_eq!(
        kept.rows,
        vec![
            vec![json!(4), Value::Null],
            vec![json!(1), shown("ssn", "1234")]
        ]
    );
}

/// What a governed read of 100,000 rows costs beside the same read without policies:
/// `cargo nextest run -p medulla-sql-tests --run-ignored only governed_read`.
// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
#[ignore = "a measurement"]
fn the_time_of_a_governed_read_of_a_large_graph() {
    let (store, _dir) = TableStore::open_temp().unwrap();
    let mut view = GraphView::default();
    for at in 0..100_000 {
        let region = if at % 3 == 0 { "us" } else { "eu" };
        let row = json!({
            "region": region, "secret": format!("raw-{at}"), "note": format!("note {at}"),
            "x": at, "type": "Person",
        });
        let blob = Arc::new(rmp_serde::to_vec_named(&row).unwrap());
        view.node_properties.insert(format!("n{at}"), blob);
    }
    let sql = "SELECT id, secret, note FROM nodes WHERE x > 10 ORDER BY id LIMIT 100";
    let started = std::time::Instant::now();
    let plain = exec_sql_typed_with_tables(&view, &store, sql).unwrap();
    let without = started.elapsed();
    let started = std::time::Instant::now();
    let kept = governed_by(&view, &store, &["region <> 'us'"], sql).unwrap();
    println!(
        "without policies {without:?}, governed {:?}",
        started.elapsed()
    );
    assert_eq!((plain.rows.len(), kept.rows.len()), (100, 100));
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_row_nobody_can_read_and_a_misspelled_name_open_nothing() {
    let (mut view, (store, _dir)) = (graph(false), TableStore::open_temp().unwrap());
    let read = |view: &GraphView, filter: &str| {
        let rules = ReadRules {
            mask: &|_| None,
            row_filters: vec![filter],
        };
        let read = governed_read("SELECT id FROM nodes", &rules).unwrap();
        exec_governed_read(view, &store, &read, &CancellationToken::new())
            .unwrap()
            .rows
            .len()
    };
    let rows = view.node_properties.len();
    assert_eq!(read(&view, "missing IS NULL"), rows);
    view.node_properties
        .insert("broken".into(), Arc::new(vec![0xc1]));
    assert_eq!(read(&view, "missing IS NULL"), rows);
    // `Region` is not `region`: no row has it.
    assert_eq!(read(&view, "Region = 'eu'"), 0);
}
