# Seam contract: new spellings of UQL

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-FEDERATED-QUERY-R770.2
Consumer: arbora ARBORA-OPS-R998

## Provider

Repository: medulla. Row `MEDULLA-FEDERATED-QUERY-R770.2` gives UQL the operators and the spellings below, and `MEDULLA-FEDERATED-QUERY-R770.10` declares what differs between the languages.

## Consumer

Repository: arbora. Its questions to the graph are UQL text. Reads by key and writes stay typed operations.

Consumers write UQL against this table before its code exists. A spelling changes only here first. The rows of the grammar table in `crates/medulla-uql/src/grammar.rs` take these rules word for word, and `docs/uql.md` is printed from them.

The words that UQL has today keep their meaning. The stages `MATCH`, `DERIVE`, `GROUP`, `RETURN`, `UNION` and `JOIN` grow, and the others below are new.

## Wire shape

The text travels in the `Uql` request with its parameters, and the answer has named, typed columns.

| Production | Rule | Meaning |
| --- | --- | --- |
| prefix | `{ "PREFIX" name ":" iri ";" }` | Before the first `LET`. Then `core:Machine` stands for the whole IRI. |
| label, name | `ident \| quoted_ident \| iri \| name ":" name` | A class, a relation and a property may be a full IRI in angle brackets, or a name with a prefix: `(m:<https://example.org/core#Machine>)`, `(m:core:Machine)`, `m.core:tier`. A name without a prefix matches the local name as it was stored, and never two IRIs at once: if it is not unique, it is refused with the full names. A name may begin with `_`. |
| value | `literal \| "$" name` | A parameter stands wherever a value stands, also in `IN $list`, `LIMIT $n`, `SKIP $n` and `AFTER ($a, $b)`. |
| match | `[ "OPTIONAL" ] "MATCH" pattern { "," pattern } [ "WHERE" pred ]` | At the head it reads the graph. As a stage it joins to the rows by the variables that both have. With `OPTIONAL` a row without a match stays, and its new variables are unbound. `MATCH (:Label)` means what it means today. |
| pattern | `[ name "=" ] [ "SHORTEST" [ int ] ] node { link node }` | `name =` binds the path. |
| node | `"(" [ name ] [ ":" label { "\|" label } ] [ "{" name ":" value { "," name ":" value } "}" ] ")"` | A name that is bound already joins. |
| link | `"-" "[" [ name ] [ ":" label { "\|" label } ] [ "*" [ int ] [ ".." [ int ] ] ] [ "WHERE" pred ] "]" ( "->" \| "-" ) \| "<-" "[" … "]" "-"` | `*` alone and an open end run up to the hop limit of the server. A path that would pass the limit is refused by name, never cut. |
| derive | `"DERIVE" expr [ over ] "AS" name { "," expr [ over ] "AS" name }` | Adds columns to each row. |
| over | `"OVER" "(" [ "PARTITION" "BY" expr { "," expr } ] [ "ORDER" "BY" order_item { "," order_item } ] [ "ROWS" bound "AND" bound ] ")"` | A window function over the rows of the partition. |
| return | `"RETURN" [ "DISTINCT" ] expr [ "AS" name ] { "," expr [ "AS" name ] }` | Keeps these columns only, in this order. It may stand before a later stage. |
| distinct | `"DISTINCT"` | Drops equal rows. |
| group | `"GROUP" [ "BY" expr [ "AS" name ] { "," … } ] "AGGREGATE" agg_item { "," agg_item }` | Without `BY` all rows are one group. A `WHERE` after it is the `HAVING` of SQL. |
| agg_item | `agg_name "(" [ "DISTINCT" ] ( "*" \| expr ) [ "ORDER" "BY" order_item ] [ "SEPARATOR" string ] ")" [ "AS" name ]` | New: `COLLECT`, `JOINED` (texts in one), `ANY_VALUE`, `STDDEV`, `PERCENTILE`. |
| order | `"ORDER" "BY" order_item { "," order_item }`, order_item `= expr [ "DESC" ] [ "NULLS" ( "FIRST" \| "LAST" ) ]` | Ties are ordered by the id of the row. |
| page | `"SKIP" value`, `"LIMIT" value [ "PER" name { "," name } ]`, `"AFTER" "(" value { "," value } ")"` | `PER` limits the rows of each parent. `AFTER` goes on behind the last key of the page before, in the order that stands before it. |
| unwind | `"UNWIND" expr "AS" name [ "WITH" "ORDINAL" name ]` | One row for each element of a list. |
| values | `"VALUES" "(" name { "," name } ")" "(" value { "," value } ")" { "," "(" … ")" }` | Rows that the question brings along. |
| table | `"TABLE" name [ "AS" name ]` | A user table or a relation of the system. |
| join | `[ "LEFT" \| "ANTI" \| "SEMI" \| "FULL" ] "JOIN" name [ "ON" pred ]` | As a stage it joins the rows to a binding. Without `ON` it joins by the names that both have. The head with binding names stays. |
| set | `( "UNION" \| "INTERSECT" \| "EXCEPT" ) [ "ALL" ] "(" name { "," name } ")"` | Over bindings with the same columns. |
| recursive | `"LET" "RECURSIVE" name "=" pipeline "UNION" [ "ALL" ] pipeline ";"` | The second part may name the binding once. The rounds are limited, and the limit is refused by name. |
| nest | `"NEST" name { "," name } "AS" name [ "LIMIT" int ]` | Puts the rows of one parent into a list of records. |
| graph | `"IN" "GRAPH" ( name \| "ALL" "AS" name )` | Before `MATCH`: reads another graph of the tenant, or each graph that the reader may see, with its name as a column. |
| call | `"CALL" name "(" [ name "=" value { "," … } ] ")" [ "YIELD" name [ "AS" name ] { "," … } ]` | A procedure that reads, as a source of rows. |
| expr | `value \| name [ "." name { "." name } ] \| expr op expr \| fn "(" … ")" \| "CASE" { "WHEN" pred "THEN" expr } [ "ELSE" expr ] "END" \| "[" expr { "," expr } "]" \| "{" name ":" expr … "}" \| "EXISTS" "{" pipeline "}" \| "COUNT" "{" pipeline "}"` | The functions are listed below. In `pred` both sides of a comparison may be an `expr`. |

