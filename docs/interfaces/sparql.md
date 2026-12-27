# SPARQL & RDF interface

Medulla is an RDF triple-store: the operator loads RDF (OWL/RDFS or plain triples), the engine maps it
onto the property graph, and SPARQL `SELECT` runs over it. RDF and the property graph are **the same
data** — a triple is a node, an edge, or a property depending on its object.

> Status snapshot: SPARQL `SELECT`/`ASK`/`CONSTRUCT`/`DESCRIBE`, `UPDATE`, true named graphs, and the W3C
> `/sparql` HTTP endpoint (feature `sparql-http`) are all supported. Content negotiation, rich FILTER,
> sub-SELECT, `SERVICE` federation, `MINUS`, negated property sets (`!p`), `ORDER BY`/`VALUES`/`EXISTS`,
> `FROM`/`FROM NAMED`, and an SPO/POS index with selectivity join-ordering are **shipped**
> (MEDULLA-050..057, MEDULLA-KG.ontology.order-by-values-exists/135). GeoSPARQL + RCC8/Egenhofer (MEDULLA-KG.ontology.concept-10/155), the full RDF serialization matrix
> (JSON-LD/TriG/N-Quads/RDF-XML, MEDULLA-KG.ontology.medulla-concrete-syntax-matrix/137), SHACL/ShEx/ICV validation (MEDULLA-KG.ontology.concept-6/133/146), and OBDA/R2RML
> virtual graphs (MEDULLA-101) are also in. See the [capability matrix](../capabilities.md#sparql-medulla-rdf).

## RDF ↔ property-graph mapping

| RDF construct | Maps to |
|---------------|---------|
| IRI / blank-node subject or object | a graph node (id = canonical term string) |
| triple with a **resource** object `(s, p, o)` | a typed edge `s --p--> o` |
| triple with a **literal** object | a property on `s` (value + datatype + lang preserved) |
| `rdf:type` | folded into the node `type` property **and** kept as an explicit typing edge |
| named graph | a `GraphCore` in the registry with a `:NamedGraph` marker |

Multi-valued literals for the same predicate are stored under the reserved
`__rdf_multivalue_literals` typed property in the authoritative node image. `LoadReport.multivalue`
counts the additional values, and export round-trips them to N-Triples by set equality without a
secondary store.

## SPARQL SELECT

```sparql
SELECT ?s ?o WHERE {
  ?s rdfs:subClassOf ?o .
  FILTER (?s != ?o)
}
ORDER BY ?s
LIMIT 100
```

Implemented algebra (compiled to scans over the property graph, not an embedded triple evaluator):

- **Patterns**: BGP, property paths (`^p`, `p/q`, `p|q`, `p+`, `p*`, `p?`, negated `!p` — MEDULLA-KG.ontology.negated-property-set), `OPTIONAL`,
  `UNION`, `MINUS` (MEDULLA-KG.ontology.minus), sub-`SELECT` (MEDULLA-KG.ontology.sub-select), `SERVICE` federation (MEDULLA-KG.query.sparql-service-federation-client), `VALUES` inline data.
- **Solution modifiers**: `Project`, `Distinct`, `Reduced`, `Slice` (LIMIT/OFFSET), `ORDER BY` (multi-key
  ASC/DESC with SPARQL term ordering, incl. top-k `ORDER BY … LIMIT` — MEDULLA-KG.ontology.order-by-values-exists/135), `Group` + aggregates
  (COUNT/SUM/AVG/MIN/MAX/GROUP_CONCAT/SAMPLE), `BIND`, `FROM`/`FROM NAMED` dataset scoping (MEDULLA-KG.ontology.from-from-named).
- **FILTER** (rich — MEDULLA-KG.ontology.rich-filter/127): arithmetic, `REGEX`, `IN`, `EXISTS`/`NOT EXISTS`, `STR`/`LANG`/`LANGMATCHES`/
  `DATATYPE`/`BOUND`, `isIRI`/`isLiteral`/`isBlank`/`isNumeric`, string funcs
  (`CONTAINS`/`STRSTARTS`/`STRENDS`/`STRLEN`/`SUBSTR`/`UCASE`/`LCASE`/`CONCAT`/`STRBEFORE`/`STRAFTER`/`REPLACE`),
  hashes (`MD5`/`SHA*`), date-time (`NOW`/`YEAR`…/`TZ`), numeric (`RAND`/`ABS`/`ROUND`/`CEIL`/`FLOOR`),
  term constructors (`IRI`/`BNODE`/`STRDT`/`STRLANG`/`UUID`), `COALESCE`, `IF`, with datatype-aware comparison.

Query execution uses **hashed SPO/POS/PSO indexes** over the snapshot with cardinality-based BGP
reordering (MEDULLA-KG.ontology.capability-catalog) — no longer a full scan per triple pattern.

`ASK` returns a boolean; `CONSTRUCT` instantiates its template; `DESCRIBE` returns a concise bounded
description. `UPDATE` (`INSERT/DELETE DATA`, `DELETE/INSERT WHERE`, `CLEAR`, `CREATE`/`DROP GRAPH`, and the
graph-management `COPY`/`MOVE`/`ADD` — MEDULLA-134) mutates the graph through a `GraphStore`; `LOAD` is
intentionally unsupported (the write path does no HTTP fetch).

## Large graphs and the budget of a read {#large-graphs}

The setting `sparql.read_max_bytes` limits what one query holds in memory. By default (0) it is a
sixteenth of the memory the engine may use: 80% of the host or of the limit of its container. The
least is 64 MiB and the most 16 GiB. The setting also decides where a query reads:

- The view of the reader is read when it is in memory already or when it fits the budget. This is
  fast, and the next questions of the same reader use the same view.
- Otherwise the query reads the store and makes no copy of the graph.

| Memory of the host | Budget of a query | The store is read from about |
| --- | --- | --- |
| 8 GiB | 0.4 GiB | 210,000 nodes and as many edges |
| 32 GiB | 1.6 GiB | 860,000 nodes and as many edges |
| 64 GiB | 3.2 GiB | 1,700,000 nodes and as many edges |
| 128 GiB | 6.4 GiB | 3,400,000 nodes and as many edges |

A query on the store finds the statements of a named subject directly. A pattern that names only a
predicate or an object reads the whole graph once. Raise the setting if such questions are frequent
and the server has the memory.

The setting `sparql.store_reads` limits how many queries read the store at the same time. By default
(0) it is a quarter of the cores the engine may use, from 2 to 16. One person has at most half of
them. A further query waits up to 30 seconds and is then refused with `BUSY`; try again. A query ends
when its request ends or its client leaves. A step that would hold more than
the budget is refused with `SPARQL_READ_TOO_LARGE`, never answered in part. A query with `explain`
names the source in `read_from`.

## Content negotiation & serialization matrix (MEDULLA-KG.ontology.content-negotiation-serializers/136/137)

`/sparql` is `Accept`-aware, with a per-form default and an `output=`/`format=` override:

- **SELECT/ASK** → SPARQL-results JSON / XML / CSV / TSV.
- **CONSTRUCT/DESCRIBE** → Turtle, N-Triples, and — completing RDF 1.1 — **JSON-LD 1.1** (expansion/
  compaction, `@id`/`@type`/`@graph`), **TriG** + **N-Quads** (named-graph-aware), and **RDF/XML**.

The same matrix is available on ingest (parse) and via the W3C SPARQL 1.1 **Graph Store Protocol**
(GET/PUT/POST/Remove on `/rdf-graphs/…?graph=`, MEDULLA-134) for direct RDF-tooling read/write.

**Who reads.** Queries and Graph Store GET/HEAD need `Authorization: Bearer <token>`; without a configured
credential every read is refused. The listener serves the local host only.

- With `MEDULLA_SPARQL_JWT_ISSUER`, `MEDULLA_SPARQL_JWT_AUDIENCE` and `MEDULLA_SPARQL_JWKS_URL` set, an
  identity token reads with the graph rights, row rules and markings of its person. The token carries the
  tenant and, in its `scope` claim, `kg:read` and `marking:<name>` for each marking. Roles of the token give no
  scope. A graph without a right answers as a missing one.
- With `MEDULLA_SPARQL_BEARER_TOKEN` set and no issuer, there is one shared token. The holder of
  this token reads in every graph the records that are shared with the whole organization, without a grant
  for the graph. It does not see: private records, records shared with named people or teams only, records of
  a source that is not public, records stamped with another tenant, and records with neither an owner nor a
  sharing scope, such as records a connector brought in without an access list. A marked record shows its id and the names of the missing markings. Use identity tokens for people. The
  token stands for nobody, and no other part of the request can name a person.
- A read over this listener writes no read-audit record.

SPARQL UPDATE and Graph Store PUT/POST/Remove require an exact current request envelope:
`Authorization: Bearer eg2.<envelope>` and `X-Epistemic-Request-Id`. The adapter dispatches
that signed request into the native multi-graph coordinator. It checks every addressed graph
before detached planning and creates missing graphs only with `graph:admin`. Before changing
graph or lifecycle state, it durably prepares an authenticated, encrypted recovery plan that
contains complete before/after graph images. Cross-shard spans commit through retained-decision
2PC; local and single-group spans use deterministic child `MutationBatch` records. A failure
durably selects compensation, replays the complete preimages, and removes graphs created by the
update. Restart always resumes the recorded direction before an acknowledgement is returned.
The HTTP adapter has no direct live-core write path.

## GeoSPARQL — spatial SPARQL (MEDULLA-KG.ontology.concept-10/155, feature `geosparql`) {#geosparql}

The `geo:`/`geof:` vocabulary, WKT/GML geometry literals, and topological FILTER functions lower onto the
medulla-geo spatial predicates (see [gis](gis.md)):

- **Baseline** (MEDULLA-KG.ontology.concept-10): `geof:sfWithin`/`sfIntersects`/`distance`.
- **RCC8** (MEDULLA-KG.ontology.concept-7): `geof:rcc8eq/dc/ec/po/tpp/ntpp/tppi/ntppi`.
- **Egenhofer** (MEDULLA-KG.ontology.concept-7): `geof:ehEquals/disjoint/meet/overlap/covers/coveredBy/inside/contains`.

```sparql
SELECT ?site WHERE {
  ?site geo:hasGeometry/geo:asWKT ?g .
  FILTER (geof:sfWithin(?g, "POLYGON((…))"^^geo:wktLiteral))
}
```

## Validation — SHACL / ShEx / ICV

- **SHACL** (MEDULLA-KG.ontology.concept-6, crate `medulla-shacl`): node/property shapes, `sh:targetClass`/`targetNode`,
  cardinality/datatype/pattern/`sh:in`/logical + SPARQL-based constraints → an `sh:ValidationReport` via
  `Method::ShaclValidate`.
- **ShEx** (MEDULLA-KG.compute.concept-2): shape-expression schema validation (shape refs, triple constraints, cardinality, node
  constraints, AND/OR/NOT) via `Method::ShexValidate`.
- **ICV** (MEDULLA-KG.ontology.wired-into-commit-write): Stardog-style Integrity Constraint Validation — interpret SHACL shapes under the
  closed-world / unique-name assumption as database integrity constraints, report violations with a
  focus-node + failing-constraint + a SPARQL "explain" witness, with an optional **guard mode** that
  rejects a write/transaction that will violate a constraint (and also runs in the OWL-reasoned view).
  A policy with `inferences` needs the reasoning projection, which follows a graph in the background. A write
  that needs a derived fact the projection has not confirmed yet is refused `ENTAILMENTS_BEHIND`: it wrote
  nothing, and the same write may be repeated. While the projection is behind, every refusal carries this code,
  and a shape that targets or forbids a class which a rule other than `rdfs:subClassOf` derives sees no such
  class, so it refuses nothing until the projection caught up. Under such a policy a SPARQL update that a
  graph commits by itself and the commit of a staged load are refused when they touch a shape; `AddTriples`,
  `RemoveTriples` and the coordinated SPARQL update are judged.

## OBDA / virtual graphs — R2RML (MEDULLA-101)

R2RML-style `:TriplesMap` mappings (logicalSource → subject/predicate/object templates) expose a
foreign/relational source (via the MEDULLA-073 `ForeignSource` registry) as a **virtual** RDF graph: SPARQL over
the virtual graph rewrites to an `Op::ForeignScan` against the backing source — no materialization.

## How it's reached

SPARQL is served two ways: the W3C **`/sparql` HTTP endpoint** (`crates/medulla-server-blob/src/sparql_http.rs`, feature
`sparql-http` — GET `?query=`, POST `application/sparql-query`/`application/sparql-update`, content-negotiated
output), and the binary RPC method (`Method::Sparql`) with result-cache + RLS row-filtering. Companion RDF
methods: `AddTriples` (durable, replicated), `GetRdf` (serialization-matrix export), and the validation
methods above. `SERVICE` fan-out obeys the `MEDULLA_SPARQL_SERVICE_ALLOW` SSRF allowlist
(fail-closed by default).

## Reasoning

Loaded ontologies are reasoned over by the OWL 2 EL⁺/RL engine — see the
[ontology lifecycle guide](ontology.md).
</content>

---

**See also:** [Capabilities matrix](../capabilities.md) · [Ontology lifecycle](ontology.md) · [Cypher & Bolt](cypher.md) · [GraphQL](graphql.md) · [GIS / Spatial](gis.md) · [Connecting (per-wire guide)](connecting.md).