The order in the text of `WHERE` and of the patterns decides nothing. The plan begins with the condition that the counts of the graph show to be the most selective, and `EXPLAIN` names it.

`COUNT(*)` counts rows. `COUNT(e)` skips a row whose `e` is unbound or null, so a parent without a match counts zero after `OPTIONAL MATCH`.

`element(properties(s), p)` takes a computed name. A property with several values is a list. `facts(s)` gives a list of records, one for each value of a subject: `name`, `value`, `datatype`, `lang`, and for a link `target`.

`AS OF`, `VALID AS OF` and `BELIEF AS OF` stay stages before the first `MATCH`, and `EXPLAIN` and `PROFILE` stay the first word. The changes of one object are a read by key, so they stay an operation of their own.

A nested pipeline sees the variables of the row outside.

### Functions

| Kind | Names |
| --- | --- |
| Row and graph | `id`, `labels`, `type`, `properties`, `facts`, `start`, `end`, `nodes`, `edges`, `length`, `degree` |
| Text | `lower`, `upper`, `trim`, `substring`, `replace`, `split`, `concat`, `length`, `starts_with`, `ends_with`, `contains`, `matches` |
| Number | `abs`, `round`, `floor`, `ceil`, `sqrt`, `ln`, `exp`, `pow`, `mod` |
| Time | `now`, `time`, `epoch_ms`, `date_trunc`, `date_part`, `duration` |
| Place | `point`, `distance` (metres), `within`, `inside`, `bbox` |
| Value | `coalesce`, `cast`, `type_of`, `size`, `element`, `slice`, `keys`, `json_get`, `lang`, `datatype` |
| Window | `row_number`, `rank`, `dense_rank`, `lag`, `lead`, `first`, `last`, and each aggregate |

An unknown function is refused with the nearest known name.

### What differs between the languages

One setting for each door. The text of a plan shows a setting only where it differs from the column UQL.

| Point | UQL | openCypher | SQL | SPARQL | GraphQL |
| --- | --- | --- | --- | --- | --- |
| A name without a value | null | null | null | unbound | null |
| Unbound beside a value in a join | does not join | does not join | does not join | joins | does not join |
| Comparison with null | unknown, the row falls | unknown, the row falls | unknown, the row falls | error, the row falls | absent filter |
| Error in a filter (wrong type) | refusal with the place | refusal | refusal | the row falls | refusal |
| Equal rows | kept | kept | kept | kept | one for each node |
| One edge twice in one pattern | allowed | not allowed | n/a | allowed | n/a |
| Order of mixed types | null last; bool, number, time, text, list, map | as openCypher lists it | no mixed column | unbound, blank node, IRI, literal | as UQL |

`WITH TERMS (…)` after the statement sets a point by name, for example `WITH TERMS (unbound_joins)`.

## Refusal codes

- `UQL_UNKNOWN_FIELD`: a name, a function or a setting that UQL does not have; the refusal names the nearest one.
- `PATH_DEPTH_EXCEEDED`: a path or a recursion would pass the limit.
- `QUERY_BUDGET_EXCEEDED`: the rows of a step do not fit into the budget.

## Authoritative types

- The grammar table `PRODUCTIONS`: `crates/medulla-uql/src/grammar.rs` in medulla.
- The plan: `Op` in `crates/medulla-query-types/src` in medulla.

## Test vectors

- `crates/medulla-uql/src/print.rs::tests::every_plan_is_printed_and_read_back` (planned) in medulla.
- The questions below.

| Question | UQL |
| --- | --- |
| Events of one run in order, one page | `MATCH (e:RunEvent {run_id: $run}) WHERE e.type IN ("tool", "answer") \|> ORDER BY e.seq \|> AFTER ($seq) \|> LIMIT 100 \|> RETURN id(e), e.type, e.at` |
| Code paths through several relations | `MATCH p = (a:Function {name: $f})-[:CALLS\|USES*1..5]->(b) \|> RETURN id(b), length(p) AS far \|> ORDER BY far \|> LIMIT 200` |
| Hosts without a backup | `MATCH (h:Host) WHERE NOT EXISTS { MATCH (b:Backup)-[:backupOf]->(h) } \|> OPTIONAL MATCH (h)-[:locatedIn]->(r:Rack) \|> RETURN h.name, r.name` |
| Services of each host with more than ten | `MATCH (s:Service)-[:runsOn]->(h:Host) \|> GROUP BY id(h) AS host AGGREGATE COUNT(*) AS n \|> WHERE n > 10` |
| Labels of the city | `MATCH (n) \|> UNWIND labels(n) AS label \|> GROUP BY label AGGREGATE COUNT(*) AS n \|> ORDER BY n DESC` |
| Three newest incidents of each service | `MATCH (i:Incident)-[:affects]->(s:Service) \|> ORDER BY i.at DESC \|> LIMIT 3 PER s \|> NEST i AS incidents` |
| All facts of some subjects | `MATCH (s) WHERE id(s) IN $ids \|> UNWIND facts(s) AS f \|> RETURN id(s), f.name, f.value, f.datatype, f.lang, f.target` |
| Nearest places | `MATCH (p:Place) WHERE within(p.location, point($lat, $lon), 5000) \|> DERIVE distance(p.location, point($lat, $lon)) AS metres \|> ORDER BY metres \|> LIMIT 20` |
| Skills with their uses, zero included | `MATCH (k:Skill) \|> OPTIONAL MATCH (r:Run)-[u:uses]->(k) \|> GROUP BY id(k) AS skill AGGREGATE COUNT(u) AS uses` |
