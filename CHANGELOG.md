# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## Added (3.3.6): the reasoning level of a model and the order of a plan

- A model profile can name its reasoning controls: none, on and off, named levels or a token budget
  (MEDULLA-DECISION-ENGINE-R815.1). `Decide` with `route` takes a wish (off, least, most, free or an
  exact value) and answers the model with its one value and the reason (MEDULLA-DECISION-ENGINE-R039.4).
- `Decide` with `run_adjustment` and the attempts of a run answers the one thing that the next attempt
  changes, and the attempt with the best grade (MEDULLA-DECISION-ENGINE-R158.8, MEDULLA-DECISION-ENGINE-R158.9).
- A usage record keeps the wish, the chosen and the used value, the tokens for reasoning and the time
  until the first word; what is not known stays absent (MEDULLA-DECISION-ENGINE-R801.10).
- The answer of a plan carries a start rank for each step and the chosen level of each step that states
  a wish; both are in the plan digest (MEDULLA-DECISION-ENGINE-R134.111.23,
  MEDULLA-DECISION-ENGINE-R134.111.25). A client that verifies the digest itself must know the form
  `eg/task-plan/v4`.
- `WorkflowRegistry` keeps the steps of a workflow with their dependencies, durations and wishes, and
  answers how they run with a number of places (MEDULLA-DECISION-ENGINE-R166.8,
  MEDULLA-DECISION-ENGINE-R134.111.24).
- A step of a plan and of a registered workflow names its agent by id, version and definition digest,
  and whether it changes something. A plan whose agent is absent, changed or stopped is neither answered
  nor bound (MEDULLA-DECISION-ENGINE-R134.111.26, MEDULLA-DECISION-ENGINE-R166.9).
- `Decide` with `task_plan` makes the plan of a registered workflow from its identity
  (MEDULLA-DECISION-ENGINE-R134.111.29). A work item that names a step of a plan in `plan_step` starts only
  as a step of the bound plan with its agent (MEDULLA-DECISION-ENGINE-R134.111.28).
- `Decide` with `task_plan` gives the parts of a task to the agents of the tenant (`agent_query`) and finds
  the registered workflow that answers a question in words (`workflow_query`). Both rank without a trained
  model, say why, and abstain when nothing is near enough or two are equal
  (MEDULLA-DECISION-ENGINE-R134.111.30, MEDULLA-DECISION-ENGINE-R134.111.31).
- The agents that come with connectors take steps: `agent_query` ranks them with the agents of the library, and
  a plan, a workflow and the start of a step name one by the id, version and digest of its template. An id that
  an agent and a template share is refused with `AGENT_AMBIGUOUS` (MEDULLA-DECISION-ENGINE-R134.111.33).
- The bounds of a plan are policy values: 1,000 steps, 256 at once and 4 MiB of prompts by default. The
  answer names them in `limits`; the policy revision is `bounded-explicit-dag-v3`
  (MEDULLA-DECISION-ENGINE-R134.111.27).

## Security (3.3.6): whose class and whose name

A class belongs to the connector whose namespace it is in, whichever pack came first. A pack that declares one
in the namespace of another connector keeps everything else; its state (`refused_classes`) and the log name the
class and its holder (MEDULLA-TYPED-PACKS-R106.26).
A connector may also declare classes in the namespace of its own name outside of `connector/`; a pack that did had
no catalog. The namespaces of the engine's own ontology belong to no connector (MEDULLA-TYPED-PACKS-R106.26).

A connector name that differs from a stored one in letter case only is refused with
`CONNECTOR_PACK_NAME_TAKEN` (MEDULLA-TYPED-PACKS-R106.27).

## Changed (3.3.6): a question over classes goes through the core

The stated edges between classes and between properties of the core vocabulary belong to every default
graph, so `rdfs:subClassOf*` from a connector class reaches every core class above it and answers can hold
more rows than before. Counts of classes, exports and copies are unchanged; `FROM` still names exactly the
graphs that are read. The edges answer a pattern or a path that itself names `rdfs:subClassOf`,
`rdfs:subPropertyOf`, `owl:equivalentClass` or `owl:equivalentProperty`; a predicate that is a variable, also
one bound with `VALUES` or a filter, reads the graphs' own statements alone. The proof of a row names such an edge with the source `core_vocabulary`
(MEDULLA-FEDERATED-QUERY-R767).

## Performance (3.3.6): large RDF imports and incidents

A chunked RDF import no longer holds its whole graph during the commit: the triples are sorted by
subject into files and the rows are built one part at a time. The commit needs about six times the
bytes of the import as free disk and refuses `RDF_STAGE_NO_SPACE` without it. A stage whose commit
a stop of the engine cut off now says after the restart whether its graph was written, and a
commit that began ends whole when its request meets a deadline
(MEDULLA-FEDERATED-QUERY-R747.6, MEDULLA-FEDERATED-QUERY-R747.8).

A request that writes a graph while the transaction of an import runs on it no longer waits for the
whole import: it is refused `GRAPH_IMPORTING` at once, has written nothing and may come again after
the time in the text. Reads go on with the graph of before
(MEDULLA-FEDERATED-QUERY-R747.10).

The steps of a SPARQL query hand their solutions on one by one, so a count, a filter and a limited
query no longer hold all of them. What a step has to hold counts into the new setting
`sparql.read_max_bytes`, 1 GiB at first; a query above it is refused `SPARQL_READ_TOO_LARGE` with the
name of the step (MEDULLA-FEDERATED-QUERY-R768.4).

The readings one call adds to an incident for one series are one `HealthAnomaly` row with all of
them, no longer one row for each reading (MEDULLA-UNIFIED-DATA-PLANE-R760.6).

## Known limitation (3.3.6): what the encryption key covers

`MEDULLA_ENCRYPTION_KEY` seals the values of the graph tables. It does not seal the write journal, which
holds the content of each write, nor names, the audit log, events, views and every other store in the
data directory. Earlier texts promised more than that. Keep the data directory and its copies on an
encrypted disk. The server says so when it starts with a key, and the operations runbook lists every
table (MEDULLA-DURABLE-KERNEL-R960). Sealing every stored value is planned for 3.3.7
(MEDULLA-DURABLE-KERNEL-R961).

## Known limitation (3.3.6): a dashboard shared with a group

A dashboard, its revisions and its lineage nodes are read by the owner and by the persons its grants name.
A grant to a group of the token counts in `DashboardAsset`: a member opens and, with `edit`, saves the
dashboard there, but does not find it by a search, UQL or SPARQL (MEDULLA-IDENTITY-R963). Shares with groups
of the token for every kind of row are planned for 3.3.7 (MEDULLA-IDENTITY-R964).

## Known limitation (3.3.6): e-means on many cores

The `e_means` build of a vector index saves less time the more cores the machine has. With 20,000 vectors
of 128 numbers in 1,024 cells it needs 0.29 times the time of the exact build on 4 cores, 0.45 times on 16
and 0.54 times on 40. The accepted value is 0.5, so a machine with 40 cores misses it. The recall and the
quality of the cells hold on all three (MEDULLA-CLUSTER-R010.2). Less time on one core and the proof with
100,000 vectors are planned for 3.3.7 (MEDULLA-CLUSTER-R010.3).

## Known limitation (3.3.6): an RDF import a policy judges

When the integrity policy of a graph speaks of the content of a chunked import, all of its triples
are judged together in memory. An import that does not fit in the memory budget of the engine
(`MEDULLA_MEMORY_BUDGET`) is refused with `RDF_BODY_TOO_LARGE` before the work starts
(MEDULLA-FEDERATED-QUERY-R747.9). A `merge` counts the triples the graph already holds.

## Performance (3.3.6): questions over many connectors

The joined view of the graphs a question reads is kept for the next question of the same reader, with an
index by predicate, and ends with any write or any change of a right. After a start the graphs are opened and
filtered side by side (MEDULLA-FEDERATED-QUERY-R768, MEDULLA-DURABLE-KERNEL-R086.18).

## Fixed (3.3.6): a read waits for every graph it names

A union, a dataset or a question over the connectors refused `PARTIAL_MATERIALIZATION` when one of the other
graphs had more than one page of rows. The read now waits for them as it waits for its own graph
(MEDULLA-DURABLE-KERNEL-R086.18).

## Changed (3.3.6): a command that is not in the build says so

`medulla-server store-upgrade graph-copy` answers `FEATURE_NOT_IN_BUILD` in a build without that feature, and a
setting that would move data elsewhere refuses the start with the same code. Both say that nothing was written
(MEDULLA-OBJECT-STORAGE-BACKEND-R003.2, MEDULLA-ENGINE-PARITY-R016.1).

## Fixed (3.3.6): a full disk says so, and a removed file holds up nothing

A write to a store that an I/O error closed answers `STORAGE_FAULT_LATCHED` also when it stops at a read of a
stored row; it answered `DURABLE_READ_UNAVAILABLE` or `BUSY`, which ask a client to try
again. A signed read on a full disk answers the same code; it answered `AUTHENTICATION_REQUIRED`
(MEDULLA-DURABLE-KERNEL-R884.1).

The enrichment of a repository index leaves out what was removed since the index was written. Before, one
removed package or symbol held up the enrichment of every later index of that graph
(MEDULLA-REPO-INGEST-R600.3).

The image of a graph that `ToMsgpack` answers and `FromMsgpack` takes carries the rows and no longer the log of
changes, and taking an image leaves the log of the graph as it is (MEDULLA-DURABLE-KERNEL-R064.8).

`GetLedger` needs the scope `admin:ledger` and the administrator capability; the scope `ledger:read` is gone
(MEDULLA-IDENTITY-R760.34).

A transaction over several graphs stores the persons an interaction names (MEDULLA-IDENTITY-R023.18).

## Performance (3.3.6): an idle engine and a loading one do less

The digest of a batch is computed once for its content (MEDULLA-DURABLE-KERNEL-R086.20).
The reasoning projection looks at a graph when something was committed to it, not four times a second
(MEDULLA-DURABLE-KERNEL-R086.19).
Binding an importer no longer waits for the imports of other connectors, and the right to it is asked for
again when its turn comes (MEDULLA-TYPED-PACKS-R106.25).

## Security (3.3.6): an assembly and a coverage question name the tools they read

`AgentAssemble`, `AgentExecutionAnswer` and `CapabilityCoverage` take the servers and tools of the asker in
`tool_set` and refuse `TOOL_SET_REQUIRED` without it, except for the System identity. A tenant with more
than 4,096 components is no longer refused (MEDULLA-DECISION-ENGINE-R134.110.8).

## Security (3.3.6): the address of a resource is stored without its secrets

The user of a host, the values of a query and host paths in the address or the name of a pack member no
longer reach a node id or a label of the catalog, also when they were percent-encoded. `connector_resources`
shows the address without them. A withdrawn resource leaves the catalog reads at once, as tools do
(MEDULLA-TYPED-PACKS-R106.8, MEDULLA-TYPED-PACKS-R106.9).

## Fixed (3.3.6): a table named as a relation of the engine fails no statement

An imported file could bring a table called `connectors` or `nodes`, and every later `SELECT` of its owner
and of an administrator failed. The store refuses such a name from every way into it. A table that has one
already is in no read, and `ALTER TABLE ... RENAME TO` and `DROP TABLE` take it away
(MEDULLA-TYPED-PACKS-R106.17).

## Security (3.3.6): every question that reads tools names them

`UsageGuidance`, a plan over published skills and every question whose candidates are the tools, servers,
prompts, resources or skills of the library answer only within the parameter `tool_set`; without it they
refuse `TOOL_SET_REQUIRED`, except for the System identity. `ToolRelevance` refuses a second parameter,
which could stand for the set of the first (MEDULLA-DECISION-ENGINE-R134.110.8).

## Fixed (3.3.6): an engine with room keeps every graph in memory

Each connector has a graph of its own, and the memory budget counted each as a tenant. The graph of the
real tenant got one part of more than a hundred, left memory every 15 seconds and was loaded again. What
the others leave of the ceiling is now free for it (MEDULLA-DURABLE-KERNEL-R086.17).

## Changed (3.3.6): the store keeps no log of a graph beside its rows

`GetLedger` reads the changes since the start of the engine, as before. The store no longer holds a copy
of them, which halves what a load writes. `ledger` is gone from the answers of a restore and of a
reshard (MEDULLA-DURABLE-KERNEL-R064.8).

## Changed (3.3.6): an idle engine reads no connector

The projection worker looks for due retries after a commit and when the next one is due, no longer twice
a second. A question about the state of a connector no longer reads its tools
(MEDULLA-TYPED-PACKS-R106.22).

## Added (3.3.6): the resources of a connector are assets of the catalog

Each resource of a pack is a `cat:ResourceAsset` with its URI as its name, beside the tools, prompts and
skills. `CatalogRead` takes the kind `ResourceAsset` (MEDULLA-TYPED-PACKS-R106.1,
MEDULLA-TYPED-PACKS-R106.8).

## Added (3.3.6): the connector catalog answers SQL

The relations `connectors`, `connector_tools`, `connector_prompts`, `connector_resources`,
`connector_skills`, `agent_templates` and `agent_template_tools` are read from the records of the packs
as they are when the statement starts. A caller needs `agent:component-read` and sees the rows of its
own tenant. The names are reserved: a table of a user cannot take one of them
(MEDULLA-TYPED-PACKS-R106.17). What a tool costs, does to the outside and needs stands in `cost`, `side_effects`,
`destructive`, `required_scopes` and `requires_capabilities` of `connector_tools`; an empty cell means that its pack
does not say it (MEDULLA-TYPED-PACKS-R106.24).

## Connectors of any size (3.3.6): the catalog is written in parts

A connector whose catalog holds more triples than one write takes was refused with
`CATALOG_BATCH_TOO_LARGE`. Its catalog is now written in parts that take effect together, and a new
pack writes only the assets that changed. For that `cp:packVersion` stands once, on the connector: a
query for the version of a tool goes over `cp:ofConnector`. A pack may hold 32 MiB (it was 16) and its
index as much (MEDULLA-TYPED-PACKS-R106.16, MEDULLA-TYPED-PACKS-R106.19).

`FleetCatalog` `list` no longer refuses a tenant with more than 16,384 rows. Its rows come in the order
of the connector and the id, no longer of the name. The cursor holds `after_id`, `total` and
`snapshot_digest`; `after_name` is gone, and a cursor of an earlier release is not read. A pack that is
too large is refused with the name of its connector, its size and the bound
(MEDULLA-TYPED-PACKS-R106.16).

## Connectors (3.3.6): an address in a description does not cost a connector its catalog

A description that quotes an e-mail address or a path of a host was refused with the whole catalog of
its connector. The catalog now holds the text with `[redacted: host identity]` in its place, and
`ConnectorPack` `Overview` names the texts in `redacted`; the pack keeps what it was sent. A catalog
that is refused for good says in `failed_detail` which tool is the reason (MEDULLA-TYPED-PACKS-R106.8,
MEDULLA-TYPED-PACKS-R106.11).

## Changed (3.3.6): an address of an example is not taken for the address of a person

A text with an address at a name that is reserved for examples (`example.org`, `example.com`,
`example.net` and the endings `.example`, `.invalid`, `.localhost` and `.test`) or with the name of
an image such as `logo@2x.png` is no longer refused by a change envelope. A refusal names the node of
the operation it refuses (MEDULLA-DURABLE-KERNEL-R043.7, MEDULLA-DURABLE-KERNEL-R043.8).

## Component events (3.3.6): one event names up to 256 revisions

Every event of the topic `medulla.agent-component.revision.v1` has a new form, and the old one is not
read. It holds `schema_version`, `tenant_id`, `performing_actor`, `action_actor_scope` and `revisions`,
a list of up to 256 entries with `change`, `component_id`, `kind`, `entry_revision` and
`definition_digest`; the definition itself is no longer in it. Its key names the first revision, and
the events of an import say in the header `revisions` how many there are. A pack import writes one event for every 256
components it changed, so the size of a pack is not bounded by the events it writes. No method shows
the content of these events to a caller (MEDULLA-DECISION-ENGINE-R073.1).

## Agent library (3.3.6): an entry says why an agent takes no new work

The entries of `list` and `get` and the answer of `current` have the optional field
`takes_no_new_work` with `code` (`AGENT_PROMPT_RETIRED` or `AGENT_LIMITS_TIGHTENED`) and `reason`. It
is there when a delegation to the agent would be refused for that; an agent without it takes work
(MEDULLA-TYPED-PACKS-R106.14).

## Tool search (3.3.6): the best tools of an installation of any size

`Decide` with `ToolRelevance` ranks every tool of a tenant, however many there are.
`CATALOG_TOO_LARGE` and the knob `tool_subset.max_tools` are gone. A word index per tenant answers a
question from the lists of its own words, and a question reads the heads of the components alone to
learn whether something changed. `servers` and `tools` in the request name what the asker may see;
the scores and the best `top_k` are those of these tools. The knob `tool_relevance.top_k` is 50 by
default, so the request decides how many it gets (MEDULLA-DECISION-ENGINE-R134.110,
MEDULLA-DECISION-ENGINE-R134.751).

## Tool search (3.3.6): a question about tools names the tools its asker may use

`Decide` with `ToolRelevance`, `LoadSet`, `ProcessPlan` and `CapabilityDesignation` takes the fields
`servers` and `tools`. Only the System identity may leave out both and ask about the whole tenant;
everybody else is refused with `TOOL_SET_REQUIRED`. An empty list names no tool. The answer, its
reasons and its premises name no tool outside the set (MEDULLA-DECISION-ENGINE-R134.110.8).
## Breaking (3.3.6): this release starts with an empty data directory

3.3.6 has a new store format and opens no data directory of 3.3.5 or earlier. There is no upgrade in
place, and no export from 3.3.5 with an import into 3.3.6 that we have tested.

- **What you see:** the server ends at the start with `STORE_FORMAT_TOO_OLD` and names the stores.
  `medulla-server store-upgrade inspect <data-dir>` gives the same answer without a start. Every store
  file stays as it was, and the release that wrote the directory still opens it.
- **What to do:** give 3.3.6 an empty data directory and load the data again from its sources. Keep the
  old directory, and the earlier release for reading it, as long as you need the data. Without a second
  source for the data, stay on the earlier release.
- `STORE_FORMAT_TOO_OLD` stands for a store that says it has an earlier format, never for damage. A
  damaged store of 3.3.6 has another code: restore it from a backup, do not start with an empty directory.
- A backup bundle of 3.3.5 or earlier is refused in the same way, and a restore from it changes nothing.
  A bundle of an earlier store format is refused at restore with `STORE_FORMAT_TOO_OLD` and restores
  nothing; the five migration files this line deleted were content steps or a relocated key helper, not
  the bring-up machinery, which survives but is gated by the format number — bringing earlier bundles
  up is deferred to 3.3.7 by owner decision. The five files: the four content passes deleted with the
  abolition of content upgrade (`crates/medulla-h-admin-content/src/namespace_migration.rs`,
  `crates/medulla-h-admin/src/connector_pack_projection/worker/importer_migration.rs`,
  `crates/medulla-persistence-catalog-ledgers/src/connector_pack/importer_migration.rs`,
  `crates/medulla-persistence-ops/src/store_upgrade/owner_record.rs`), and the one key helper relocated
  into the surviving upgrade code (`crates/medulla-persistence-ops/src/store_upgrade/at_rest.rs`; its
  `row_cipher` moved verbatim into `crates/medulla-persistence-shardops/src/store_copy_upgrade.rs`).
- Later releases carry the format of 3.3.6 over (MEDULLA-DURABLE-KERNEL-R070.10).
- An identity store copied from an earlier build can still hold its delegations inside the
  authorization image. The engine refuses to open it with `RBAC_DELEGATIONS_IN_IMAGE` and leaves it
  unchanged (MEDULLA-IDENTITY-R742.4). It stands beside the break above, which refuses every
  directory of 3.3.5 or earlier in any case.

## Security (3.3.6): the right to share, the right to administer and the login of an open connection

- `ListPathGrants` refuses `ACCESS_DENIED` for a repository its caller may not read, where it
  answered an empty list before; a listing that names no repository leaves out the grants on the
  repositories the caller may not read. `SetPathGrant` needs the administrator capability, the
  right a grant on the graph itself needs, for a grant and for a removal (MEDULLA-SCM-R007.2). A
  client keyed on the old empty-list answer now sees a refusal.
- Whether a request may administer is decided once at the request boundary, of both the token scope
  and the stored capability. The refusal keeps the stable code `ACCESS_DENIED` and adds
  `ADMIN_RIGHT_MISSING`, which names the half that is missing: the token has no administrator scope,
  or the person has no administrator capability in the engine (MEDULLA-IDENTITY-R945). Clients
  keying on the `ACCESS_DENIED` text see the new suffix after it. Health names the graphs its
  caller may read, the readiness probe names none, and the resource page shows every graph only to
  an administrator (MEDULLA-IDENTITY-R779.4, MEDULLA-OBSERVE-R007.8).
- An open SQL or Bolt connection ends with its login. Each listener remembers the login a
  connection signed in with and asks before every statement whether it still stands. A login that
  was revoked, or whose principal was disabled, runs no statement and commits nothing more; a
  connection that waits is told the reason and closed (MEDULLA-IDENTITY-R789.1). A long-lived SQL
  client can be cut mid-use where it previously ran to completion.

## Security (3.3.6): only the roles of named clients count

The roles of every client in a token no longer count: the realm roles always count, and the roles
of the clients `MEDULLA_OIDC_ROLE_CLIENTS` names. Without the setting, the roles of the client
named like the audience count. A role held in another service opens nothing in the engine any
more. A deployment whose role-holding client is not named like the audience sets
`MEDULLA_OIDC_ROLE_CLIENTS`; docs/deployment.md documents it (MEDULLA-IDENTITY-R001.2).

## Security (3.3.6): every graph a request names is asked at one door

Many methods opened a graph a field named, and some the graph they were addressed to, without
asking whether the caller has a share in it; a foreign graph and a graph nobody created were
refused in different words, which told that the graph exists. The request boundary now asks once,
before anything opens, reads or proposes, and a graph the caller may not read is refused in the
words of a graph of others, whether it exists or not. Statements, change envelopes and decisions
ask the right to the graphs inside them: a decision asks the right to every graph its free text
names, and a graph nobody created is refused in the words of a graph of others unless the caller
may create it. SQL, Bolt and GraphQL subscriptions ask the right to a graph before they open it,
in the words of the request boundary; the code of their refusals stays. A path grant narrows the
right to a graph and no longer replaces it (MEDULLA-IDENTITY-R779.3).

## Changed (3.3.6): every query, statement and mining job has a limit of its size and its work

A text is measured before a parser sees it: its length, how deeply it nests and how long its
chains are; a finished tree is counted without recursion before it is planned. A query above a
limit is refused `QUERY_TOO_COMPLEX`, which names the number, the limit and the setting. The
dearer graph algorithms and the mining methods have a limit of steps and of memory from the
configuration: the refusal is `ALGORITHM_LIMIT_EXCEEDED` and names both, and a mining job ends
`work_limit_exceeded`. Requests are limited before the sign-in is checked
(MEDULLA-FEDERATED-QUERY-R769, MEDULLA-FEDERATED-QUERY-R770, MEDULLA-IDENTITY-R760.44). The new
settings `query.nesting_limit`, `query.chain_limit`, `mining.steps`, `mining.memory_bytes`,
`graph.algorithm_rounds`, `graph.path_steps`, `graph.pattern_matches`, `graph.pattern_nodes`,
`graph.pattern_steps`, `wire.sign_in_connections`, `wire.sign_in_timeout_ms`,
`control_lease.question_max_secs` and `decision_log.rows_in_memory` bound them, each with a
default and a bound; the contract table lists them all.

## Changed (3.3.6): the engine finishes the commits a stop left half written

A write over several graphs or stores, a transaction, a SPARQL update over several graphs, a SQL
commit over rows and nodes or a curation proposal, is judged and sealed before its first part, and
the seal names its caller. When the process stops between two parts, or a part is refused, the
engine finishes exactly the sealed plan for that caller: at its next start, before any listener
opens, and in a sweep while it runs. The caller needs to do nothing; a repeat gets the same answer.
A write the engine cannot finish ends after its attempts: its receipt names the parts written and
the parts missing, `AuditList` lists it under `receipt.refused`, and every repeat answers the same
refusal. The settings `receipt.sweep_secs`, `receipt.page`, `receipt.attempts`,
`receipt.attempt_secs` and `receipt.keep_unwritten_secs` bound the sweep
(MEDULLA-DURABLE-KERNEL-R034.2).

---

## Security (3.3.6): an answer made from rows holds only what its caller may read

These methods answer from the rows their caller may read; private rows of others, rows with a marking
the caller lacks and records their source closes take no part: `ContextCompile`, `CorpusRetrieve`,
`EncodedDocumentSearch`, `ArgumentMapGet`, `ArgumentMapEvaluate`, `EpistemicStatus`, `WhatChanged`,
`MaterializationStatus`, `StaleMaterializations`, `RecomputeMaterialization`, `GraphSchemaClasses`,
`KnowledgeStream` and `ExplainBelief` at every disclosure level. An explanation counts the premises
its caller may not read and names none. `Decide` reads rows for its caller in the same way, and no
marked row enters a decision (MEDULLA-IDENTITY-R944).

The source of a record decides first who reads it, before the scope the record names. An ingest
compares a document only with documents its sender may read (MEDULLA-IDENTITY-R944).

The rights of a request are judged when it is admitted. A write of a graph, a key-value, a blob, a time
series or an SQL table and a new statechart instance ask for them again when it is their turn: a caller that
lost a role, a team, a grant or an elevation while its write waited gets `WRITE_CONFLICT` with the right that is gone
and the steps that are stored, or `ACCESS_DENIED` when it no longer writes the graph; a revoked delegation
gives `DELEGATION_INVALID` (MEDULLA-IDENTITY-R760.29).

A commit to one of these stores says whose work it is: a request, the engine's own work by its name, or the S3 service or the
KV cache, which know their callers by one configured credential. A commit that says none of these is
refused with `INTERNAL` and logged (MEDULLA-IDENTITY-R760.29).

A graph with a query policy answers a caller the policy binds only in ways that apply it: `Uql` as
`EXPLAIN` or the plain run of one pipeline, `UnifiedQuery`, `NlQuery`, `Sql` as one plain `SELECT` from
one table, `KnowledgeStream` of the families `sql` and `cross_modal`, and `Sparql` where only shapes
bind. Of several masks on a column the one that shows least counts. Every other method that uses rows
refuses with `POLICY_REWRITE_UNSUPPORTED_QUERY`: Cypher, GraphQL, the PostgreSQL, MySQL, TDS and Bolt
protocols, SPARQL over HTTP, `RetrievalRound`, `BookmarkRelations`, the reads of single rows, mining,
exports and transactions among them. A row filter exempts nobody yet, and a policy that cannot be read
refuses everybody: its answer tells the code, and the log tells the record. The `System` identity passes
that refusal; a graph without a policy is not concerned. A mask exempts a principal by its exact name,
not by a role or a group. An `EXPLAIN` a policy binds shows the plan as written, without estimates;
`Metrics` refuses, and `ListGraphs` leaves out the counts of such a graph. A `partial` mask keeps the
last four characters. When the server stops, a read another protocol or listener serves at that moment
may be missing in the audit log. The matches of a pattern that an operator sends to a broker exchange
(`MEDULLA_CEP_BROKER_EXCHANGE`) are not judged by the policies: they carry attributes of rows of every graph to
readers who need not be administrators, and a policy written later does not stop them. The log says so once
(MEDULLA-FEDERATED-QUERY-R706.13).

Only the System identity writes a query policy, and only the review of a classification claim or the
System identity writes a promoted one (MEDULLA-IDENTITY-R760.8). A landing policy, a gate verdict,
the mode of a project and a delivery are written only by their own operations, which ask for `lifecycle:write`, and an approval or
a review of a change only by the ingest of its source; a client that wrote one as a plain node uses
`LandingPolicyPut`, `RecordGateVerdict` or `SourceIngest` (MEDULLA-IDENTITY-R760.24). The settings of a
company or a team and a detector of sensitive data are written by an administrator; a person writes the own
settings (MEDULLA-IDENTITY-R760.25). `merge_arming` counts an owner approval and a review only when the agent
brought them in that the landing policy names as `approval_source`; a policy without one arms no merge
(MEDULLA-SDLC-R019.10). The approver of a landing policy and of a project mode is the caller itself: another
name in the request is refused. A service or an agent approves only when it is an administrator; an agent
that acts under the principal of a person counts as that person (MEDULLA-SCM-R008, MEDULLA-SDLC-R012.8). The
same holds for the `reviewer` of `ProposalDecide`, which is stored as the principal of the caller
(MEDULLA-SDLC-R017.6). A proposal, the lease and the effects of an assignment are written by their operations, a
changeset of a proposal and a connector by the ingest of their source, and nobody writes the state of a
proposal or of a project mode past its state machine (MEDULLA-IDENTITY-R760.24). No plain write makes or changes a
work item, or a row under an id that starts with `work-item:`; use the operations on work items.

The row filters of a query policy bind every scan of a plan, wherever it stands, and are judged before
anything the caller asks, so an error, a sort or an
assertion tells nothing of a hidden row; a row filter is one plain condition on one row. A statement that
a policy binds may use a fixed list of functions and forms and refuses others. `SELECT ID, EMAIL` in
another case than the column is masked like `SELECT id, email`. A branch keeps the policies of its graph
(MEDULLA-FEDERATED-QUERY-R706.3, MEDULLA-FEDERATED-QUERY-R706.13).

The properties of a node and an edge are one map, for every writer: a write without sign-in that brought
another form was stored and is refused now with `INVALID_ARGUMENT`. A caller of `nodes.add`,
`nodes.create_if_absent` or `edges.add` that passed the properties as a JSON text passes a mapping instead
(MEDULLA-UNIFIED-DATA-PLANE-R798.4).

`KnowledgeStream` gives the result of a
job to those who may read the job. A shared key-value entry needs the right to the graph it is shared
in, and a schedule whose row its owner closes is not found by anybody else. The tile routes of the
development viewer bind to a loopback address only.

---

On an instance without sign-in the owner is the System identity. A program that the host sends with a name
of its own is judged by that name, also for governance records, connector packs and the owners of rows. A
request without a name is the owner's: the host sends the name with every request of a program
(MEDULLA-IDENTITY-R760.8, MEDULLA-IDENTITY-R003.9).

Work that the engine does later, a window of a schedule, an impact watch and the catalog of a connector pack,
runs as the one who asked for it and with the rights it has at that moment, without sign-in too. A record
that does not say who asked is refused by name and noted in the log
(MEDULLA-IDENTITY-R761.1.3, MEDULLA-TYPED-PACKS-R106.8).

The clean-up of an unfinished bundle import acts for the one who imports. It judges each graph by itself and
deletes only one that this import marked and its importer may delete at that moment; it names every other one
with the reason on the record of the import. An import that had written everything is finished instead,
also when its last step was refused, and is never deleted
(MEDULLA-DURABLE-KERNEL-R877.3).

## Security (3.3.6): the prompt of a connector pack starts agents with its present limits only

A new pack may give a prompt more limits. Only the present revision of its agent template starts an agent
now, also inside a graph: an earlier one is refused with `TEMPLATE_NOT_STARTABLE`. An agent that was made of
an earlier, looser one takes no new work until it is made of its template again; its delegation is refused
with `AGENT_LIMITS_TIGHTENED`. The answer of the import warns with `TEMPLATE_TIGHTENED`, and with
`TEMPLATE_BLOCKED` when a prompt has a word the engine does not know. A retirement whose agents could not be
listed is a success with `agents_unlisted` (MEDULLA-TYPED-PACKS-R106.14).

## Changed (3.3.6): the policy of the repository enrichment is read at the start

`MEDULLA_REPOSITORY_ENRICHMENT_*` is read once when the server starts and applies to the indexes that are
committed after that. Before, a changed setting applied to the next index. The settings are listed in
[Deployment](docs/deployment.md) (MEDULLA-INCREMENTAL-VIEWS-R018.8).

## Added (3.3.6): a backup holds the files, and a restored engine waits for its release

- **After a restore the engine is held.** It fires no schedule, delivers no outbox row and hands out no
  work (`ENGINE_HELD`) until an administrator releases it with the new operation `ReleaseHold`; reads
  and writes work. Without `execute` the operation says what waits. `Health` and `/readyz` list the hold
  as `engine_hold` (MEDULLA-DURABLE-KERNEL-R862.20, MEDULLA-DURABLE-KERNEL-R862.21).
- **The data directory has a new file, `ENGINE_STATE.json`.** It says whether the engine serves, is held,
  was released or was retired. The first start writes it. A graph store of this release without the
  file is held, so copy the whole data directory (MEDULLA-DURABLE-KERNEL-R862.20).
- **A backup holds more:** files, objects of the S3 service, time series, statecharts and the scheduler
  policy. The manifest has format 6 and gives every store one state. The manifest names the state of the bundle, and only a `sealed` one restores
  (`BUNDLE_INCOMPLETE`). The analytics jobs are not in a bundle, and the answers say so
  (MEDULLA-DURABLE-KERNEL-R862.17, MEDULLA-DURABLE-KERNEL-R862.18, MEDULLA-DURABLE-KERNEL-R862.23).
- `Backup` and `Restore` answer with the new fields `stores`, `notices` and `dangling_references`. A
  bundle whose records name files it lacks is refused; `allow_dangling` restores it and counts them
  (MEDULLA-DURABLE-KERNEL-R862.19).
- `BlobGc` is refused with `BACKUP_RUNNING` while a backup runs.
- `store-upgrade rebind` holds a copied data directory. With `--retire-source` the source is retired,
  and the engine at the new place works at once. With `--snapshot` it also holds a snapshot of a volume,
  whose files can look as if they were not copied (MEDULLA-DURABLE-KERNEL-R862.22).

---

## Fixed (3.3.6): refusals, deletes, imports and sources

- A row filter of a `QueryPolicy` is part of the source of a UQL pipeline or a plan, and is read as the same
  condition as in SQL: `<>`, `IN`, `NOT` and `IS NULL` work there too, `id` is the id of the node, and whole
  numbers compare exactly. While a policy binds the caller, a condition that fails on a stored value refuses
  with a text that does not quote it (MEDULLA-FEDERATED-QUERY-R706.13).
- A row filter is checked when its policy is stored, whichever call writes it. One that cannot be read is refused, and so is a column
  that no row and no schema of the graph knows (`POLICY_NAME_UNKNOWN`). Names are compared exactly as they are
  written: before, `tenantId IS NULL` was read as `tenantid` in SQL and showed every row
  (MEDULLA-FEDERATED-QUERY-R706.13).
- A full disk or another I/O error of a store turns the engine not ready also when a step before the commit meets
  it, and every answer to it names `STORAGE_FAULT_LATCHED`. Before, such a write answered with an internal error,
  the engine stayed ready, and taking the write back could end the thread that writes
  (MEDULLA-DURABLE-KERNEL-R884.1).
- `--auth-mode none` starts on an empty folder and on one where the first start was cut off at any step
  (MEDULLA-IDENTITY-R003.1).
- The rows a write is judged by are one read of the store. A large RDF commit opened the store again for every
  row, while the graph was locked (MEDULLA-FEDERATED-QUERY-R747.6).
- `Vf2SubgraphMatch` finds edges again when the pattern edge was stored in a graph: the time the engine stamps
  on it is no condition.
- One table of a Hive metastore whose files lie outside the allowed folders no longer stops the discovery of the
  others; a query of it is refused (MEDULLA-UNIFIED-DATA-PLANE-R038.4.3).
- `EXPLAIN` tells the tag of a row filter and no longer its condition (MEDULLA-FEDERATED-QUERY-R706.5).
- A condition of a UQL text or a plan meets only the rows its step was given. Before, `WHERE zip > 5` behind a
  `MATCH` was tried on every node of the graph: a text that is no number in a node of another label refused
  the query, with that text in the message (MEDULLA-FEDERATED-QUERY-R706.13).
- A query whose earlier step left no rows answers no rows. Before, a `WHERE`, `AS OF`, `REASON`, `FOREIGN
  SCAN ... JOIN` or belief step behind an empty one read the whole graph again: `MATCH (:Doc) |> LIMIT 0
  |> WHERE year > 0` answered every matching node, of any label. The same holds for incremental views. A
  query that put a `MATCH` of no rows in front to make the next step read the graph begins with that step now
  (MEDULLA-FEDERATED-QUERY-R022):

  | Before | Now |
  |---|---|
  | `MATCH (:NoSuchLabel) \|> REASON <http://ex/Device>` | `REASON <http://ex/Device>` |
  | `MATCH (:NoSuchLabel) \|> AS OF @1700000000` | `AS OF @1700000000` |
  | `MATCH (:NoSuchLabel) \|> WHERE year > 2020` | `WHERE year > 2020` |
  | `MATCH (:NoSuchLabel) \|> EVIDENCE FOR 'c1'` | `EVIDENCE FOR 'c1'` |

  The other belief steps and `FOREIGN SCAN 'x' JOIN` follow the same form. `WHERE` and `AS OF` as the only step
  of a query are answered; they were refused with `QUERY_UNSCOPABLE`.
- `System` and an administrator can import the image of a graph with rows of several owners again; each
  row keeps its owner (MEDULLA-IDENTITY-R760.6).
- A deletion that is refused because the graph holds a governance record no longer takes the grants of
  the graph away (MEDULLA-IDENTITY-R778).
- No statement adds an edge to a media record, also not one of `System` (MEDULLA-IDENTITY-R760.10).
- An edge index without a name or a property is refused before it is stored. Before, it blocked every
  edge index of its graph (MEDULLA-FEDERATED-QUERY-R009).
- A source record or a conversation that is sent again adds no second copy of its links, so
  `TranscriptRead` answers each message once (MEDULLA-INGEST-WORKER-R003.15).
- A mining call whose plan reads a SQL source answers; before, it never did. A mining call and a
  transcript now name the refusal of their source or memory instead of `INTERNAL`.
- An HTTP source that answers with an error status is told apart from one that cannot be reached.
- An answer that is derived from a node becomes stale when the node changes, also when a second edge,
  such as `SUPPORTS`, links the same two nodes (MEDULLA-INCREMENTAL-VIEWS-R016).
- An answer derived from a run becomes stale when the run ends, and one derived from a row that was only
  just written is not missed (MEDULLA-INCREMENTAL-VIEWS-R018).
- From this release on, a request that is repeated under its idempotency key after an upgrade returns the
  first answer: neither the method catalog of a version nor the events the engine adds count as part of the
  request (MEDULLA-DURABLE-KERNEL-R909, MEDULLA-DURABLE-KERNEL-R909.1).
- A stop and a start after a kill read a large store several times faster: the scan decodes each batch
  once instead of five times and uses up to four threads (MEDULLA-DURABLE-KERNEL-R006.11).
- A graph that is created again under the name of a deleted one no longer reports the derived answers of
  the old one as its own (MEDULLA-INCREMENTAL-VIEWS-R018).
- A work item that cannot be submitted answers `INVALID_ARGUMENT` with the reason instead of
  `INTERNAL` (MEDULLA-IDENTITY-R763.5).
- The status of an analytical job names the graph version it read, `read_snapshot_version`
  (MEDULLA-FEDERATED-QUERY-R731.1).
- The lease under which a schedule fired is stored with its tick (MEDULLA-PLACEMENT-R751.753).
- A tenant graph names the same owner after a restore from an object-store root, after a snapshot of the
  cluster and after a member loads it again (MEDULLA-IDENTITY-R765.9).
- A graph that was deleted and created again by another tenant is restored from an object-store root for
  its new owner, and a root never replaces a local graph of another owner (MEDULLA-IDENTITY-R765.9).
- A graph has the type and the owner it was created with: no start, no restore and no store command
  changes them, and the name of a graph gives nobody access (MEDULLA-IDENTITY-R765.2).
- **Every name that begins with `tenant__` is kept for the graphs of the tenant it stands for.**
  `CreateGraph` answers `RESERVED_GRAPH_NAME` when the tenant of the caller is another one, or when the
  graph type is not `Tenant`; so do a bundle import and a SPARQL update that makes a new graph. The name
  of the graph of a branch, `<graph>~branch~<id>`, is kept for the engine, and `__control__` for an
  identity with Admin on it, with the type `Global` (MEDULLA-IDENTITY-R765.13).
- **Build the name of a tenant's graph with `medulla.tenant_graph_name(tenant, base)`** and send the type
  `Tenant`. Letters and digits of the id stay, every other character is written as `-` and hexadecimal
  digits, so two tenants never share a name: `acme` stays `acme`, `a_b` is `a-5fb`
  (MEDULLA-IDENTITY-R765.11).
- A bundle import under the name of a graph of the own tenant makes a graph of that tenant, with the type
  `Tenant`, and needs the scope `graph:admin` (MEDULLA-IDENTITY-R765.13).
- Retention, the sweep of a source, the trust flag, the merge of a branch and the removal of a document
  commit only on the rows they were planned on: a legal hold, a share or a new delivery that arrives in
  between is respected. A merge or a flag plans again up to three times and then answers `WRITE_CONFLICT`.
  This compares rows, not edges, and holds on one server without replication
  (MEDULLA-DURABLE-KERNEL-R956, MEDULLA-INGEST-WORKER-R903.7).
- A merge where both sides changed a row works in every tenant: the engine publishes the feature schema of
  the conflict family with the first conflict of the tenant. Before, such a merge was refused until somebody
  published it. If it can not be published, the merge answers `CONFLICT_SCHEMA_MISSING` and changes no row
  (MEDULLA-BRANCH-MERGE-R005).
- `medulla-server identity-mode set --to local` counts, before it converts, the graph rows that stay
  private to the local person, and names the call that makes the process identity of the host the System
  identity of the engine. Without `--confirm` it changes no row and reads no password
  (MEDULLA-IDENTITY-R003.7).
- **An identity operation that administers, brokers, provisions or sets up needs a standing beside the
  scope in the token**: a role of the identity store that gives the scope, the System identity, or Admin
  on the engine. A host registers its broker as a service principal before people sign in. Without a
  standing the answer is `IDENTITY_NOT_AUTHORIZED` (MEDULLA-IDENTITY-R765.12).
- No identity operation takes the last active administrator away, a directory sync included; the answer
  is `IDENTITY_PRECONDITION_FAILED` (MEDULLA-IDENTITY-R765.12).
- The settings of an identity provider take no secret: `config_json` with one is refused by the name of
  the field. Name the secret in `secret_ref` (MEDULLA-IDENTITY-R765.14).
- The server does not start with a tenant name that the engine keeps for itself, such as `__shard__`,
  and refuses it in a request (MEDULLA-IDENTITY-R777).
- A held engine leaves a configured object root and a bucket with file content alone. Its release is
  refused with `OBJECT_PUBLISH_STALE` when another engine wrote to the object root since the copy, and
  the commits of two engines never mix there (MEDULLA-DURABLE-KERNEL-R862.26).
- A commit to an object root lands again after one that stopped before its last step. Before, the graph
  took no more writes (MEDULLA-OBJECT-STORAGE-BACKEND-R003).
- A restored, copied or resharded graph can always be moved again. Before, the next move could be refused
  with `graft source carries a marker for a different authority or destination` when the file system
  gave its file the number of a removed one (MEDULLA-DURABLE-KERNEL-R862.4).
- Schedules and queued jobs from before a start go on by themselves; no job request is needed first
  (MEDULLA-DURABLE-KERNEL-R862.24).
- A one-shot schedule whose time is over is refused with `INVALID_SCHEDULE`, and one whose time passes
  while it is stored fires once (MEDULLA-PLACEMENT-R751.754, MEDULLA-PLACEMENT-R751.757).
- `ClusterMembers` answers on a single engine with `--auth-mode none` (MEDULLA-IDENTITY-R003.10).
- A staged load into `__commons__` is read at once; before, its rows showed only after the next other
  write of the graph (MEDULLA-FEDERATED-QUERY-R747).
- An idle graph leaves memory again: a worker of the engine held every graph nearly all the time
  (MEDULLA-DURABLE-KERNEL-R086.2).
- The delegation of an agent run names up to 512 operations, before 64
  (MEDULLA-IDENTITY-R742).
- An identity write costs the same however many delegations are kept: each stands in a row of
  its own. One that ended a day ago does not count against the limit any more, and its id is
  never used again (MEDULLA-IDENTITY-R742.4).
- A work item that names a delegation without a record is refused with `DELEGATION_INVALID`
  (MEDULLA-IDENTITY-R742).

---

## Changed (3.3.6): the Python client loads what a program uses

`import medulla` no longer loads the 27 service modules; a name loads when it is first used. All
public names, imports and types stay as they are (MEDULLA-CONTRACT-R120).

## Changed (3.3.6): connector packs and catalog writes take less time

The engine composes the core ontology once and checks each pack against it. A pack that the kept core
does not accept is composed as a whole, so every verdict, violation, budget and policy digest stays the
same (MEDULLA-TYPED-PACKS-R051.3). The import of a pack and its projection share one composition
(MEDULLA-TYPED-PACKS-R051.1). A slow pack no longer holds back the projection of the others
(MEDULLA-TYPED-PACKS-R096.4).

An RDF write of a change envelope judges the rows it touches or reads, not every row of the graph. Its
cost follows the write (MEDULLA-IDENTITY-R760.22). A text piece with a marking or a tenant of its own
is now withheld by its own id as well, as in a query.

---

The Python client computes the digest of each entry of a pack once for each import and no longer three
times (MEDULLA-TYPED-PACKS-R001.5).

## Fixed (3.3.6): a large tenant is answered like a small one

- The lists of leases, work items and gaps read an index and no longer the whole graph. In every paged list a page is
  full or the last one, and a cursor is there exactly when more follows. `CapacityStatus` pages its cells
  (`cells_cursor`, `next_cells_cursor`) (MEDULLA-DURABLE-KERNEL-R028.10, MEDULLA-DURABLE-KERNEL-R028.11).
- A graph that lacks entries of its index gets them while it opens and answers `PARTIAL_MATERIALIZATION` until then
  (MEDULLA-DURABLE-KERNEL-R028.2.3).
- The guardrails of a tenant are read whatever number of components it holds; `GUARDRAIL_SCOPE_TOO_LARGE` is gone.
  `GuardrailEntailment` has schema version 2 and says in `judgement` whether rules apply, none applies, or the task
  could not be judged (MEDULLA-DECISION-ENGINE-R127.2.1, MEDULLA-DECISION-ENGINE-R127.2.2).
- When more than 64 components match an assembly, a rank catalog or a choice of a connector tool by its head, the best
  64 are decided over, and the record says in `candidate_cut` how many matched. Every other question with more than 64
  options is refused with `CANDIDATE_SET_TOO_LARGE`, as before. An assembly that a profile or the system prompt
  narrowed can be committed; its record says in `narrowed_from` what matched (MEDULLA-DECISION-ENGINE-R065.1).

## Fixed (3.3.6): finished work costs nothing and never stops new work

- A new WorkItem was refused once its graph held more than 50,000 nodes of any kind. The bound of a
  tenant now counts its open items only, and neither a submit nor a claim reads the other nodes
  (MEDULLA-DURABLE-KERNEL-R028.2.3).
- A new capacity lease was refused once 4,096 leases had been issued in a graph. The bound now counts
  the leases that hold or wait for capacity. A request beyond it is refused as `CAPACITY_LEASES_FULL`,
  which is worth repeating; a release and a sweep always work (MEDULLA-PLACEMENT-R786.13).
- One node whose stored value is no property map made every later submit of a WorkItem in its graph fail
  as `INTERNAL`. Such a node no longer matters. A damaged WorkItem or capacity lease is refused as
  `STORED_ROW_UNREADABLE`, with the operation that ends it. The id of a damaged WorkItem is in the log of
  the server, that of a lease in the answer (MEDULLA-DURABLE-KERNEL-R028.2.3, MEDULLA-PLACEMENT-R786.13).
- An administrator ends a damaged capacity lease with `RevokeCapacity` and its id. Its place is free once
  the last damaged lease of the graph has ended. `CapacityStatus` shows the other leases and names the
  damaged ones. A damaged row of a resource reservation, a disk policy, a development lane or a claim
  capability is refused as `STORED_ROW_UNREADABLE` with its graph and id (MEDULLA-PLACEMENT-R786.13).
- The approval of a live source ends when anything it covers changes, and stays ended until an operator
  puts a document that states it in place again (MEDULLA-SRC-AUTH-R003.8).
- A projection that applied never turns into a failed one, and a catalog that fails no longer refuses
  `AttachPack` of its pack (MEDULLA-TYPED-PACKS-R096.2).
- `ConnectorPack.overview` answers `withdrawn` for a catalog that left the graph because nobody may import
  the pack (MEDULLA-TYPED-PACKS-R106.10).
- A held breaking release stays visible after another one superseded it, in `held_releases` of
  `ConnectorPack.status` with `full`. Applying its change request then answers `PACK_PLAN_STALE`; before,
  it answered success and installed nothing (MEDULLA-TYPED-PACKS-R107.2,
  MEDULLA-TYPED-PACKS-R107.6).
- Rejecting the change request of a held release ends the hold with the reason, and the same release is
  refused with `CONTRACT_BREAK_REJECTED` afterwards. `Stewardship.review` takes a `reason`
  (MEDULLA-TYPED-PACKS-R107.4).
- The change request of a held pack release is opened by who may import packs, and is the only one that
  decides it: a request in another graph, or a refused review, neither installs nor rejects the release.
  Only an administrator names the stewards of a pack (MEDULLA-TYPED-PACKS-R107.7).
- `Stewardship.open_change_request` refuses a scope that does not hold the target, and the asset and the
  scheme of the target count even when the request does not name them (MEDULLA-TYPED-PACKS-R802.9).
- Shapes that select their nodes with `sh:target` are refused by name; they were accepted and never
  checked (MEDULLA-UNIFIED-DATA-PLANE-R794.4).
- A policy with `inferences` uses no stored derived fact while the reasoning projection is behind the graph.
  A write that needs one is refused with the retryable code `ENTAILMENTS_BEHIND`
  (MEDULLA-UNIFIED-DATA-PLANE-R796.3).
- A new or cleared graph no longer refuses guarded writes as stale after the first sweep of the capacity
  leases (MEDULLA-DURABLE-KERNEL-R031.5).
- A finished work item no longer makes the reasoning projection read the whole graph again, and the downtime
  tick reads the job types and what they point to. A job type is found by its stored `type`; one that is a
  `JobType` only by a derived class is no longer picked up (MEDULLA-INCREMENTAL-VIEWS-R018).
- SPARQL updates, batches over several graphs and transactions of different writers no longer refuse each
  other with `INTERNAL` when they touch different graphs (MEDULLA-DURABLE-KERNEL-R068.7).
- A large pack import that waits for its tenant no longer holds up the imports of other tenants
  (MEDULLA-TYPED-PACKS-R041.6).
- The reasoning projection of a graph whose rows another process still held repeated the same refused
  write twice a second. It now rebuilds once and waits until the rows are free
  (MEDULLA-FEDERATED-QUERY-R004).

A pack, a seed or a crosswalk that names a retired address no translation knows is refused, and the
refusal names the address. A seed that names a retired address is refused as `SEED_INVALID` and is told
the current one, also where it was refused as `SEED_BULK_DATA` before (MEDULLA-TYPED-PACKS-R105.10.6).

---

## Changed (3.3.6): the server ships without symbols, and a crash names its place

The server in the wheel holds no symbol table, as in 3.3.5. When a thread panics, a Linux server now
prints one more line, `crash trace of build-id <id>: <offset> ...`. `scripts/symbolize.sh` turns it
into functions and source lines with the symbol file of the release, which is attached to the GitHub
release (MEDULLA-CONTRACT-R060.6, MEDULLA-CONTRACT-R060.7).

---

## Fixed (3.3.6): an edge index or a decay sweep no longer blocks its graph

After an edge index was created, refreshed or dropped, every later checked write of that graph was
refused `SERVING_PROJECTION_AHEAD`, until another write moved the stored version up. The periodic
decay sweep, off by default, did the same. Both now leave the version of the graph as it is stored
(MEDULLA-DURABLE-KERNEL-R031.6).

---

## Fixed (3.3.6): a query lists what the tenant tree shares

A query with `Uql`, `UnifiedQuery` or `Sql` left out the rows of a parent tenant that shares its graph
when `System` had written the link between the two tenants, while a read by id showed them. Every read
now decides by the same tenants (MEDULLA-IDENTITY-R727.1).

---

## Fixed (3.3.6): several persons share a queue, a stream and a finance record

The rows of a queue or a stream and the finance records of a tenant name no owner, so every writer of
the graph may use them, as in 3.3.5. The same holds for a workflow registration, a schema boundary, an
assistant profile, a document set, a harness edit and the rows of a domain pack.

New: only the queue and stream operations write the rows of a queue, and only the finance operations
write an id `finance:<class>:<id>` of their records; any other write under such an id is refused
`ACCESS_DENIED`. A row that only carries the label of a message or binding is not taken for one. A
replacement of a row that leaves out an access key keeps the stored one; a replacement that names
another owner or other readers is refused as before (MEDULLA-IDENTITY-R760.4,
MEDULLA-IDENTITY-R760.17).

What a caller writes always names the caller as its owner. Before, a row that a statement or an RDF
write created with a `tenant` property got no owner, and its writer could not read it. A domain pack
may no longer name the property `tenant` or one that starts with `_`, and it changes no row of another
pack (MEDULLA-IDENTITY-R760.18).

---

## Fixed (3.3.6): of several competing writers one wins

Two writers that sent a finance record, an order proposal or an architecture model with the same
expected version at the same moment could both be answered as stored, and one of the two was lost.
Each of these operations now checks and stores in one step (MEDULLA-DURABLE-KERNEL-R948).

---

## Fixed (3.3.6): the refusal of a malformed request names its code

About sixty methods answered some malformed requests `INTERNAL` without a reason. They now answer
with a code of their own contract, mostly `INVALID_ARGUMENT`. `FinanceMonteCarloVar` refuses zero
simulations instead of failing (MEDULLA-IDENTITY-R779.2).

The commit of a transaction names its reason too: `INVALID_ARGUMENT` for an edge to a node that does
not exist, and `WRITE_CONFLICT`, which a client may retry, when the graph changed meanwhile.
A generic write to a control lease or to a leased work item, and the drop of a graph that holds one,
answers `ACCESS_DENIED`.

A server without a data key now takes and lists work items in a graph that also holds media records,
and such a record can be written again (MEDULLA-UNIFIED-DATA-PLANE-R798.1).

---

## Fixed (3.3.6): a queued task can be cancelled

`AnalyticsJob` `Status` and `Cancel` answered `JOB_NOT_FOUND` for every task of the task queue, also to
the caller that had queued it. That caller is now served; nobody else is
(MEDULLA-DURABLE-KERNEL-R072.2).

---

## Fixed (3.3.6): a person's run stores its plan and checkpoint

A caller with only a tenant role can store the plan and the checkpoint of its own run on the control
graph, and read the checkpoint back to go on after a restart. Each call must name the live claim of the
run; `GetRunCheckpoint` without `current_claim` stays refused for such a caller
(MEDULLA-IDENTITY-R763.8).

---

## New (3.3.6): who adds a participant to a conversation

Conversations with participants are new in this version. A member of a conversation reads its
conclusions. `Participant` `AddMember` needs the account that imported the conversation, an account
that already acts as a member, or an administrator; anybody else gets `MEMBERSHIP_SESSION_UNKNOWN`, as
for a session that does not exist. No other write creates a participant, a thread, a scope or a
membership: their ids and the key `_engine_record` are refused `ACCESS_DENIED`
(MEDULLA-IDENTITY-R760.18).

An import, also one of an administrator, adds only the speakers whose participants the importing
account, the system identity or an administrator registered. The engine records who registers a
participant. A person who registered itself is therefore no longer added by the import of somebody
else: the name stays in the text, and the import reports no error. Let the importing account or an
administrator register the speakers. Whoever is named in the `acts_as` of a participant acts as it
everywhere, so name only accounts you trust there. When the session id also has a thread that somebody
else imported, the import keeps its own thread and adds nobody.
(MEDULLA-DECISION-ENGINE-R617.10).

---

## Changed (3.3.6): the owner of a row stays its owner

Who owns a row can no longer give it away or remove `_owner_id` or `_owner` from it with an ordinary
write; 3.3.5 allowed both. The write is refused with `ACCESS_DENIED`. An administrator changes the
owner of any row. The owner of a dataset, table, column, data product or dashboard can still name a new
owner with `Stewardship` (`Assign`, owner role); on every other row, such as a run, a schedule or a
message, that assignment is now refused too. A person who may change the row of somebody else can no
longer turn it into such a row by its label.

A change envelope that you send ready-made, not as a draft, and that replaces a row of your own must
carry `_owner_id`. The Python client sends drafts, and the server fills the owner in there.

---

## Changed (3.3.6): who changes the registration of a server

`RegisterServer` on a name that somebody else registered still renews the registration as it stands.
Changing its address, transport, resources or state now needs the agent that registered it, an
administrator, or the right `admin:fleet-catalog`; 3.3.5 let every caller with `registry:write` do it
and made that caller the owner. The refusal is `ACCESS_DENIED` and names the right. The same holds for
switching a server off, and no other write changes or removes the registration of somebody else. A
renewal by somebody else does not shorten the lease. To hand a server to another agent, let an
administrator remove the entry, or let its lease lapse, and register it anew
(MEDULLA-TYPED-PACKS-R072.102).

Only `RegisterServer` writes a registration. An ordinary write that creates, changes or relabels a row
into one (the id `srv:<name>` with the kind `Server`) is refused with `ACCESS_DENIED`, also for the
owner of the registration; in 3.3.5 it needed no `registry:write`. The owner still removes its entry,
and the system identity and administrators still write one. `Server` rows under any other id, such as
the hosts a connector reports, are written as before (MEDULLA-TYPED-PACKS-R072.103).

A discovery of the tenant is recorded by whoever observes next, as before, and stays with the agent
that recorded it first.

---

## Known limitation (3.3.6): telemetry facts belong to the first agent that derives them

A fact that `TelemetryDerive` writes is private to the agent that derived it. When a second agent
derives the same fact, the call is refused; in 3.3.5 the fact changed its owner and the first agent
could no longer read it. Let one agent derive the facts of a graph.

---

## Changed (3.3.6): a `Decide` record limit above 256 is refused

`Decide` refuses `max_records` above 256 with `PARAMETER_INVALID`; 3.3.5 accepted any value and did
not use it. Send 1 to 256, or leave the field out.

---

## Fixed (3.3.6): a text may use the words Preference, ClientMetadata and InteractionNetwork

`AddTriples` refused a document with `METADATA_UNTYPED` when any text in it, such as a description,
held one of these words. Now only a document that gives a row one of these labels is refused. A
`ConnectorPack` operation that is refused, such as `Reproject` of a pack whose ontology contradicts
itself, now answers with its own code and text instead of `INTERNAL`.

---

## Changed (3.3.6): a remembered text is private to the agent that stores it

A record of `MemoryRemember` and its episode are private rows of the verified agent. That agent recalls
them; before, an agent without administrator rights could store only one memory and recall none. Another
agent of the tenant reads a memory only when its owner shares the row. `MemoryRecall`, `MemoryExport`,
`Consolidate`, `Reinforce` and `DecayMemories` keep to the memories the caller may read. A memory that
an earlier build stored without an owner stays readable by the system identity only.

---

## Fixed (3.3.6): nobody makes a record in the name of another person

A field update or a batch could turn a shared row into a `Preference`, `ClientMetadata` or
`InteractionNetwork` record that named another person as its owner. Only a node write with a typed body
makes or changes such a record now, and it always names the verified writer.

---

## Fixed (3.3.6): the memory counter of a tenant after a restart, and the reading of a large catalog

A small graph kept counting removed memories against `memory.tenant_max_bytes` after a restart. The
counter is now set to the stored memories in every case. A search over the component catalog reads
the head of each connector once for a page and no longer once for each component.

---

## Changed (3.3.6): an approval belongs to one tenant

A change that a second person approves (kind `governed.*`) belongs to the tenant that proposed it.

---

## Changed (3.3.6): a graph is in memory whole or not at all

`MEDULLA_MAX_NODES_PER_GRAPH` no longer removes single nodes of a graph from memory. A graph leaves
memory whole, when it is idle, when room is needed or by `EvictLRU`, and only while nobody uses it
and the store has every row. The next request opens it again.

- **Before you start 3.3.6:** a graph with more nodes than the setting now needs memory for all of them.
  Plan for at least 2 GiB per million nodes, more with long properties or vectors. The default of the
  setting is the number of nodes that fit in half of the reserved memory at 2,048 bytes each.
- **The setting warns, it does not limit.** The new gauge `medulla_nodes_over_cap` counts the nodes
  above it, and the server logs one warning. Nothing stops a graph from growing until the memory of the
  machine or container is used up. Add memory or divide the data over several graphs.
- The mutation log that `GetLedger` returns starts anew each time a graph is opened. Opening a graph no
  longer writes its rows into the log, so after a restart it holds only the changes made since.
- `EvictLRU` answers the number of nodes of the graph that left, or 0. A graph that is in use stays,
  and the answer carries the detail `EVICTION_UNCONFIRMED`.
- A call on a graph that is not in memory opens it and waits up to 5 seconds for it. Only a graph
  that needs longer is refused with `PARTIAL_MATERIALIZATION`; the detail then carries
  `retry_after_ms`. At most a quarter of the in-flight slots wait at the same time; further calls get
  the code at once. So do the commit of a transaction and calls over HTTP or another wire protocol.
- **Leave `GRAPH_SERVICE_DECAY_INTERVAL` at 0**, its default. The periodic sweep it starts changes a
  graph in memory only: when the graph is opened again, its confidence values are the stored ones,
  and facts removed because `GRAPH_SERVICE_DECAY_FLOOR` is above 0 are back.
- A caller without access to a graph is refused with `ACCESS_DENIED` before the graph is loaded.
- A request that names a second graph opens it first. While that graph is still being opened, the
  request is refused with `PARTIAL_MATERIALIZATION`. The Python client of 3.3.6 repeats such a call by
  itself with the same idempotency key, until its own time limit or for 30 seconds; an earlier client
  raises the error, and the caller repeats the call with the same idempotency key.
- A SPARQL query over HTTP opens the graphs it names, not every graph of the store. A query over every
  graph has a limit; see the upgrade note below.
- A merge into a branch whose landing policy the caller cannot read is refused.

---

## Upgrade note (3.3.6): reading over HTTP with an identity token

This concerns the listener of `MEDULLA_SPARQL_ADDR`: `/sparql` queries and `GET` or `HEAD` on
`/rdf-graphs`. It is off by default and serves the local host only.

- **An identity token now has the rights of its person.** Until 3.3.5 every accepted token read every
  graph and every row. Now the graph rights, row rules and markings of that person apply.
- **What to do:** register each person who reads this way, grant the graphs, and put the tenant and
  the scope `kg:read` into the token (claim `scope` or `scp`; a role is not enough). Without them the answer
  is 403. A graph without a right answers as a missing one.
- **The shared token** of `MEDULLA_SPARQL_BEARER_TOKEN` names nobody. Until 3.3.5 its holder read every
  record. Now the holder of this token reads in every graph the records that are shared with the whole
  organization. Private and marked records, records stamped with another tenant and records with neither an
  owner nor a sharing scope are left out. Use identity tokens for people. The server logs a warning at start.
- **If a reader of the shared token misses records:** give the reader an identity token of a person or
  service that may read them. Or share a record with the organization, as its owner or as the
  `System` identity: `client.nodes.compare_and_set(node_id, {}, {"_shared_scope": "org"})`. Everybody who may
  read the graph then reads it. Cypher, SQL and SPARQL leave this key as it is.
- **Records that connectors brought in:** a source record without an access list has no owner and no share,
  so only the `System` identity sees it. Over HTTP it was visible until 3.3.5. Now it is missing for an
  identity token of a person and for the shared token. In a store that connectors filled, that can be most of
  the graph.
- **Limit:** a read over this listener writes no read-audit record.

---

## Upgrade note (3.3.6): time series in the Iceberg catalog

- **Who is affected:** a server with both `MEDULLA_LAKE_MATERIALIZE_INTERVAL_SECS` and `--iceberg-addr` set.
- **What changes:** nobody reads the tables the engine makes from time series over this listener in this
  version. Until 3.3.5 every accepted token could read them, although a series belongs to one person.
- **What you see:** with both settings the Iceberg listener does not start, and the log says why. The server
  itself starts and keeps making the tables. Without the interval the listener starts, but its catalog is
  empty.
- **What to do:** unset one of the two settings. Read a series with the time series calls (`TsRange` and the
  others), as its owner. Access for the owner over Iceberg is planned.

---

## Upgrade note (3.3.6): a SPARQL query over many graphs

One query reads at most `sparql.dataset_max_graphs` graphs, 64 by default. 3.3.5 had no
limit, but a query over HTTP left out every graph that was not in memory, without saying so.

- **What counts:** `GRAPH ?g` without `FROM NAMED` over HTTP counts every graph the reader may read; for
  the shared token that is every graph of the server.
- **Who is affected:** a query over HTTP with `GRAPH ?g` and no `FROM NAMED`, on a store with more than
  64 graphs, and an HTTP query that names more than 64 graphs.
- **What you see:** status 400 with `SPARQL_DATASET_LIMIT_EXCEEDED`, the number of graphs and the limit.
- **What to do:** name the graphs the query needs with `FROM NAMED`. Split a query that needs more than
  64 graphs. The setting can lower the limit, not raise it.

---

## Not in 3.3.6: a cluster

A cluster is not part of 3.3.6. No released server can start or join one.

---

## Fixed in 3.3.6: a restore and a change of the shard count carry every table

Before 3.3.6, `medulla-server restore`, `medulla-server migrate-shards` and an online move of a
graph did not carry the rows of these tables of a graph: current plans, run checkpoints, effect
receipts, admitted requests, work item transitions, the four repository enrichment tables, write
days, the creator of the graph and observer events. A restore and `migrate-shards` also left out
the read-audit chains, the observer logs and the measurements of cross-modal writes, and did not
follow an explicit placement in `catalog.redb`. A store that had been restored or migrated once
could not be restored from its next backup.

- **Backup bundles are complete.** The backup copies whole files, so the bundles of an earlier version
  hold these rows. Only the restore of 3.3.6 carries them, and it takes bundles of 3.3.6.
- **`migrate-shards` in place** kept the untouched source in
  `.shard-migrate-backup-<time>/source`. It is complete. While it exists, nothing is lost.
- **`migrate-shards --dest-dir`** moved the graphs out of the source directory, although its help
  said that the source stays as it is. If you used it with an earlier version and have removed the
  source, the rows of those tables may be lost, unless a backup from before the migration exists.
  With 3.3.6 it works on a copy and leaves the source byte for byte as it was.
- **An online move** of a graph left those rows in the old shard file or removed them. A backup
  from before the move holds them. An online move onto a shard that already holds rows of the graph
  is now refused with `GRAPH_COPY_ON_DESTINATION`, whichever table they are in.
- **The audit chain** of a graph that was moved online to another shard and back again, without a
  restart in between, could be damaged by the next audit line. It now continues where it was.

A restore and a migration now compare the number and the content of the rows of every table before
they report success, and refuse with `MOVE_INCOMPLETE` and the name of the table otherwise.

## Upgrading to 3.3.6: what an older client can and cannot do

The pack of a connector that was released before scion-sdk 0.18 is imported without its seed
records. They come with the connector's next release.

### Before you start 3.3.6

The published packages and images have no object store (feature `object-store`, `blob-s3`,
`cold-tier-s3`). Earlier versions ignored these settings, so the data was not where the settings
said. The server now refuses to start while one of them is set:

| Setting | What is really the case |
| --- | --- |
| `MEDULLA_ARCHIVE_BACKEND`, `MEDULLA_ARCHIVE_SEGMENT_BYTES`, `MEDULLA_ARCHIVE_RETAIN_S`, `MEDULLA_ARCHIVE_INTERVAL_S`, the `archive.*` knobs | Nothing is archived. A restore brings back a store backup and nothing later. |
| `MEDULLA_BLOB_S3_BUCKET`, `MEDULLA_BLOB_S3_PREFIX` | Blobs are files in the data directory. A backup of the bucket holds none. |
| `MEDULLA_COLD_S3_PREFIX` | Idle graphs stay in the data directory. |

An object store named in `MEDULLA_STORAGE_BACKEND` is refused at the start as well.

Remove the setting, or run a build with the feature. Back up the data directory as
`docs/operations/runbook.md` section 4 describes.

Other settings without effect in these builds do not stop the start. The server names them in one
warning, and `Health` lists it as `ignored_settings`. Among them are `MEDULLA_CDC_KAFKA_*` (no
change is published to Kafka) and `MEDULLA_LINEAGE_KAFKA_*` (no lineage event is sent to Kafka).

### Check these first: three answers change their shape and nothing fails

A 3.3.5 client does not refuse these answers. It hands the object to the program, which
expects a list and reads the wrong thing without an error. Change the program that reads
them when you upgrade the server.

| Call | 3.3.5 answer | 3.3.6 answer |
| --- | --- | --- |
| `PageRank` | `[["a", 0.6], ["b", 0.4]]` | `{"scores": [{"node_id": "a", "score": 0.6}, {"node_id": "b", "score": 0.4}]}` |
| `GetShortestPath` | `["a", "b"]`, or `null` for no path | `{"path": ["a", "b"]}`, or `{"path": null}` |
| `CommunityDetection` | `[["a", "b"], ["c"]]` | `{"communities": [["a", "b"], ["c"]]}` |

A request that names `node_ids` also gets a `scope` object in the answer. The 3.3.6 client
returns `PageRankView`, `ShortestPathView` and `CommunityDetectionView`.

### All other changes

A 3.3.6 server accepts the requests of a 3.3.5 client, except the ones in this table. It refuses
them with the name of the field and the advice to upgrade the client. Some answers have changed
too: a program that reads one of the old names needs the 3.3.6 client.

| Call | Request or answer | 3.3.5 | 3.3.6 | What to do |
| --- | --- | --- | --- | --- |
| `BrokerAck` | request | no `consumer` | `consumer` is needed | Name the consumer that holds the message. |
| `Consolidate`; `SyncMemorySnapshot` over existing content | request | no receipts | `admit_receipt_digests` is needed (`MEMORY_RECEIPT_REQUIRED`) | Name the admission receipts. |
| `ConnectorPack` import | request | `entries` | `pages` | Import with the 3.3.6 client. |
| `ConnectorPack` retire | request | `uris` | `uri_pages` | Retire with the 3.3.6 client. |
| `ApplyChangeEnvelope` with a sealed batch | request | no `outbox_digest` | `outbox_digest` is needed | Upgrade the client, or send the draft form: the engine seals it. |
| `EncodeDocument` with a policy | request | no `space` | `space` is needed | Name the embedding space. |
| `AnalyticsJob` `WorkerCheckpoint` | request | `stage` | `label` | Upgrade the client. |
| `FinanceMarket` `signal_advance` | request | `state` | `checkpoint` | Upgrade the client. |
| `PolicyEvolution` evaluation | request | `version_id`, `baseline_version_id` | `revision_ref`, `champion_revision_ref`, `subject`, `evaluator_kind` | Upgrade the client. |
| `DecisionLog`, `Decide` with a harness configuration | both | part tag `status` | `decision` | Upgrade the client. |
| `Decide` with a fan-out result | both | `status` | `outcome` | Upgrade the client. |
| Decisions that abstain for a capability | both | `iri` | `capability` | Upgrade the client. |
| `CommitWorkItemResult`, `CancelWorkItem` | answer | `status` | `outcome` | Read the new name. |
| `ApplyChangeEnvelopes`, `ApplyChangeEnvelopeDrafts` | answer | `status` | `result` | Read the new name. |
| `GetWorkItemOutcome` | answer | `status` | `availability` | Read the new name. |
| `Uql` proof steps | answer | `stage` | `clause` | Read the new name. |
| `Sparql`, `SparqlVirtual` | answer | a cell is text | a cell is a typed term (`kind`, `value`, `datatype`, `language`) | Upgrade the client; the 3.3.5 client cannot read the rows. |
| `Health` | answer | `status` | `readiness` | Read `readiness`. |
| Resource reservations (`ResourceReservationStatus`) | answer | `tombstone` | gone | Do not read it. |
| `Backup` | answer | `aborted` | gone | Do not read it. |
| `Identity` second factor | request | `enroll_totp`, `confirm_totp`, `verify_totp` | `enroll`, `confirm`, `verify` | Upgrade the client. |
| `AgentTemplate` publish, retire, status, current, history, list | answer | the base of a template is an `AgentLibraryEntryDraft` | the base is a `TemplateBase`: `model` and `policy` in place of `model_profile`, `model_identity` and `policy_digest`, and no `instantiated_from` | Upgrade the client. |
| `AgentTemplate` publish | request | the base of a template has `instantiated_from`, and always a model and a policy | no `instantiated_from`; `model` and `policy` say whether the template pins them or leaves them to the installation | Upgrade the client. |
| `FleetCatalog` list | answer | a skill row has no `domain` and no `tags` | it has both | Upgrade the client. |
| `FleetCatalog` list cursor | request, answer | `after_name`, `after_id`, `snapshot_digest`; pages by name | `after_id`, `total`, `snapshot_digest`; pages by connector and id | Upgrade the client and begin with the first page; sort by name after the last page. |
| `AuditAppend` | request | any `status` text | `reserved`, `ok`, `error` or `denied` | Send one of the four. |
| `ForeignSourceSpec` Cypher | request | backends `Neo4j`, `FalkorDb` | only `Age` (`FOREIGN_CYPHER_BACKEND_UNKNOWN`) | Use an `Age` source. |
| `DataPrepDeclare` | answer | `content_digest` always | absent for a refused declaration (`refusal_code`, `refused`) | Read `refused` first. |
| `DocumentDelete` | answer | `index_pending` | `orphan_report` | Do not read it. |
| `DecisionLog` harness adoption | answer | `supersedes_ref` | gone | Do not read it. |
| `SyncMemorySnapshot` | answer | `state` | `standing` | Read the new name. |
| `SyncMemorySnapshot`, `ReadMemorySnapshot`, run checkpoints | request | the name of a memory document counts for the whole graph | it counts for its owner; `owner` names the document of somebody else | Give `owner` for a shared document. |
| `SyncMemorySnapshot`, `ReadMemorySnapshot`, `ListMemorySnapshots` | answer | a head has no `owner` | it has one | Upgrade the client. |
| `MutationOutbox`, `SemanticIndex` | answer | `status` | `standing` of a consumer, `disposition` of an outcome | Read the new name. |
| `SourceIngest` with `full` | answer | `connector_pack_digest` | `connector_pack_content_digest` | Read the new name. |
| `AnalyticsJob` | answer | `cancel_requested`, `lease`, `not_before_ms`, checkpoint `stage` | gone; `label` | Upgrade the client. |
| `FinanceMarket` replay | answer | flip record `status` | `kind` | Read the new name. |
| `ApproveEntityLink` | answer | `application` is one of a fixed list | any application name | Accept unknown names. |
| `ConnectorPack` retire | answer | `retired` | `retired_pages` | Retire with the 3.3.6 client. |

- `IcvConfigure` from a 3.3.5 client does not know `inferences`: it switches off a check of
  entailed triples that a 3.3.6 client has switched on. Renew the shapes with the 3.3.6 client.
- A 3.3.6 client can talk to a 3.3.5 server as long as it uses no field, call or answer that is
  new or renamed in 3.3.6.

### Answers the 3.3.5 client cannot read

The typed readers of the 3.3.5 client refuse an answer with a field, a name or a value they do not
know. A connector that was released before 3.3.6 keeps working: the server answers its pack status
and its source ingest in the form of 3.3.5. The 3.3.6 client asks for the full form (request field
`full`). In the form of 3.3.5 a batch that the server puts in quarantine is refused with
`SOURCE_BATCH_QUARANTINED`: the batch is stored, so repair the source and do not send the same
batch again.

These readers need the 3.3.6 client. Without it, read the raw result.

- Changed names, or fields that are new in most answers:
  `decode_acquire_capacity`, `decode_apply_change_envelope_drafts`,
  `decode_apply_change_envelopes`, `decode_apply_multisig_mutation`, `decode_apply_mutation`,
  `decode_backup`, `decode_cancel_work_item`, `decode_capability_coverage`,
  `decode_capacity_status`, `decode_cdc_read`, `decode_claim_work_item`,
  `decode_commit_work_item_result`, `decode_community_detection`, `decode_decide`,
  `decode_discover`, `decode_enrich_document`, `decode_guardrail_entailment`,
  `decode_get_change_envelope`,
  `decode_get_control_lease`, `decode_get_run_checkpoint`, `decode_get_run_work_item`,
  `decode_get_shortest_path`, `decode_get_subgraph`, `decode_get_work_item`,
  `decode_get_work_item_outcome`, `decode_health`, `decode_issue_control_lease`,
  `decode_issue_host_start_grant`, `decode_list_control_leases`, `decode_list_work_items`,
  `decode_multi_graph_batch_update`, `decode_nl_query_explain`, `decode_page_rank`,
  `decode_query_work_item_reservation`, `decode_rank_by_provenance`,
  `decode_reclaim_work_item_resources`, `decode_reconcile_capacity`,
  `decode_release_work_item_resources`, `decode_renew_work_item_lease`,
  `decode_reserve_work_item_resources`, `decode_restore`, `decode_revision_proposal_list`,
  `decode_select_web_pages`, `decode_sparql`, `decode_sparql_virtual`,
  `decode_transition_control_lease`, `decode_ts_define_series`, `decode_txn_uql`, `decode_uql`,
  `decode_watch`, `send_agent_assemble`, `send_connector_pack_import`, `send_fleet_catalog_list`,
  `send_fleet_catalog_lookup`, `send_graph_schema_classes`, `send_policy_evolution_get`.
- Only an answer that uses a new option or a new value is refused: `decode_add_triples`,
  `decode_apply_change_envelope`, `decode_apply_change_envelope_draft`, `decode_decision_eval`,
  `decode_decision_fit`, `decode_foreign_read_open`, `decode_get_current_plan`,
  `decode_get_session_usage`, `decode_identity`, `decode_list_graphs`,
  `decode_mine_risk_propagation`, `decode_nl_query_plan`, `decode_reclaim_expired_capacity`,
  `decode_release_capacity`, `decode_renew_capacity`, `decode_throttle_capacity_cell`,
  `decode_update_capacity_cell`, `send_agent_component_current`, `send_agent_component_search`,
  `send_decision_commit`, `send_graph_schema`, `send_graph_schema_list`, `send_ontology_inspect`.
- A count of the stored log is gone from the answers of `Restore` and `Reshard`: `decode_rebalance_execute`,
  `decode_reshard`, `decode_restore`.
- The call is gone: `send_evict_below`, `decode_feature_ledger`.

## Changed (3.3.6): the markings of a row apply to every read and every write

- A request reads the content of a marked row only when it holds every marking of the row as a
  scope `marking:<name>`. This holds on every read method, for administrators and the `System`
  role too, and a wildcard scope holds no marking. **Before you start 3.3.6, give the people and
  services that work with marked rows the scopes they need.**
- Without the marking, a read by id answers `{"_redacted": true, "_missing_markings": [...]}`,
  and the row is no hit of a label, a filter, a count or a search. Markings a connector sent
  (`source_access_markings`) count like those of a classification claim (`_markings`).
- A row whose stored markings are not a list of names is withheld from everyone.
- A row keeps its markings: no write removes one. The owner of a row may add markings to it;
  anybody else proposes a claim with `ClassificationClaim`, which a steward promotes. The promotion
  and the marking of the asset are one commit: when it is refused, the claim stays `proposed` and
  can be promoted again. A new row
  may be created with markings.
- A write adds only a registered marking: the graph holds the node `marking:<name>`. The refusal
  names the marking that is missing. Markings a source sends are taken as they are.
- **A clear of a graph** (`ClearGraph`, a SPARQL `CLEAR`) is refused while the graph holds a row
  whose markings the request does not hold, for its owner, administrators and `System` too.
  `DeleteGraph` is refused the same way, except for `System` and administrators.
- **To take a marking off a row:** a source sends the record again without the marking; the
  identity that brought the record in, or `System`, does that. Any other marking goes when
  somebody who may delete the row deletes it and writes it again.
- The external change sink and the ROS2 bridge send a change of a marked row without its content.
  An edge at a marked row is sent with its properties: keep confidential values out of edges.
- **An edge at a marked row** is added, changed and removed only by a request that holds the
  marking, `System` and administrators included. A service that links to such rows (provenance,
  runs) needs the scope `marking:<name>` for each marking by name. A refused link answers as a
  link to a missing node does (`INVALID_ARGUMENT`) and does not name the marking; an atomic
  batch with one refused link is refused as a whole.
- **When a connector gets another service identity**, the new one can neither open nor unmark the
  records the first one brought in. Import them again as `System`.
- Decisions, learned artefacts and exported bundles contain no marked rows (MEDULLA-IDENTITY-R944).
- **A `TenantParent` node** (a link that shares the rows of one tenant with another) is written by
  an administrator or `System` only (MEDULLA-IDENTITY-R760.4).
- **The rows of media records** (ids that start with `__eg_internal_served_`) are written by media
  calls only, for administrators and `System` too. A graph image that holds such rows is imported
  into a graph without media records; clear the graph first otherwise (MEDULLA-IDENTITY-R760.10).

---

## Changed (3.3.6): a work item belongs to the person who submitted it

- A person reads the work items they submitted in full. Of other people's items in the tenant
  they see the id, kind, status, version and time; `input_ref` and `metadata` are empty. Only the
  submitter or an administrator cancels an item.
- An administrator here is the System role or a stored Admin grant on `__control__` through a role
  that is no tenant role. A stored Read grant through such a role opens the items for reading
  only. A grant on all graphs counts too, so give one to no ordinary role.
- The kind of a new work item, or of the work a gap asks for, must be one of a fixed list; any
  other kind is refused with `WORK_ITEM_KIND_UNKNOWN`. 3.3.5 took every kind. If you have kinds of
  your own, submit the work as `tool_task`, write your kind in `metadata`, and let your workers
  claim by `work_item_id`. A list by kind then answers `tool_task`; read your kind from
  `metadata`.
- A receipt in `CommitWorkItemResult` names only its own class and the tenant of its item. The
  commit is refused when the receipt's properties carry a field that the engine or the row rules
  own, such as an owner, sharing, markings or `trace_ref`. The references belong in the outcome
  bundle.
- A whole graph image (state algorithm `sha256`) is no longer accepted as a write
  (MEDULLA-IDENTITY-R763).

---

## Fixed (3.3.6): a changed right acts on the next read

A change of a caller's role, teams, managed agents or tenant sharing takes effect on the
caller's next read, also in an open session and without a write to the graph. A registration
that repeats the same rights costs no caller anything (MEDULLA-IDENTITY-R943).

- An answer that holds a confidential or restricted record is kept only until the record closes
  by the age of its source synchronization.
- A named graph projection (`gds.graph.project`) belongs to the reader that made it. Another
  caller makes its own, also under the same name. A read inside an open transaction makes none.
- Every read leaves out the private knowledge units and the principal metadata of others, also
  when one agent carries several principals (MEDULLA-IDENTITY-R023.3). A read by id answers for
  such a row as for one that does not exist; `UNIT_OUT_OF_SCOPE` stands for a superseded version
  only. A knowledge unit without a readable `owner` or `share_scope` is open to the owner of the
  row only. Statistics, learned artefacts and skill telemetry read no private unit.
- The engine keeps one filtered copy of a graph per principal, no longer per agent. An agent that
  carries many principals needs more memory and more first reads.
- A repeated `TSSCAN` shows the points appended since, and a repeated SPARQL query with `NOW`,
  `RAND`, `UUID`, `STRUUID` or `BNODE` is evaluated each time.

## Upgrade note (3.3.6): a source written inside a query needs `federation:admin`

A query, plan, stored query, plan view, analytical job, mining plan or virtual graph query
that carries a foreign source written out in full is refused `INLINE_SOURCE_FORBIDDEN`
unless its caller holds `federation:admin`, the right that registers a source. The way out: an administrator registers the
source, and the query reads it by its name. Queries that name registered sources do not
change (MEDULLA-UNIFIED-DATA-PLANE-R942).

---

## Changed (3.3.6): a decision keeps to an option it ran in the same context

`Decide` with a policy that explores no longer explores when earlier committed decisions of the same
caller ran one of the options for the same question and parameters. It ranks only the options that
ran, and abstains with `insufficient_confidence` when nothing ranks them. 3.3.5 explored again. A
question with other parameters explores as before (MEDULLA-DECISION-ENGINE-R020.1.2).

---

## Changed (3.3.6): a stored query you may not see answers as a name that does not exist

`StoredQueryCall` on a stored query outside your share scope answered `ACCESS_DENIED`, which told you
that the name exists. It now answers `STORED_QUERY_NOT_FOUND`, as for a name that does not exist
(MEDULLA-FEDERATED-QUERY-R708.8).

---

## Upgrade note (3.3.6): a stored query keeps its result for the caller who ran it

The kept result of a stored query answers only the caller who ran it, and only through a call
(MEDULLA-FEDERATED-QUERY-R708.5).

---

## Changed (3.3.6): a shape that cannot be evaluated refuses only the writes that touch it

A SHACL shape whose evaluation fails on the stored data now refuses only the writes that
touch what it reads, where it refused every write to the graph before; the failing shapes
and their causes are listed by `IcvViolations` (`icv_unevaluable_shapes` in the Python
client).

---

## Upgrade note (3.3.6): sources that need a setting

The engine starts as before, but it can refuse a source that worked until now. The refusal names
the source and the setting, and `Health` counts registered sources whose connection is refused
under `warmups` as `foreign_sources`.

- **SQL sources (PostgreSQL, MySQL, MariaDB): the certificate of the server is checked.** Until
  now the engine did not check it and went on in plain text when the server had no TLS. A server
  without a valid certificate for its name is now refused with `SOURCE_TLS_REQUIRED`. Name the
  authority in the address of the source: `sslrootcert=` for PostgreSQL, `ssl-ca=` for MySQL and
  MariaDB, with a file in a folder of `foreign.sql.allowed_roots`. To go on without the check, write
  `sslmode=require` (`ssl-mode=REQUIRED`), or `sslmode=disable` (`ssl-mode=DISABLED`) for a server
  without TLS. `sslmode=prefer`, `sslmode=allow` and `sslmode=verify-ca` are refused. See
  [Certificates of SQL servers](docs/interfaces/connecting.md#sql-certificates).
- **Remote engines: the operator names the ports.** Until now a remote engine source could name any
  port of the host. Set `foreign.engine.allowed_ports` (environment:
  `MEDULLA_FOREIGN_ENGINE_ALLOWED_PORTS`) to the ports of your engines, for example `7001,7002`.
  Without it every remote engine is refused with `OUTBOUND_TARGET_DENIED`. See
  [Ports of remote engines](docs/interfaces/connecting.md#remote-engine-ports).
- **ClickHouse sources: the operator names the logins.** A source with an `auth_ref` works only when
  `foreign.clickhouse.credentials` (environment: `MEDULLA_FOREIGN_CLICKHOUSE_CREDENTIALS`) names that
  login for the tenant and the address of the source: `TENANT/NAME@host:port`. Without the entry it is
  refused with `OUTBOUND_TARGET_DENIED`. See
  [Credentials of ClickHouse sources](docs/interfaces/connecting.md#clickhouse-credentials).
- **Hive metastores are read without a login.** A Hive source that gives an `auth_ref` is refused by name.

---

## Changed (3.3.6): a decision is written by its operation, and a part of a row keeps the rest

- The record of a decision is written by the operation that takes it, by the ingest that brings it in, or by
  an administrator. That holds for an ontology proposal, a policy candidate, a gate decision, a decided
  approval request and an action record. Another write is refused with `ACCESS_DENIED`
  (MEDULLA-IDENTITY-R760.32).
- A node with `legal_hold` keeps the hold and is not removed but by an administrator or the ingest of a
  source (MEDULLA-IDENTITY-R760.32).
- A merge that changes such a record is refused with `ACCESS_DENIED`. The answer names the records the caller
  may read and says that an administrator merges the branch.
- A merge of a branch lays what the branch wrote of a node over the stored node, so its other properties stay
  (MEDULLA-FEDERATED-QUERY-R752.6).
- A description that a review approved stays when its source is synchronised again. The text of the source
  stands beside it as `source_description` (MEDULLA-TYPED-PACKS-R801.7).

---

## Changed (3.3.6): an insert or a create never replaces a stored node

An `INSERT INTO nodes` without `ON CONFLICT`, over `Method::Sql` and over the PostgreSQL, MySQL, TDS and
SQLite interfaces, and the GraphQL `createNode` now follow the rule of the Cypher `CREATE`: when the id is
taken, the whole statement is refused with `NODE_ID_EXISTS` and nothing changes. Until now they replaced the
whole row.

- **What to do:** to change a stored node, write `ON CONFLICT (id) DO UPDATE SET …` in SQL, `updateNode` in
  GraphQL, or `MERGE` with `SET` in Cypher. `ON CONFLICT (id) DO NOTHING` leaves it as it is.
- The native `AddNode` still replaces the whole row, and an upsert still joins the properties it gives. See
  [the SQL interface](docs/interfaces/sql.md) (MEDULLA-UNIFIED-DATA-PLANE-R941).

---

## Changed (3.3.6): `AddTriples` adds a value and no longer replaces one

Before 3.3.6 a second value of a predicate replaced the first without a word. Now the
node holds both. A client that replaces a value must say so: `add_triples(...,
replace_named=True)` removes, in the same commit, the held values of each
`(subject, predicate)` pair the body names, and then adds the values of the body. Put all
values of a pair into one body. A client of an earlier release that loaded a value to
replace one now collects old versions, digests and owners; upgrade it together with the
server. A server older than 3.3.6 refuses the flag.

## Changed (3.3.6): a Cypher `CREATE` no longer replaces a stored node

A `CREATE` that names the `id` of a node the graph holds replaced that node, with its
properties and its owner. It is now refused with `NODE_ID_EXISTS` and the statement
changes nothing. The same holds for a `MERGE` that finds no node of its label and would
create one over a stored `id`. To change a node that exists, use `MERGE` with `SET`.

## Unchanged in 3.3.6: a proposal needs an owner or a steward

A proposed description and a change request for an asset that no owner and no steward governs are
refused with `STEWARD_ROLE_MISSING`, also for an administrator. The refusal now says what to do:
assign an owner first (`Stewardship` with `Assign`), then propose.

## New in 3.3.6: an engine with a storage fault is not ready

After an I/O error, for example on a full disk, the engine refused every write and still reported
ready. It now reports not ready: `/readyz` answers 503 and names the store file, and the refused
writes have the code `STORAGE_FAULT_LATCHED`. `/healthz` stays 200, and nothing restarts the engine
by itself: set an alert on the metric `medulla_storage_fault_latched`, which is 1 for each such file.
The state ends when the engine starts again after the repair. The outcome of the write that met the
error is not known until then: read before you send it again. See
[engine observability](docs/interfaces/engine-observability.md#a-store-that-takes-no-more-writes).

## Behaviour changes (3.3.6): a transaction over several graphs

- `Commit` answers `false` and writes nothing when a node that the transaction read has changed
  since, as it does for a transaction over one graph. Before, the newer value was overwritten.
- A transaction over several graphs that also carries a vector, a blob reference, a measurement, an
  axiom, a construct or a plan result is refused with `INVALID_ARGUMENT`. Before, these parts were
  dropped and the commit was reported as done. Use one transaction for each graph.
- A write that one of the graphs cannot take is refused before any graph is written.
- If a commit stops after a graph was written, for example on a storage fault, the answer is
  `TRANSACTION_PARTIALLY_COMMITTED`. It names the graphs that were written and the one that refused.
  The engine finishes such a commit by itself now: at its next start, before any listener opens, and
  in a sweep while it runs, exactly the sealed plan for the caller it was admitted for. The caller
  needs to do nothing; a repeat of `Commit` with the same transaction id and idempotency key, as the
  same caller, gets the same answer. The plan of the transaction is stored: the repeat has no time
  limit, and it works after the time limit of an open transaction and after a restart
  (MEDULLA-DURABLE-KERNEL-R034.2).
- A SPARQL update over several graphs that is refused or compensated no longer writes the earlier
  content back into a graph that it had not written, or that another writer has changed since. In the
  second case the answer is `TRANSACTION_PARTIALLY_COMMITTED` and names the graph. Do not repeat the
  update then before you have looked at the graph: it holds the changes of both writers.

---

## Known limitation (3.3.6): a batch over several graphs that stops partway is refused on retry

This is about one batch request that writes to several graphs (`MultiGraphBatchUpdate`). The
`Commit` of a transaction over several graphs can be repeated, see above.

If the engine stops between the row and metadata phases of such a batch, the
graphs that committed keep their part of the write, and the same request retried is
refused with `SAGA_PREPARED_REQUIRES_RESOLUTION` (naming the saga) instead of running a
second time. A stop after the saga commits is unaffected: the retry returns the stored
result. Startup recovery that drives every Prepared multi-graph saga to a terminal state
is planned for 3.3.7 (MEDULLA-DURABLE-KERNEL-R068.2).

---

## Changed (3.3.6): a row has its writer as owner

A batch update, triples, a SPARQL update, Cypher, a transaction, a trajectory, a summary and a
consolidated memory give a new row its writer as owner. In 3.3.5 they gave it none, and only the
system identity read it. Now its writer and the readers of the graph see it.

**A save keeps the owner, the sharing and the markings of a memory document.** Before, the next save
of its owner reset the sharing. The owner, a member of a team that the document is shared with, and
the System identity save it. Everybody else who may read it, also a person whom it names, gets
`ACCESS_DENIED` for a save. The general right to write nodes of a graph is not narrowed by this.

---

## Changed (3.3.6): renamed ontology terms

The terms below have a new name. Write it
in your own queries, shapes and imports: a query that names the old term finds nothing, and it gets
no error. All names are below `https://knuckles-team.github.io/ontology/`.

| 3.3.5 | 3.3.6 |
|---|---|
| `catalog#GlossaryTerm` | `catalog#CatalogGlossaryTerm` |
| `connector-pack#AccessPolicy` | `connector-pack#IngestAccessPolicy` |
| `connector-pack#Feature` | `connector-pack#SurfaceFeature` |
| `connector-pack#Prompt` | `connector-pack#SurfacePrompt` |
| `connector-pack#Skill` | `connector-pack#SurfaceSkill` |
| `connector-pack#SourceObject` | `connector-pack#SourceObjectMapping` |
| `connector-pack#Tool` | `connector-pack#SurfaceTool` |
| `data-platform#AccessPolicy` | `data-platform#NamedAccessPolicy` |
| `data-platform#Model` | `data-platform#TrainedModel` |
| `data-platform#Partition` | `data-platform#TopicPartition` |
| `data-platform#Topic` | `data-platform#StreamTopic` |
| `downtime-work#Budget` | `downtime-work#ResourceBudget` |
| `identity-metadata#Preference` | `identity-metadata#ScopedPreference` |
| `infrastructure#Deployment` | `infrastructure#DeploymentWorkload` |
| `sdd-spec#Goal` | `sdd-spec#DeliveryGoal` |
| `sdd-spec#Phase` | `sdd-spec#DeliveryPhase` |
| `sdd-spec#Requirement` | `sdd-spec#RequirementRow` |
| `sdd-spec#Spec` | `sdd-spec#SpecFolder` |
| `sdd-spec#Task` | `sdd-spec#TaskLine` |
| `data-platform#Collection` | `core#DocumentCollection` |
| `data-platform#Column` | `core#Column` |
| `data-platform#Database` | `core#Database` |
| `data-platform#Dataset` | `core#Dataset` |
| `data-platform#Schema` | `core#Schema` |
| `data-platform#Table` | `core#Table` |
| `infrastructure#Incident` | `core#Incident` |
| `infrastructure#Host` | `core#Machine` |
| `core#InfrastructureHost` | `core#Machine` |
| `infrastructure#NetworkInterface` | `core#NetworkInterface` |
| `infrastructure#GPUAccelerator` | `core#Accelerator` |
| `infrastructure#hasInterface` | `core#hasNetworkInterface` |

## Changed (3.3.6): rows shared with named persons

Rows shared with named persons are readable only by them and their owner. The names stand in
`_grants`, as a list or as one text with commas.

- Rows with named persons and no stated visibility are readable only by their owner and these
  persons. Set the visibility explicitly where everyone shall read them
  (`_visibility: public`).
- `ShareGrant` with scope `tenant` and names shares with these names only, and its answer says so.
  Sent again without names it withdraws the last one, and only the owner reads the row. To open the
  row to the whole tenant, revoke the share first and then grant it without names.
- A name is an agent id, or `team:<name>` for a team of the registered identities. A role cannot be
  named.
- An approved access request of a data product shares its datasets with that person only. A dataset
  that everybody could read before is then readable only by its owner, its stewards and the persons
  named (MEDULLA-IDENTITY-R760.15).

---

## Changed (3.3.6): how a source names the roles that may read a record

An entry in `access_read_roles` is compared exactly with the caller's agent id and roles. Roles of
people from the identity store are written as `idm:<role>`; a role registered with `RbacAdmin` has
no prefix. An entry `auditor` therefore does not admit a person whose role `auditor` comes from the
identity store: write `idm:auditor` and import the record again. A group is written `group:<id>`.
An email address admits nobody unless it is the agent id (MEDULLA-IDENTITY-R706).

A record and a source group name the identity that first brought them in. Only that
identity or `System` sends them again, withdraws them or changes their access.

A source group opens the records of the identity that sent the group, and every record when that
identity is `System`. A connector that sends its groups under another identity than its records
sends both under one identity, or the groups as `System`.

A piece of a document's text is read by whoever reads the document in full, at the version the piece
was cut from, and by nobody else; `System` is not exempt. The outgoing change feed carries no
text of a piece. A record sent again with other readers takes them at once, also at an unchanged row
version, unless an access batch has set its readers since. A newer version of a record, or a record
without `_row_version`, brings its own readers, which replace those of an earlier access batch until
the next one.

Of a document with markings no facts, chunks or sections are kept: `EnrichDocument` refuses it, and a
`facts` batch leaves out what was read from it and counts it as `marked_document`. When a document
gets a marking later, the same ingest removes its chunks, its sections and the facts read from its
chunks. A marking that comes by the promotion of a claim stops new derivation and removes nothing.

Known limits: a `facts` batch whose `source_ref` names no row of the graph is taken as sent, and
what a person derived under the own name stays that person's. Entities, entity pairs and ontology
triples admitted before the marking stay; only `System` reads them, without holding the marking.
Neither deleting the document nor reading it again removes them. To be rid of them, read the sources
into a new graph, with the marking set from the start, and delete the old graph. A single triple is
removed with `RemoveTriples`; the `FactProvenance` rows name in `provenance_keys` where each came from.
(MEDULLA-IDENTITY-R944, MEDULLA-INGEST-WORKER-R901.2)

Whoever sends a source group first under a connector holds it. The group of another identity under
the same connector and id is refused; send both under one identity, or as `System`.

GraphQL leaves out a type, a field or a relationship whose name it cannot express, such as an IRI,
and serves the rest of the graph. Whoever holds the markings of a row changes and removes it by id.
An ordinary identity writes its own `Preference`, `ClientMetadata` and `InteractionNetwork` records.

A derived text or page of a document is sent by the identity that brought the document in, or by
`System`. Source groups are written by an ingest only (MEDULLA-IDENTITY-R944).

---

## Known limitations (3.3.6): ingested rows and serializable transactions

- A source ingest cannot declare its rows as shared with the tenant. Its rows stay readable by the
  system identity only, except where the source sends its own access list. To share one, the
  system identity sets `_shared_scope` on it.
- The conflict check of a serializable transaction compares with the whole graph, not only with the
  rows its caller may read. A refused commit can therefore tell a caller that something changed in
  rows it does not read. The answer names neither the row nor its content.

---

## Security note: who may hold the engine secret

Whoever holds the engine secret (`GRAPH_SERVICE_AUTH_SECRET`) acts as any principal unless
an OIDC verifier is configured; give it to arbora only. `MEDULLA_REQUIRE_OIDC` (on by default)
refuses to start without a verifier; to turn it off is for local use, and the engine now says
so in its log at the start.

---

## Changed (3.3.6): `MEDULLA_CONNECTOR_PACK_IMPORTERS` names agent ids

Write each entry as `<connector>=<agent id>` (`*` for any connector). The earlier form
`<connector>=principal:sha256:<hash>` is not converted. The engine starts with it, names each
such entry in the log, lists `connector_pack_importers` as `failed` in the readiness report,
and refuses the imports that rely on it with `IMPORTER_MISMATCH`. Change the setting together with
the version: 3.3.5 reads only the earlier form (MEDULLA-TYPED-PACKS-R074.2).

## Changed (3.3.6): a connector keeps its tools when its schema is too large

A connector pack that was imported, but whose schema is over a size or step bound, used to disappear
with all its tools. Its tools, prompts and skills are now visible. What needs the schema, attaching
it, mapping records and typed queries, refuses until a schema that fits is projected, and an agent
is given none of its system prompts until then. The pack status shows
`ATTACH_PACK_SCHEMA_TOO_LARGE`, `SCHEMA_SOURCES_TOO_LARGE` or `VALIDATION_BUDGET_EXCEEDED` with the
bound; it does not say that the rest of the schema is right, because the bound is judged first. The
same pack fails again with the same bound, so import a pack with a smaller schema. A pack that the
import refuses stays out, and an earlier version of it stays in place (MEDULLA-TYPED-PACKS-R009).

## Changed (3.3.6): a connector pack that names a renamed core class

3.3.6 renamed or merged some core classes, for example `infrastructure#Host` into
`core#Machine`. A pack that names an old class or property is read with the current one, so a
connector released before 3.3.6 still comes in. Its relations keep the names of the connector's
own resources. The answer of the import, the pack status and the engine log name each old term,
with the code `UNRESOLVED_CAPABILITY_IRI`, which the 3.3.5 client knows
(MEDULLA-TYPED-PACKS-R105.10.6).

## Known limitation (3.3.6): a catalog placement moves no data

`CatalogAssign`, `CatalogReassign` and `CatalogRemove` set the route of a graph only. For a graph
that holds data, use `Reshard`, which moves it. If a route was set wrongly, assign the former
shard again and restart the engine: with the wrong route, the graph is not found after a restart.

## Changed (3.3.6): what a member may change in a shared graph

Whoever may write to a graph changes the rows of it they may read, and no other row. A row
shared for reading can therefore be changed by every reader who also may write to the graph;
a share gives no separate right to change. Only the owner removes a row or changes who may read
it. A private row, a row of another tenant and a row whose marking the caller does not hold
answer every write as a missing row does. A claim passes over them, and a sweep leaves them as
they are (MEDULLA-IDENTITY-R760.5).

Every key that decides who reads a row belongs to its owner: `_owner_id`, `_owner`,
`_shared_scope`, `_grants` and `_visibility`. A new row names its writer as the owner or nobody.
When a second person writes a shared row whole or merges into it, the row keeps its owner and its
visibility. A stored schedule is changed and removed by its owner only, by any method, and the
owner, agent and tenant it runs for are its writer's. The owner is the agent that made the
schedule: a second agent that acts for the same person cannot change it, so use the first agent
or make the schedule anew.

A schedule made by an agent that acts for somebody else names no agent. Its windows are refused with
`SCHEDULE_NO_ORIGINATOR`; make it with the agent it shall run as. A refused window does not stop other schedules.

A row that names no owner stays as it was: only the system identity reads and changes it, unless
its own tags make it public. A broker message is
acknowledged or rejected only under the queue it stands in.

---

## Known issue: the 3.3.3 Windows wheel installs but its server cannot start

The `win_amd64` wheel of 3.3.3 installs, imports, and its packaged `medulla-server.exe`
answers `--version`, but the server exits at startup with `failed to open durable graph
store: Access is denied (os error 5)`: Windows refuses to open a directory as a file
without backup semantics, and the store opened its data directory that way to lock it and
to flush renames. The in-process engine (`medulla.engine`) is not affected. Do not use the
packaged server from that wheel. The fix routes every directory flush and the startup lock
through one helper (`medulla_direct_state::durable_directory`), and every release platform
leg now starts the packaged server, writes, stops it, starts it again and reads before
anything is published (MEDULLA-CONTRACT-R070.10). 3.3.5 has no Windows wheel on PyPI;
3.3.3 is the newest one.

---

## [3.2.0] - 2026-11-04 — One distribution: the server ships in the medulla wheel

### Changed
- **`pip install medulla` now includes the server.** Every `medulla` platform wheel (Linux
  x86_64 and aarch64 manylinux_2_28, macOS arm64, Windows x64) carries the native
  `medulla-server` executable for its platform at `medulla/_bin/medulla-server`
  (`medulla-server.exe` on Windows), next to the engine and numeric extension modules.
  `medulla.server_binary.resolve_server_binary()` returns that path and nothing else; it
  raises `ServerBinaryNotFoundError` when the server is absent (an install from the sdist,
  which builds the extension modules only, or a source checkout).
- **`medulla-server --version`** prints `medulla-server <version>`, the release version.
- **The server image** (`medulla-server`, `linux/amd64` + `linux/arm64`) is built from the
  Linux `medulla` wheels.

### Removed
- **`medulla-stem` is retired.** The separate server distribution, its `medulla_server`
  import package (`binary_path()`, `BinaryNotFoundError`) and the `medulla[server]` extra are
  gone, with no alias, shim or fallback. Replace `pip install medulla-stem` or
  `pip install "medulla[server]"` with `pip install medulla`, and
  `medulla_server.binary_path()` with `medulla.server_binary.resolve_server_binary()`. The
  server is no longer a console script on `PATH`.
- `release.yml` no longer has the `source_ref` / `packages` dispatch inputs; a dispatch builds
  every wheel and publishes nothing.

## [3.1.1] - 2026-11-04 — The engine reports its release version

### Fixed
- **`Health` reports the release version.** After the crate split every crate carried the
  placeholder version 0.1.0, so `Health.version`, the store migration journal's
  `engine_version`, job, mining and quantum-job lineage and backup manifests all said 0.1.0.
  They now read `medulla_version::VERSION` from the new `medulla-version` crate, whose version
  the release bump moves with the engine.

## [3.0.0] - 2026-11-01 — The engine is split into small crates

### Changed
- **The engine is a workspace of small crates.** The single `medulla-engine` crate is now a thin
  facade over ~150 crates, each under the line cap and each owning one responsibility (types,
  storage, persistence, raft, query, server pieces, wire protocols, compute, ...). Items live in
  the crate that owns them; the facade no longer re-exports moved paths.
- **Seams replace cross-crate cycles.** Dispatch re-entry, ingest, graph, jobs, admin, decide,
  query, txn and wire handlers are installed on the state through `medulla-server`'s
  `seams_install`; unit tests that dispatch build their state the same way.
- **Features are forwarded down every crate edge**, so each crate builds and tests on its own with
  `cargo check -p <crate> --all-features`.
- **Wheels:** `medulla` ships the `medulla/` Python package and the engine extension;
  `medulla-server` ships the server build. Release builds never enable `test-support`,
  `request-policy-fixture` or the `*-tests` crates.
- `sql_catalog_acl` is `pub` in `medulla-server-auth` (query-gated; the facade does not re-export it).
- `medulla-reasoner` and `medulla-wire-msg` use `deny(unsafe_code)` with their existing scoped allows.

### 3.0.0 upgrade notes
- **Drain the outbox before upgrading.** The rename cutover renamed the outbox topics, and rows
  stored under the old names are not read after the upgrade. Old to new:
  `eg.agent-graph.revision.v1` to `medulla.agent-graph.revision.v1`,
  `eg.agent-component.revision.v1` to `medulla.agent-component.revision.v1`,
  `eg.agent-template.revision.v1` to `medulla.agent-template.revision.v1`,
  `eg.agent-library.entry.v1` to `medulla.agent-library.entry.v1`,
  `eg.connector-pack.import.v1` to `medulla.connector-pack.import.v1`. CDC topics move from the
  `eg.cdc.<graph>` prefix to `medulla.cdc.<graph>`.
- **OpenLineage namespaces changed** from `epistemic-graph.lake` and `epistemic-graph.tsdb` to
  `medulla.lake` and `medulla.tsdb`. Lineage consumers must update their namespace filters.
- Hashed, signed and at-rest identities (digest domains, signature domains, markers, the raft
  principal fingerprint, the lineage `code_version`/`env_version` values) keep their original
  bytes; stored data, signatures and digests from 2.x stay valid. They are pinned by
  `tests/test_identity_tags_pinned.py`.

### Fixed
- The shard default of 1 under test builds also applies to the moved persistence tests.

## [2.27.7] - 2026-10-24 — Complete server sdist, packaged ontology and store migration at open

### Fixed
- **Server sdist carries every path crate (#743)**: the v2.27.6 isolated rebuild of
  the `epistemic-graph-server` sdist failed on `eg-asr-whisper`. The sdist now
  includes every path-dependency crate of the root manifest. It also includes
  every workspace member. A test fails if a crate is missing from that list.
  The sdist, container image and GitHub release that 2.27.6 skipped ship with
  this release.
- **Ontology injector runs as a script**: `scripts/inject_ontology.py` now works
  when the gates-wheel job and the folded-wheel release action run it directly.

### Added
- **Core ontology as package data (#757)**: the core ontology, its shapes and the
  catalog ship in the `epistemic-graph` wheel under `epistemic_graph.ontology`.
- **RunTrace termination and budget properties (#761)**: these come with exact
  numeric SHACL in the new `core:orchestration-shapes@1` core source.
- **Store migration when the engine opens a store (#738)**: an older supported
  store is migrated on open, and a fresh data directory is left untouched.
- **Specs (#753, #739, #704, #707)**: typed tool steps in task plans; catalog
  answers as graph queries; reachability rows corrected; the intent of parked
  drafts captured as SPECIFIED rows.

### Removed
- The uncalled in-memory `eg-core` `usage_ledger` module (#704). It was a Rust
  crate module, so no Python symbol changed.

## [2.27.6] - 2026-10-23 — Connector-resource mappings and configurable NL planner timeout

### Added
- **Connector pack mappings from `connector://resources` (#751)** — the connector
  pack resolves its mappings from the connector's `connector://resources`
  declaration.
- **Configurable NL planner timeout (#752)** — the NL planner read timeout and an
  optional extra request body are configurable (`eg-plan`). Invalid planner
  configuration now fails `query.nl` with the typed `NlConfigError`. The error
  carries the raw rejected value and its source.

## [Unreleased]

### Fixed
- **Requests of a 3.3.5 client verify again.** A few new request fields were part of the signed
  body even when they were empty, so the server answered `AUTH_BAD_SIGNATURE` to `UnifiedQuery`,
  `ExplainPlan`, `AddTriples`, `AcquireCapacity`, `IndexRepository` and other calls of the
  previous client. An empty new field is left out of the request now.

### Changed
- **Stricter SHACL validation** — a property shape is checked over every node its `sh:path`
  reaches, for every SHACL path form, and a path that is not well formed refuses the write with
  the shape and the path named. A constraint on such a path passed unchecked before.

## [3.3.6] - 2026-12-18

> **Documentation clarification (2026-07-23):** The `epistemic-tms` (paraconsistent truth-maintenance + Dung argumentation) and `epistemic-causal` (Pearl do-calculus) features are **included in the default `full` build as of 2.23.1** (EG-P0-6). Both features are unconditionally present in any served deployment. There is no configuration or flag to disable them.

### Added
- **Python dependency CVE gate (`dependency-audit` pre-commit hook, CONCEPT:
  EG-KG.storage.python-dependency-cve-gate)** — `scripts/audit_dependencies.py`
  + `.security-audit-allow.txt`, a fail-closed OSV audit of every resolved
  package in `uv.lock`, ported unmodified in convention from
  agent-utilities' identically-named script and ledger so EG and AU share one
  audit contract. Closes a real gap: `cargo-deny-advisories`/`deny.toml`
  audit the Rust dependency graph only, and `bandit` is SAST over EG's own
  source, not an advisory check against installed packages, so EG's Python
  client + wheel had no CVE gate at all until now (see `deny.toml`, commit
  3027965e). Any advisory against a resolved dependency is a hard failure
  unless the ledger has a justified, <=90-day-expiring line for that exact
  advisory/package pair, cross-validated in both directions (a stale
  acceptance fails the gate too, same property `check_cargo_advisories.sh`
  enforces on the Rust side). Offline is a hard failure by default;
  `SECURITY_AUDIT_OFFLINE_POLICY=warn` is a local-only escape hatch CI must
  never set. Current findings: clean (`uv.lock`'s 30 pinned packages carry no
  open OSV advisory) — the allow-file starts empty.
- **Binary tile/streaming protocol for graph payloads (VIZ-2, million-node
  graph visualization program)** — `crates/eg-viz-graph-tiles` (feature
  `viz-graph-tiles`, implies `viz-interactive`): a compact binary wire
  encoding for `{nodes, edges}` graph tiles, the wire form of the shared
  VIZ-1/VIZ-2/VIZ-3 `clusters(graph, level, parent?)`/`expand(graph,
  cluster_id)` contract. Edges reference nodes by `u32` array index rather
  than repeating string ids; node/edge type and label strings are
  dictionary-encoded once per tile. Addressed by cluster id (composes
  directly with VIZ-1's hierarchical clustering, which returns the same
  array-index-local edge shape). New routes on the existing `viz_interactive`
  loopback HTTP listener: `GET /graph_tile/clusters`, `GET
  /graph_tile/expand`, and `GET /graph_tile/stream` — the last streams over
  genuine HTTP/1.1 chunked transfer encoding (cluster summary tile first,
  then a per-cluster expand tile for the `top_k` largest clusters, each
  flushed as computed, then a `StreamEnd` sentinel), proven end-to-end by
  `tests/graph_tile_stream.rs` against a real TCP socket, not an in-process
  call. Data source is now VIZ-1's real `GraphCore`-backed hierarchical
  clustering (`server::graph_tile_source::RealClusterSource`, see the VIZ-1
  entry below) by default, `?graph=` selecting the tenant; the original
  deterministic, seeded, in-memory `eg_viz_graph_tiles::demo::DemoGraph` — the
  same "engine-side generated, clearly labeled, capped" idiom
  `VizDatasetSource::SyntheticGraph` already uses in production — remains
  available opt-in via `?demo=1` for local dev/testing against an unpopulated
  tenant. Measured (binary vs. JSON, same values, `cargo run -p
  eg-viz-graph-tiles --example bench_tile_wire`): ~3.0x smaller and 5-10x
  faster to decode at 1k/10k/100k nodes.
- **Hierarchical Leiden clustering with expand-on-demand (VIZ-1, million-node
  graph visualization program)** — server-side community detection so a
  client renders a small number of thousand top-level CLUSTER nodes for a million-node
  graph and drills in on demand, instead of laying out every node client-side.
  `eg_compute::graph_algos::leiden_hierarchy` keeps every intermediate level
  of Leiden's own local-moving/refine/aggregate loop (level 1 = finest
  coarsening of the original nodes, each higher level a strict union of the
  level below) instead of collapsing to the final flat partition; Leiden (not
  Louvain) specifically for its refinement-phase guarantee that every returned
  community induces a CONNECTED subgraph. `eg_compute::algorithms::
  cluster_hierarchy` projects a `GraphView` (optional node-type filter) into
  the hierarchy plus per-cluster metadata (node/edge counts, top node types,
  array-local inter-cluster edges). Exposed as three new unconditional
  `Method::ClusterHierarchy{Refresh,Clusters,Expand}` RPCs (`compute:graph-algo`,
  same read-only bucket as `CommunityDetection`) durably cached in a new
  own-file redb table (`server::persistence::cluster_hierarchy_store`) keyed
  by graph name — deliberately NOT graph nodes/edges: the engine holds at
  most one edge per ordered node pair and `upsert_edge` replaces the
  relationship type, so cluster membership as edges between existing nodes
  will silently destroy asserted relationships. Reachable via
  `EpistemicGraphClient.graph.cluster_hierarchy_{refresh,clusters,expand}`
  and a new `epistemic-graph-service cluster {refresh,list,expand}` CLI
  subcommand. Also backs VIZ-2's `graph_tile_server` as the real
  `GraphSource` (`server::graph_tile_source::RealClusterSource`), replacing
  its `DemoGraph` placeholder. Benchmarked (debug/test profile): 25k nodes/
  196k edges in 370ms, 100k/785k in 1.68s, 1M nodes/7.8M edges in 23.5s
  (~1GB RSS) — see `crates/eg-compute/src/graph_algos/leiden.rs`'s
  `hierarchy_tests::bench_*` tests.
- **`viz`/`viz-columnstore`/`viz-static-export`/`viz-interactive`/
  `viz-graph-tiles` now ship in `full`** (root `Cargo.toml`), and therefore in
  the production wheel (`--features full,ast-extended`). Previously excluded
  from `full` entirely — `epistemic-graph-server` shipped zero
  `VizRenderRequest`/`eg_viz_*`/`ColumnStoreExportBackend` symbols, and
  `/api/enhanced/graph/viz/capabilities` 500'd in production as a result.
  `viz-interactive`'s loopback HTTP listener remains off at runtime unless an
  operator passes `--viz-interactive-addr` (opt-in, unchanged).
- **Native ASR provider — `Method::Asr` (GOC-33, `OWNER-VOICE-ASR`)** — a
  first-party Rust speech-to-text provider (`crates/eg-asr-whisper`, feature
  `asr-whisper`, off by default/not in `full`) implementing
  `eg_audio::asr`'s frozen contract over `whisper-rs`/whisper.cpp
  (crates.io, retained/pinned, no vendor fork; `whisper-rs`/`whisper-rs-sys`
  are Unlicense, the vendored whisper.cpp/ggml C/C++ sources are MIT). A
  direct, non-durable batch-transcribe RPC (`client.asr.transcribe_file`) —
  the wire surface `audio-transcriber`'s pluggable `TranscriptionProvider`
  seam reaches over the existing MessagePack/UDS transport
  (`epistemic_graph/asr_provider.py`'s `build_provider`, registered under the
  `audio_transcriber.asr_providers` entry-point group). Streaming-capable
  internally: `WhisperAsrProvider::transcribe_streaming` processes bounded
  audio windows, invokes an `on_partial` callback per window, and honors
  cancellation between AND during a window via whisper.cpp's own abort
  callback. Model acquisition/verification stays out of scope (GOC-36):
  `verify_model` fails closed on a missing file or a caller-declared-digest
  mismatch and never downloads. Quality is real (`avg_logprob` = mean
  `ln(token_probability)`, `no_speech_prob` from whisper.cpp) or explicitly
  `Unavailable` — never Meetily's text-length heuristic serialized as a
  probability. CPU-portability build contract: `.cargo/config.toml` pins
  `GGML_NATIVE=OFF`/`GGML_AVX*=OFF`/`GGML_BMI2=OFF` (a fixed SSE2-only
  baseline) so the binary never SIGILLs on a pre-AVX2 Westmere-era host (no
  `x86-64-v3`/AVX2) —
  `GGML_BMI2=OFF` was found empirically necessary via a real-fixture crash
  under `gdb` (ggml defaults `GGML_BMI2` ON independent of `GGML_NATIVE`).
  No Parakeet/ONNX provider, isolated worker process, or durable
  `asr.result.v1` publication in this change — see
  `docs/architecture/native_asr.md` for the full design, binding-choice ADR,
  and residual-gap record.
- **Native Piper-ONNX text-to-speech provider (GOC-34, `OWNER-VOICE-TTS`)** — a real,
  streaming, cancellable synthesis engine behind the frozen `eg-audio::tts` wire
  contract (`crates/eg-audio/src/tts.rs`, itself validation-only since GOC-34's W01/
  W02 stage). New leaf crate `eg-tts-piper` depends on **pinned, exact-version
  crates.io registry dependencies** `piper-rs = "=0.2.0"` and `espeak-rs = "=0.2.0"`
  (both genuinely published, matching the revision audited at
  `open-source-libraries/piper-rs` — see the crate's `src/lib.rs` doc for the full
  "depend, don't vendor" rationale and provenance; no `git =` source, per the
  workspace's crates.io-only Rust dependency edict). Closes two gaps the GOC-34 audit
  found in piper-rs itself: an unknown phoneme character is now a typed
  `MalformedRequest` instead of being silently dropped, and a speaker id is checked
  against the ACTUALLY loaded voice's speaker map, not just a declared bound.
  Synthesis streams bounded, ordered `TtsChunk`s over a channel from a producer
  thread — audio starts before the whole response is buffered — and is cancellable at
  every phrase and audio-chunk boundary (an in-flight ONNX forward pass itself cannot
  be interrupted; cancellation granularity is per-phrase/per-chunk, matching the lane
  design). Voice model/config pairs are digest-checked against the request's declared
  SHA-256 before any byte is read, resolved from an operator-configured directory
  (`EPISTEMIC_GRAPH_VOICE_MODEL_DIR`, an explicit interim seam pending GOC-36's real
  governed artifact resolver) — absent or mismatched artifacts fail closed
  (`ModelUnavailable`), never a silent download. Wired reachably behind a new,
  deliberately-`full`-excluded facade feature `tts-piper` (mirroring `viz`/`durable`/
  `quantum`'s posture — the default listener links no ORT/eSpeak-ng): a new
  `Method::TtsSynthesize` (`eg-types/src/protocol.rs`), handler
  (`src/server/handlers/tts.rs`), one-line dispatch arm, and `eg-capabilities` policy
  ledger entry. DEF-017 scope guard: this is a Piper-specific ONNX/JSON runtime, never
  a generic HuggingFace/Transformers loader. DEF-018 scope guard: no speaker
  diarization or voice-biometric identity extraction exists. Honest gaps recorded in
  the handler's own doc: authorization maps "reached this handler through the
  authenticated eg2 transport" to `Authorized` (no GOC-15/16 consent/classification
  decision is integrated yet); raw PCM bytes are returned inline rather than published
  to a durable CAS/rendition (GOC-05/eg-jobs territory); there is no durable
  WorkItem/job/lease plane yet (GOC-19/20) — this is one synchronous request/response,
  not an async submit/status/cancel job.
- **Native visualization: M4/LTTB decimation, interactive rendering, engine
  integration (D-VZ-1 lanes V2/V3b/V4)** — the two genuinely-missing pieces of
  the native viz stack (`docs/architecture/native_visualization.md`), plus a
  real V4:
  - New `eg-viz-kernels` crate: M4 (four-point-per-pixel-column: first/min/
    max/last, `O(n)`) and LTTB (Largest Triangle Three Buckets, real sampled
    points) decimation, with runtime-detected (never compile-time-assumed)
    AVX2 acceleration and proptest-proved shape-preservation invariants. M4
    is now the default Decimate-tier kernel for Line/Area in
    `eg-viz-export` (superseding the plain min-max stand-in), replacing a
    documented V3a gap.
  - `Method::Viz` is no longer fresh-per-request: `server::viz_engine`
    holds a persistent `ColumnStore` (a caller may omit `dataset` on a later
    request against an already-ingested `dataset_ref`) plus a
    content-addressed render cache keyed on
    `ColumnStore::content_fingerprint` (new — chunk-content-hash-based,
    deliberately NOT a version counter any unrelated write will invalidate)
    and `server::viz_provenance` durable render provenance, queryable via
    the new `VizOp::RenderProvenance`.
  - New loopback-only `viz-interactive` HTTP listener
    (`EPISTEMIC_GRAPH_VIZ_INTERACTIVE_ADDR`): a reference WebGPU client with
    an honest WebGL2 fallback, and a binary viewport-tile protocol
    (`GET /tile`) that reuses `select_tier`/LTTB and re-requests the
    appropriate LOD tier on pan/zoom rather than re-sending the full series.
- **`CasWorkItemMetadata` native RPC (BUG-111)** — atomic compare-and-set on a
  WorkItem's non-authority SCHEDULING METADATA (`checkpoint_id` / `metadata` /
  `prio_bucket`), closing the capability gap left by
  `work_item_capability::validate_generic_method` (RMDD-29) unconditionally
  refusing a generic `CompareAndSetNodeFields` against any already-claimed
  WorkItem row. Runs inside the same durable WorkItem transaction as
  `ClaimWorkItem`/`RenewWorkItemLease` (commit-before-ack); returns one of
  three distinct outcomes — `applied` / `conflict` / `not_found` — never
  collapsed to a bool. The request can never touch `status`/`lease_owner`/
  `lease_epoch`/`fencing_token`/`tenant`, so it can never manufacture or
  extend native lease authority. `epistemic_graph.client.WorkItemClient.
  cas_metadata` is the Python entrypoint; agent-utilities'
  `work_item.py`'s `checkpoint_work_item`/`request_work_item_input`/
  `submit_work_item_input`/`set_work_item_priority` are its first consumers.
- **Engine-native QoS lanes (W2.4, CONCEPT:EG-KG.coordination.backpressure-busy-signal)** — generalized the EG-044
  admission gate from three method-derived classes to **four admission classes
  derived from the `eg2.` envelope's priority claim**:
  `Interactive > Orch > Hydration > Ingest`, mapped 1:1 from agent-utilities'
  `PriorityClass` currency (`interactive`/`orchestration`/`hydration`/
  `background_ingestion`; an absent/unknown claim ⇒ `Orch`, matching au's
  untagged-context semantics). The priority is a new **MAC-covered** claim
  (`RequestContextClaims.priority`, appended to `build_envelope_v2_bytes` as a
  distinct tag-`2` optional trailer after the tag-`1` node trailer — fully
  additive; an envelope without it encodes byte-for-byte as before), so a noisy
  principal cannot forge a higher class to defeat the admission ordering.
  - **Shed the lowest class first** — each class has a headroom ceiling; under
    pressure `Ingest` is shed (`BUSY`) before `Hydration` before `Orch`, leaving
    the reserved headroom for `Interactive`. Admission ordering, not FIFO.
  - **Per-principal token buckets, per class.** A lazily-refilled
    `(principal, class)` bucket bounds one noisy principal's sustained rate
    *inside its class*. A principal flooding `Ingest` is shed `RateLimited`;
    its `Interactive` bucket and every other principal's buckets stay full.
    Bucket maps stay bounded by the live-principal set (freed when a principal
    drains to zero in-flight).
  - **Per-class Prometheus metrics** (feature `metrics`):
    `epistemic_graph_qos_admitted_total{class}`,
    `epistemic_graph_qos_shed_total{class,reason}`,
    `epistemic_graph_qos_class_in_flight{class}` (queue depth), and
    `epistemic_graph_qos_class_dispatch_seconds{class}` (latency) — the
    noisy-neighbor SLO is now first-class-observable.
  - Opt-in and behaviour-preserving: unchanged unless `EPISTEMIC_GRAPH_QOS` is
    truthy (`EPISTEMIC_GRAPH_QOS_CAPACITY` / `EPISTEMIC_GRAPH_QOS_PRINCIPAL_QUOTA`
    tune it). Proven by a noisy-neighbor soak test asserting interactive p99 holds
    under a sustained ingest flood (the exact SLO shape the 2026-07-11 soak
    failed). The reference Python client (`epistemic_graph/client.py`) can carry
    the claim; the au-side `PriorityClass`-contextvar→claim wiring lands with W2.9.
- **Engine-native fleet server registry + heartbeat** (W2.5, CONCEPT:EG-KG.sharding.server-registry) —
  a push-registration RPC, `Method::RegisterServer` (idempotent: re-calling with
  the same `name` renews the lease — a heartbeat is just a repeat call), writes a
  REAL, queryable `:Server` graph node into `__commons__` — unlike the W1.1
  `NodeInfoStore`/`NodeInfoUpsert` cluster-topology store (deliberately NOT graph
  nodes, the placement O(N)-scan lesson), a `:Server` row here IS a first-class KG
  entity the fleet queries (`MATCH (s:Server)-[:PROVIDES]->(r:CallableResource)`),
  the SAME shape agent-utilities' config-sync ingestion
  (`knowledge_graph.core.engine_ingestion.ingest_mcp_server`) writes via Cypher
  `MERGE`. The server computes the absolute lease expiry from its own clock —
  never a caller-provided timestamp — and self-translates into a plain
  `Method::AddNode` against `__commons__` (`dispatch.rs`), so durability/audit/CDC
  are AddNode's own, already-proven machinery; a new periodic stale-lease reaper
  (`server::registry_reaper`, the engine's existing interval-task cadence —
  `EPISTEMIC_GRAPH_SERVER_REGISTRY_REAP_SECS`, default 15s, always armed) durably
  removes any `:Server` node whose lease has lapsed and emits the resulting
  `RemoveNode` CDC event, feeding the incident brain within one sweep interval of
  the lease actually expiring. Python-client-bound via
  `client.server_registry.register(name, url, resources=, ttl_secs=)`. On the
  agent-utilities side, `mcp/server_factory.py`'s `create_mcp_server` wires every
  one of the ~62 fleet MCP servers to self-register + heartbeat for free via its
  FastMCP ASGI `lifespan` (proven to run under every transport, including
  `stdio`) — no per-server opt-in; the config-file sync becomes a
  reconciler-of-record over the SAME RPC (long-TTL repair of drift / a
  never-self-registering third-party server) rather than the sole writer.
  Raft/cluster native-consensus wiring for this RPC is a tracked follow-up
  (`reports/issue-register.md` A12); the shipped single-node/`full` build is
  fully wired and tested.
- **`oidc_token` optional claim on the Python client** (ADR-4 decision 5 /
  W2.1-1, CONCEPT:AU-OS.identity.per-agent-on-behalf-delegation) — `epistemic_graph.client`'s
  `RequestContextClaims`/`validate_request_context` previously rejected
  `oidc_token` as an unsupported claim, even though the server has independently
  accepted+checked it (`EnvelopeV2.oidc_token`, `server::auth::bind_verified_identity`)
  since the `oidc` feature shipped — blocking agent-utilities' per-agent
  delegation (decision 5, RFC 8693 exchanged token) from ever reaching the wire.
  Mirrors `node`/`priority`'s optional-claim shape on the CALLER-FACING model, but
  rides the wire as a SIBLING top-level envelope field (matching the existing
  Rust decode shape) rather than a MAC-covered trailer: deliberately NOT folded
  into `build_envelope_v2_bytes` (no Rust changes needed) since the token's own
  RSA/JWKS signature is the trust anchor and `bind_verified_identity`
  independently cross-checks its subject/tenant against the SAME context — MAC
  coverage will add no real protection (see `EnvelopeV2.oidc_token`'s existing
  doc comment). agent-utilities' `GraphSession._apply_spawn_delegation` now
  forwards `SpawnDelegation.oidc_token` onto the envelope in `on`-mode delegation.

### Changed
- **Access tokens must name this server as their audience (`aud`) and their issuer (`iss`).** Up
  to 3.3.5 a token without `aud` or `iss` was accepted if its signature and expiry were valid. It
  is refused now, on the native protocol and on the SPARQL, graph store, KV cache, Iceberg,
  observability and policy surfaces, as is a token whose `nbf` lies in the future. Before the
  upgrade, check that your identity provider puts the configured audience into the access tokens
  of every client; in Keycloak this is an audience mapper. A refused token leaves the log line
  `identity token refused` with the reason. The server also does not start when the key URL or
  issuer of a surface is set and its issuer or audience is empty.
- **A node that an agent creates with Cypher, GraphQL, SPARQL, triples, SQL `INSERT INTO nodes`, a
  change envelope or a transaction belongs to that agent, like one created with `nodes.add`.** In
  3.3.5 such a node had no owner, so without a visibility of its own no agent could read it, not
  even its author. Now its author can read it, and unless the node is private so can every agent
  of the tenant that may read the graph. To keep a node private,
  create it with `_shared_scope: private`; SPARQL and triples cannot name that key, so create the
  node first, or write to a graph that only you may read. Nodes that the engine writes for an
  ingest, and nodes of a `System` identity, get no owner, as in 3.3.5.
- **A write statement or transaction sees and changes only what its caller may.** This holds for
  SPARQL updates, Cypher and GraphQL writes, RDF writes, the graph store protocol, change
  envelopes and transactions. Clearing a graph that holds rows of others needs the graph's owner
  or an administrator.
- **Eleven kinds of records are written only by the server's own identity.** They are
  `ApprovalReceipt`, `ApprovalReauth`, `ApprovalRule`, `ApprovalRuleSeed`, `ApprovalSpend`,
  `OrderConfirmation`, `PlaybookRun`, `FleetServerRegistration`, `FleetServerRegistrationEvent`,
  `WalletEffectReservation` and `governance_rule`; `Introspect` lists them as `protected_kinds`.
  Any other identity, an administrator too, is refused when it creates, changes or removes such a
  record, also when the write would change nothing; when it writes an edge to or from one; and
  when it clears or deletes a graph that holds one. One such row refuses the whole batch, change
  envelope or transaction. Reading is unchanged. A program that wrote these records itself must
  use the operation of arbora that owns them.
- **Only the bound importer imports a pack.** If your deployment now imports with another identity, the import is refused with
  `IMPORTER_MISMATCH`, which names the bound importer and the caller. A pack
  administrator binds the new one with `ConnectorPack.Bind`.
- **A damaged tenant catalog stops the start.** Earlier versions started without `catalog.redb` and
  did not find a graph that had been moved to another shard. The start is now refused with
  `TENANT_CATALOG_UNUSABLE`, and `medulla-server store-upgrade catalog-rebuild <data-dir>` writes
  the file again.
- **A deleted graph leaves only its audit record.** Earlier versions kept some rows, such as write
  counts and run checkpoints, and a new graph of the same name found them.
- **A stop ends with exit code 0 only when every store is closed.** The engine now waits for each
  store, however long that takes, and says every 10 seconds which one it waits for. After a store
  was written, its rows are read once while it closes, so a large store can need minutes. Give the
  engine a termination grace period that is longer. `Shutdown complete` and exit code 0 mean that
  every store is closed. Exit code 75 means that one is not; the log names it. No answered write is
  lost then, and the next start repairs and reads that store. A second stop signal ends the engine
  at once with code 75. Every store is closed before its rows are read, so an engine that is killed
  while it reads has closed its stores: the next start reads them again and repairs nothing.
  How long the reading takes depends on the size of the stores and on the disk: allow one minute
  and, for every GB in the data directory, 1000 seconds divided by the read rate in MB/s. A
  store of 4 GB on a disk that reads 15 MB/s needs a grace period of about 6 minutes, one on a
  disk that reads 500 MB/s about one minute. With a shorter one nothing is lost, but the next start
  reads the stores instead, so allow its startup check the same time.
  Allow 10 seconds more when slow requests or long polls run at that moment.
- **A client that sends during a stop is told to retry.** An open connection answers `BUSY` from the
  stop signal on, and the requests that run get their answer, and answered reads their audit record,
  before the stores close. Before, such a
  client could read `ACCESS_DENIED` or an internal error (MEDULLA-DURABLE-KERNEL-R006.10).
- **Media records need an encryption key.** Set `MEDULLA_ENCRYPTION_KEY` before the first start of a
  server that stores media records. Without it, the server refuses to write one with
  `MODALITY_DATA_KEY_REQUIRED`. A store that already holds data refuses a new key.
  The compose files now ask for this key. For a volume that was filled without a key, remove the
  line; the server refuses to start with a key it did not have before.
- **A graph that can not be loaded is no longer "not found".** Requests on it, and a create with its
  name, are refused with `GRAPH_UNREADABLE`. Its rows stay in the store and the server log names
  the cause. A delete removes the rows, so only an administrator of the engine may delete it.
- **The first delete of a large graph can answer `PARTIAL_MATERIALIZATION`:** the graph is loaded first.
  Repeat the call with the same idempotency key.
- **A refused `Backup` or `Restore` says why.** The answer has the code `BACKUP_REFUSED` and one sentence
  for the check that failed. The server log has the details under the same `error_ref`.
- **A backup and a move of a graph between shards no longer run together.** The one that starts second
  is refused (`BACKUP_REFUSED` or `BACKUP_RUNNING`). Repeat it when the first one has ended.
- **A move of a graph that was cut off can be finished.** When the server stopped after the graph got
  its new shard and before its last step, the graph refused every write with `STALE_FENCE`, and the
  same move again did nothing. The same move again now finishes it.
- **After a restore every client must read again before it writes.** A version a client read before the
  restore can exist again with other content. The server does not check this.
- **The server refuses node and edge properties that it could not read back.** The write is refused
  on every way into the store, also when a whole graph image is written.
- **Before you change `GRAPH_SERVICE_AUTH_SECRET`: earlier media records are lost to the server.**
  They are sealed with a key that comes from this secret, the tenant and the policy version
  (`MEDULLA_POLICY_VERSION`). After a change of one of them the server no longer finds the earlier
  media records and reports no error. Keep the old value: with it the records are shown again. If
  you must change the secret, for example because it was disclosed, ingest the media again.
- **What the engine stores, it can read again.** A write whose answer or request held more than
  one million values was stored, and the store then refused to open at the next start. Reader
  and writer now share one limit: a stored mutation record may hold 64 MiB, a write over it
  refuses with `ENGINE_RESOURCE_EXHAUSTED` before anything is stored. A graph holds up to 384 MiB of node vectors, about 78,000
  vectors of 1,024 numbers or 209,000 of 384; a write over it is refused and named. If stored
  vectors can not be read, the graph serves its rows, refuses vector reads, vector writes and
  writes that depend on them, and keeps the bytes; `Health` names it and the gauge
  `medulla_vector_stores_unreadable` counts it.
- **A backup says what it leaves out.** The answer of `Backup` names in `excluded_stores` each
  store on disk that the bundle does not carry, with the reason: time series, jobs, statecharts
  and blobs among them. For a full copy, stop the engine and copy the data directory.
- **A copy of a store that was not closed cleanly can be rebound.** `store-upgrade rebind`
  recovers such a copy first when it holds the bytes of its source; the source is not written.
- **The Python lease client reads the whole answer.** `capacity_leases.acquire` returns
  `queue_position`, `.status` returns `transitions`, and both accept build slots.
- **RDF writes work in a graph that holds job results.** The result rows of an analytics job are
  not RDF resources. Version 3.3.5 refused every RDF write to a graph that held one; now the
  write reads the RDF resources of the graph and leaves the other rows out.
- **A job whose result can not be stored no longer blocks other jobs.** It waits, at most a
  minute at a time, before it runs again. It succeeds when it finds its own result in the graph.
  When the graph holds another operation in its place, it fails with the reason
  `publication_conflict`.
- **This version runs as one server.** The server now refuses to start with any `MEDULLA_RAFT_*`
  setting, `MEDULLA_REPLICA_PRIMARY` or `MEDULLA_REPLICATE`, because this build has no
  replication, and it names the setting. Version 3.3.5 had no replicated deployment either: the
  published server ignored these settings and ran as one server, and a build with the `cluster`
  feature accepted no value of the required `MEDULLA_ADVERTISED_CLIENT_ADDR`. Remove these
  settings before the upgrade.
  A known limit of several Raft groups stays for 3.3.7: a transaction over several groups does not
  hold its rows between prepare and commit (MEDULLA-CLUSTER-R013.6). One server is not affected.
  A known limit of branches stays for 3.3.7: when `main` removes an edge, or writes one as part of a batch, after
  a branch was cut and the branch then writes between the same nodes for the first time, the merge writes the
  edge of the branch and names no conflict (MEDULLA-BRANCH-MERGE-R012.1).
  A known limit of one request stays for 3.3.7: it may hold 1,000,000 MessagePack values, and a larger one is
  refused as `invalid or over-complex request encoding`. A connector pack of about 10,000 entries fits; for a
  larger one raise `MEDULLA_MAX_MSGPACK_ITEMS` (at most 4,000,000) (MEDULLA-CONTRACT-R098.1).
  A known limit of batches stays for 3.3.7: `BatchUpdate` takes longer the more rows its graph holds. 100,000
  nodes in batches of 2,000 take 22 s in an empty graph and 92 s in one of 700,000
  (MEDULLA-DURABLE-KERNEL-R064.9).
- **Filters on declared source columns go to the source.** When a foreign source is registered
  with declared columns, a `WHERE` directly after the scan on a declared column is now
  evaluated by the source, also when the column has the same name as a node property (`name`,
  `type`). Such a query now filters on the source's column. Registrations without declared
  columns do not change.
- **The Agent Library reaches the graph.** Published agents, A2A agent cards, guardrail rules and
  model profiles are now written to the tenant's graph as the member who published them. A row
  whose publisher holds no role in the tenant is rejected once and does not hold up the others.
- **A shape that only warns is recorded.** A write that breaks a shape with the severity
  `sh:Warning` commits, and `IcvViolations` returns the warning. A library member without a
  declared capability and a model profile without a measured shell proficiency or stopping
  behaviour are such warnings; they were refused before.
- **`:contextWindow` is now `:contextWindowTokens`.** The ontology property has the name the
  model profile shape reads. Change queries that read the old name.
- **Digests of a plan from an earlier `EXPLAIN` are not accepted for a foreign read.** The digest
  of a plan no longer depends on the order in which its keys were written, so it differs from the
  one 3.3.5 returned for the same plan. A query over a foreign read that was opened with the old
  digest is refused with `FOREIGN_READ_QUERY_MISMATCH` or `FOREIGN_READ_PLAN_MISMATCH`. Run
  `EXPLAIN` again and open the read with the digests it returns.
- **Documentation points at the Medulla names.** Prose, links and deployment
  examples in `README.md`, `docs/`, `specs/README.md` and `docker/` now use the
  current repository, Pages, PyPI and container names: `Knuckles-Team/medulla`,
  `knuckles-team.github.io/medulla/`, `medulla` / `medulla-stem` on PyPI, and
  `medulla` / `medulla-stem` container images. Stable identifiers are untouched
  by this change: the `epistemic_graph` import module, the
  `epistemic-graph-server` executable, the `epistemic-graph` Cargo package,
  `EpistemicGraph*` types, `EPISTEMIC_GRAPH_*` environment keys,
  `epistemic_graph_*` metric names, and the `epistemic-graph` OIDC audience and
  runtime socket paths. Earlier entries in this file keep their original
  wording, because they record what shipped under those names.
- **2.27 release-qualification disclosure (EH-308).** The differential
  `jscpd` gate is intentionally red for this release by the 2026-09-20
  operator ruling: against the publication base at `origin/main` it reports
  306 new path-pair identities after the large module-splitting series. The
  absolute census moves in the healthy direction at the same time — clone
  percentage improves from 3.66% to 3.02% and clone count falls from 3,129
  to 2,894 — so this is a disclosed measurement-identity exception, not an
  allowance for growing duplication. EH-308 remains open for 2.28 to replace
  or repair the differential identity so it survives rename-and-restructure;
  every other 2.27 release gate remains binding.
- **Breaking: typed result construction is now contract-governed** —
  `ResultPayload::raw` is no longer part of `eg-types`' supported public
  construction surface. External integrations must use a declared result marker
  through `ResultPayload::of_ref` or `ResultPayload::of_dynamic`, or use
  `ResultPayload::scalar` for declared scalar results. The public `Raw` wire
  variant remains available for decoding and compatibility; served source is
  gated against using it as an unclassified construction bypass.

### Fixed
- **Python client `ingest_stream` item bound was stale against the server** — the server's
  `MAX_INGEST_STREAM_ITEMS` (the worst-case item count the 4096-byte Raft result envelope
  admits, `6 + 83n <= 4096`) had already moved from 61 to 49, but
  `epistemic_graph/client.py`'s `ingest_stream` validation, docstring, and `ValueError` message
  — and `docs/architecture/modality_serving.md`'s operation table — still said 64, so the client
  will accept a batch of up to 64 records that the server was guaranteed to reject. Both now
  read 49. Added `require_ingest_stream_item_bound` (`scripts/check_p2_modality_architecture.py`,
  wired into the `P2 modality architecture gate` pre-commit hook via
  `require_modality_client_surface`) so the client's three literals must agree with each other
  and with the server's `MAX_INGEST_STREAM_ITEMS`, with drift-detection tests in
  `tests/test_e1_guard_wiring.py` proving the check fails closed on both an internally
  inconsistent client and a client that has drifted from the server.
- **MQTT delivery latency was scheduling-dependent, not event-driven (EG-281, GOC-70)** — `server::mqtt_wire::tests::eg281_listener_connect_subscribe_publish_deliver_roundtrip`
  was the last failure in the facade-full suite (1023 passed / 1 failed
  unconstrained), racing a 5s delivery timeout against the subscriber
  connection's internal delivery pump, which only ran on a blind 200ms poll
  tick. Diagnosis: 3/3 passes under `taskset -c 0,1` (the CI-equivalent
  2-core constrained gate) across two independent matrix runs, only
  flaky-failing on a multiple-core host running the ~1000-test `--lib` suite at
  full host parallelism — the GOC-70 defect class (assert what's true
  in either case of scheduling), not a routing/dedup/wire-codec defect (the other
  9 `eg281_*` unit tests covering packet parsing/encoding were never
  affected). Fixed structurally in `src/server/mqtt_wire/mod.rs`: `accept_loop`
  now holds one listener-wide `tokio::sync::Notify` (valid because a listener's
  broker exchange is fixed for its lifetime), the `PKT_PUBLISH` handler calls
  `notify_waiters()` once its `PublishIdempotent` engine call has committed,
  and `handle_connection`'s subscriber read loop races `read_packet` against
  BOTH that notify (fast path — wake immediately on a same-listener publish)
  and the original 200ms tick (unchanged fallback for a backlog already
  pending at SUBSCRIBE time or a publish from elsewhere sharing the graph, and
  the hang-guard if a wakeup is ever missed, since `notify_waiters` wakes only
  already-parked listeners and stores no permit). No timeout was widened as
  the fix.
  Also re-validated all 55 entries in `scripts/facade_full_test_baseline.txt`
  (the facade-full test ratchet) against the same CI-faithful run: 54 already
  passed (fixed by later commits without the baseline ever being re-shrunk)
  and this was the last one. With the baseline now empty, retired the ratchet
  as the enforcement mechanism — `.pre-commit-config.yaml`'s `cargo-test-full`
  hook now runs the identical absolute-green command
  `.github/workflows/release.yml`'s "Test (facade full)" step runs, instead of
  `scripts/cargo_test_ratchet.py`. That divergence (CI ran the raw, absolute
  command against a suite the local ratchet quietly passed over 55 baselined
  failures) is why publishing had been dark since 2.23.0; a green local
  pre-push now implies a green CI run for this step by construction, not by
  convention. `scripts/cargo_test_ratchet.py` is left in place, unwired, for a
  future legitimate red-main episode.
- **Cypher anonymous-node inline-property-map audit (W0.8, CONCEPT:EG-KG.query.anon-propmap-parity)** — investigated a
  reported footgun where `MATCH (:Label {k: $v})` (an anonymous node pattern
  carrying an inline property map) was believed to silently under-match relative
  to the identical pattern with a bound-but-unused variable
  (`MATCH (n:Label {k: $v})`), per defensive workaround comments in
  agent-utilities' `orchestration/manager.py` and `agent_digital_twin.py`.
  Diagnosis found `resolve_match`/`walk_hops`/`bind_target_node`/
  `node_props_match` already apply label + inline-property constraints
  uniformly in either case of `NodePat.var` — true since the read-side inline
  prop-map's original introduction — so the differential does not reproduce
  against this engine. Added a permanent parity test suite
  (`crates/eg-query/src/cypher/exec.rs`) asserting byte-identical results
  between the anonymous and bound-variable forms across every pattern position
  (start/hop-target/multi-hop-interior), `$param` vs inline literal, multiple
  properties, labels, WHERE, and `OPTIONAL MATCH`, over two graph fixtures —
  as a permanent regression gate. Corrected a stale doc comment on `NodePat`
  (`plan.rs`) that incorrectly claimed "the read parser always leaves
  [`props`] `None`" (obsolete since inline read-side property matching was
  added) and a stale `cypher/mod.rs` module doc describing an outdated
  VF2-based execution strategy no longer used by the incremental-walk executor.

### Added
- **Node-bound envelopes — replay protection under replication** (W1.9, ADR-3 of
  `reports/wave1/ADR-scale-trio.md`). The `eg2.` envelope's `RequestContextClaims`
  gains an optional `node` claim naming the target cluster node a client minted the
  envelope for; `validate_context_claims` exact-matches a present claim against the
  receiving node's own identity (`server::auth::node_identity` — the `raft` feature's
  `EPISTEMIC_GRAPH_RAFT_NODE_ID` when clustered, else `EPISTEMIC_GRAPH_NODE_ID`
  defaulting to `single`) BEFORE the nonce/replay check, so an envelope captured and
  replayed against a different node fails fast (`NODE_MISMATCH`) at zero
  consensus/replication cost — same-node replay is still caught by the existing
  ledger. New tri-state `EPISTEMIC_GRAPH_REQUIRE_NODE_BINDING` (`off`/`warn`/`on`,
  default `warn`) governs an ABSENT claim only; a present claim is always
  exact-matched in either case of mode. The wire change is genuinely additive — the
  node-claim bytes are appended to the MAC-covered canonical encoding only when
  present, so an envelope from a client that predates node binding (or the
  untouched `clients/js`/`clients/go` bindings) encodes byte-for-byte identically to
  before. Python client/pool gain `node_id` connection metadata
  (`EpistemicGraphClient.connect(..., node_id=...)`,
  `ConnectionPool`/`ShardRouter(..., node_id=/node_ids=)`) so the minted envelope
  carries it automatically once known; a caller can still override per-task via
  `use_verified_context`.
- **Raft cluster-membership admin RPC** (CONCEPT:EG-KG.storage.kg-kg-2 —
  `cluster_deployment.md` §5 item 2). `MultiRaft::add_group_learner` /
  `change_group_voters` (the openraft add-learner / change-membership primitives,
  split out of the pre-existing `add_group_member`) are now reachable at runtime
  as `Method::RaftAddLearner` / `Method::RaftChangeMembership`, gated
  `admin:cluster` and leader-only (a follower answers `OPERATION_REDIRECTED`
  naming the current leader). Closes the gap where a fresh node can never
  actually be attached to a live cluster outside the in-process test harness.
  New `epistemic_graph.client.RaftAdminClient` (`client.raft_admin.add_learner` /
  `.change_membership`).
- **`GetEdges` overload guard + `GetEdgesPage` keyset pagination**
  (CONCEPT:EG-KG.ingest.resets-socket-so-assimilation — the edge-count sibling of the existing `GetNodes` guard).
  `GetEdges` now refuses a full-graph dump past `EPISTEMIC_GRAPH_MAX_RESPONSE_EDGES`
  (default `50_000`) with a typed `RESULT_TOO_LARGE` error instead of
  materializing every edge's property blob into one gigabyte-scale response
  frame. New `Method::GetEdgesPage { after, limit }` pages edges ordered by
  `(source, target, ordinal)` — `ordinal` distinguishes parallel edges under one
  `(source, target)` pair, mirroring the durable row key — so a full edge walk
  stays bounded. New `GraphCore::get_edges_page` (a cached, lazily-built sorted
  key index, invalidated on every write). Python:
  `client.edges.list_page(limit, after=...)`.
- **`Vf2SubgraphMatch` result budget** (CONCEPT:EG-KG.mining.gspan-frequent-subgraph). The VF2 subgraph-isomorphism
  backtracking search is NP-hard with no bound otherwise; `Method::Vf2SubgraphMatch`
  now takes `max_results`/`max_steps` (`0` ⇒ the engine's conservative built-in
  defaults, 1,000 matches / 2,000,000 candidate-pair attempts) and the response
  carries a `truncated: bool` reporting whether the search stopped early against
  either budget. Python: `client.graph.vf2_subgraph_match(pattern, max_results=,
  max_steps=)` now returns `{"matches": [...], "truncated": bool}`.
- **Cypher AST/plan cache** (W1.8, CONCEPT:EG-KG.query.dep-free-behind). `exec_cypher_params`
  reparsed the identical query TEXT on every call even though parsing is
  schema-independent — `parser::parse` takes no graph/view argument, and a
  `$param` stays a symbolic `PropVal::Param`/`ListExpr::Param` node in the AST,
  never inlined at parse time. Added a bounded, process-wide LRU plan cache
  (`crates/eg-query/src/cypher/plan_cache.rs`, the same hand-rolled
  `HashMap`+`BTreeMap` recency idiom as `eg-core::result_cache` — no new
  dependency) keyed on the exact query text, caching an `Arc<CypherQuery>` so a
  hit is a refcount bump, never a tree clone. Schema-independence means the
  cache NEVER invalidates on a graph write — there is nothing for a write to
  invalidate — so ONE instance safely serves every graph/tenant/caller. Sized
  by `EPISTEMIC_GRAPH_CYPHER_PLAN_CACHE` (default 256 entries, `0` disables).
- **Live-CEP → broker push bridge** (W4.10, extends `CONCEPT:EG-KG.query.protocol-types`/EG-299).
  `CepSubscribe`'s standing queries can previously only be drained via `CepPoll`
  (long-poll). A standing query's matches can now ALSO be genuinely PUSHED: when
  `EPISTEMIC_GRAPH_CEP_BROKER_EXCHANGE` names an exchange, every match is
  also published — topic-routed, routing key = the subscription id — onto
  that exchange in `__commons__`'s broker, so an already-connected AMQP/MQTT/STOMP
  consumer (the three existing wire adapters' own poll-driven push pumps) receives
  it with no further client action, and any RPC client can equally `BrokerConsume`
  it. Purely additive over `CepSubscribe`'s registration path (`src/server/cep.rs`);
  never touches the CDC write-path hook, so the per-write cost is zero whether or
  not this is armed. Unset (default) ⇒ `CepPoll`-only behavior, unchanged.

### Fixed
- **Audit-chain cold-seed tail lookup is now a bounded seek, not a forward scan**
  (CONCEPT:EG-KG.storage.embedded-store). `append_audit_entry`'s cache-miss path (first touch of a
  graph's audit chain since open/restart) walked `(graph, 0)..` forward to the
  end of the chain to find the tail — O(chain length). Rewritten as the bounded
  reverse range `(graph, 0)..=(graph, u64::MAX)` + `next_back()` (the same
  pattern `scan_next_edge_ordinal` already used for edge ordinals) — one B-tree
  seek, O(log chain length), in either case of how long-lived the graph's audit
  chain is.
- **Non-Linux / restricted-`/proc` RAM-cap default is no longer unbounded** (W1.8,
  CONCEPT:AU-KG.backend.b-auto-size). `autosize::default_node_cap` returned `0`
  (unbounded) whenever `total_ram_bytes()` can not read `/proc/meminfo`
  (non-Linux, or a restricted/sandboxed `/proc`). That default was worse than
  merely unbounded: `GraphCore::lru_eviction_candidates` treats a cap of literal
  `0` as "evict every resident node," not "no cap," so an undetectable-RAM host
  will have swept every graph down to empty on every memcap sweep. Now falls
  back to the SAME conservative cap a real 1 GiB Pi gets (a real Pi always reads
  `/proc/meminfo` successfully, so this branch only fires on a genuinely
  unmeasurable host); a startup `tracing::warn!` now states RAM was undetectable
  and which cap was chosen. Override remains `EPISTEMIC_GRAPH_MAX_NODES_PER_GRAPH`.
- **`eg-alignment` resolved through the real CAS backend; in-memory stub removed**
  (W4.7 / M3, CONCEPT:EG-P1-3). `eg-alignment` shipped a dependency-free
  `InMemoryResolver` as its only `EvidenceResolver` implementation, while the
  real implementation (`CasEvidenceResolver`, `src/server/blob/cas_resolver.rs`)
  had lived in the facade since the `alignment` feature landed — but nothing
  proved an `eg_alignment::AlignmentGraph` cross-modal JOIN resolving through
  it, only single, disconnected loci. Removed `InMemoryResolver` (No-Legacy: no
  consumer outside this crate's own tests); its unit tests and dev-dependency
  integration test now use a private, non-exported `FixtureResolver` double to
  keep exercising the `EvidenceResolver`/`AlignmentGraph` mechanics this crate
  owns (it still cannot link the blob CAS by design — a leaf crate below the
  server). New `cas_resolver.rs` test
  (`alignment_graph_cross_modal_join_resolves_through_cas`) builds a
  doc-span/image-region/claim `AlignmentGraph` (`CoOccursWith` /
  `SupportsClaim`), commits DISTINCT fixture content per evidence hop to a real
  CAS (`RedbChunkStore::open_temp`, no live services), and proves both hops
  resolve through the SAME `CasEvidenceResolver` production path
  `ExplainEvidence` uses — a real UTF-8 excerpt for the doc span, a real CAS
  digest reference for the image region — while `path_exists` proves the
  directed doc-span -> image-region -> claim join.

### Added
- **SHACL validation completeness: `sh:sparql`, `sh:closed`, and native-write ICV
  (W4.13, CONCEPT:EG-KG.ontology.concept-6 / CONCEPT:EG-KG.ontology.rdf-update-guard).**
  - `sh:sparql` (W3C SHACL-SPARQL): a new pre-binding-aware SPARQL 1.1 SELECT
    evaluator (`crates/eg-shacl/src/sparql.rs`, its own `spargebra` dependency —
    no ShExJ/GraphView involved) genuinely pre-binds `$this`/`$PATH`/
    `$shapesGraph`/`$currentShape`, resolves `sh:prefixes`/`sh:declare`
    transitively through `owl:imports`, and turns every projected solution row
    into one `ValidationResult`. Builds the spec permits declining
    (aggregates, `MINUS`, `VALUES`, non-`SILENT` `SERVICE`, property paths,
    `EXISTS`, arithmetic) fail the validation run (`Err`) rather than silently
    mis-evaluating.
  - `sh:closed` + `sh:ignoredProperties` now enforced (`validate.rs`).
  - `validate`/`validate_icv`/`check_write` and friends are consequently
    fallible (`Result<_, String>`); `server::handlers::rdf` updated for the new
    signature.
  - Fixed a latent `sh:conforms` spec bug found while building the W3C fixture
    tests: was "no `sh:Violation`-severity result," the W3C-normative rule
    (confirmed by the vocabulary itself and the official test suite's
    `severity-001`/`002` + `sparql-003`) is "no result of ANY severity." No
    existing test encoded the old rule, so this was a silent, unexercised gap,
    not a masked regression.
  - ICV witness generation extended: an `sh:sparql` violation's witness is the
    constraint's own `sh:select` text; `sh:closed` gets a dedicated witness
    naming the offending predicate.
  - Proven against 20 fixtures pulled verbatim from the official W3C SHACL test
    suite (`crates/eg-shacl/tests/w3c_sparql_closed.rs`): 18/20 match the
    suite's expected outcome exactly; the other 2 are documented, non-panicking
    deviations where this engine evaluates (one proven correct) rather than
    declining a nested sub-`SELECT`/`SELECT *`.
  - **ShExC (compact syntax) parser** (`crates/eg-shex/src/compact.rs`): a
    hand-rolled lexer + recursive-descent parser producing `Schema` directly
    (no ShExJ round-trip) — `PREFIX`/`BASE`, `START=`, shape combinators
    (`AND`/`OR`/`NOT`), node constraints, triple constraints with cardinality,
    `EachOf`/`OneOf`, `CLOSED`/`EXTRA`, inverse (`^`). `Schema::from_shexc`;
    round-trip-proven equal (structural `PartialEq`) to an equivalent
    programmatic `Schema` build (`crates/eg-shex/tests/compact.rs`).
  - **ICV extended to native (non-RDF) writes** — Cypher `CREATE`/`SET`/
    `DELETE`, `CompareAndSetNodeFields`, and any other mutation on the
    gateway's staged/diffable commit path now enforce the same registered
    per-graph integrity policy the RDF write path does, gated by the new
    `EPISTEMIC_GRAPH_ICV_NATIVE_WRITES` env var (two-level opt-in: the gate
    AND the graph's own registered policy; see AGENTS.md). A rejection carries
    the same witness-bearing detail; non-opted-in graphs and a disabled gate
    are byte-for-byte unaffected. `server::icv_guard::check_native_write`,
    proven by 5 unit tests built from bare `GraphCore::add_node`/`add_edge`
    primitives, no RDF/Turtle involved.
  - Existing `eg-shacl`/`eg-shex` test suites stay green throughout.

---

## [2.23.1] - 2026-07-18 — Exact certification and protocol hardening

Includes the ecosystem-use gap-fill, exact mutation fault/restart and
performance certification harnesses, canonical typed-float signing, stricter
time-series validation, release privacy controls, and the pinned Rust toolchain.

**Ecosystem-use gap-fill (Python client wire-first gaps).**

Closes wire-first gaps the synergy-skills audit found: real, server-tested engine
capabilities with no Python-client caller. All additive; no default/small-footprint
build affected.

### Added
- **Epistemic Operations Protocol v1 engine projection.** `eg-types` now owns
  generated strict serde DTOs for the twelve shared agent/engine operations
  contracts and
  pins the authoritative catalog through a generated digest/ordered-field
  manifest. A source-only CI gate checks all 23 bound objects and rejects
  unknown-field drift without compiling the engine or adding a runtime package.
  Placement, ClaimWorkItem, provenance evidence, and placement redirects now
  serialize those DTOs instead of independent JSON shapes.
- **One served KnowledgeBatch protocol across all seven query families.**
  `Method::KnowledgeStream` now opens/resumes graph, SQL, RDF, vector, time-series,
  analytics-job, and cross-modal results through the same bounded Arrow adapter. Its cursor is
  bound to checked authority, query, complete result snapshot, schema, and batch size and is
  routed only after graph ACL/RLS/materialization/placement checks. Arrow is the
  sole result projection; every client uses one native result plane.
- **`ExplainBelief.disclosure_level` reachable from the client.** `QueryClient.explain_belief`
  gains a `disclosure_level` param (`"Full"`/`"Skeleton"`/`"ExistenceOnly"`) — the wire field
  and server handler already existed (EPI-P3-4/L51); only the client had no way to set it.
- **The durable analytics-job plane reachable from the client.** New `JobsClient` sub-client
  (`client.jobs.submit/status/cancel/resume`, feature `jobs`) plus the general
  `client.cancel_request` (`Method::CancelRequest`) — both were server-implemented but had no
  Python sender, baselined in `tests/protocol_unbound_baseline.txt`.
- **Causal `observe`/`counterfactual` wired end to end (EPI-P3-6).** `Method::CausalEstimate`
  gains a `mode` field (`Intervene`/`Observe`, `#[serde(default)]` `Intervene` — byte-for-byte
  the pre-`mode` behavior) reaching `eg_epistemic::CausalGraph::observe`; a new
  `Method::CausalCounterfactual` reaches `CausalGraph::counterfactual` (Pearl's point-
  counterfactual recipe). Both gated `epistemic-causal` at the handler, `epistemic` at the wire
  level (same build-tier fallback convention as `CausalEstimate`'s existing do-intervention).
  Client methods `QueryClient.causal_estimate(..., mode=...)` / `causal_counterfactual`.
- **Standalone Dung argumentation conflict resolution (EPI-P3-7).** New
  `Method::ResolveConflict { node_ids, semantics }` (`"grounded"`|`"preferred"`|`"stable"`)
  reuses `eg_epistemic::tms::{grounded_extension,preferred_extensions,stable_extensions}` —
  previously reachable only COMPOSED inside `Method::EpistemicStatus` — to report, for each
  requested id, whether it survives/is defeated/stays undecided under the chosen semantics,
  plus the raw extension set(s). Gated `epistemic-tms` at the handler, `epistemic` at the wire
  level (same build-tier fallback convention as `EpistemicStatus`/`WhatChanged`). Client method
  `QueryClient.resolve_conflict(node_ids, semantics=...)`.

### Changed (WS-1b — 2026-07-12)
- **One current redb shard layout.** Every shard count now uses indexed
  `graph-<n>.redb` files, including `graph-0.redb` for K=1. Server and embedded
  startup reject the retired unindexed filename, mixed layouts, sparse indices,
  non-canonical names, and non-regular shard files. The bounded offline
  `migrate-shards --shards 1` path is the sole reader that converts retired K=1
  state, and portable backup format 4 records only the canonical layout.
- **Checked request authority is a single strict contract.** `eg2.` is the sole
  served envelope. Startup requires the `security` feature, a non-empty secret,
  exact audience/tenant/policy values, durable replay state, and a trusted signer
  registry. Native federation signs the same complete context and requires TLS
  for routable targets. Auxiliary listeners are loopback-only.
- **Fresh-store RBAC bootstrap is explicit and narrow.** An empty durable policy
  permits only signer-backed `eg2.` self-registration in `__commons__` as
  `System`, with no teams, roles, or delegation and exactly the
  `security:bootstrap` scope. Normal durable RBAC applies after the first rule.
- **`epistemic-redaction` and `evidence-graph` folded into the default `full` build.**
  Neither pulls a new heavy dependency nor runs expensive recompute (both ride
  `epistemic`/`security`, already in `full`), so a standard build now serves
  `Method::ExplainBelief`'s `disclosure_level` (policy-aware proof redaction) and
  `Method::ExplainEvidence` (multimodal evidence citation resolver) with no extra build
  flags. `epistemic-tms` (paraconsistent TMS + Dung argumentation — NP-hard-in-the-worst-
  case extension search) and `epistemic-causal` (genuine Pearl do-calculus) were
  originally left opt-in/HEAVY, reachable via `--features epistemic-tms` /
  `--features epistemic-causal`, but have since been folded into the default `full`
  build alongside the other epistemic-substrate surfaces.
- **RLS is unconditionally default-deny (EG-P0-6).** Every served read filters
  before query execution. Unowned, undecodable, and untagged rows are hidden
  unless explicitly public or authorized by owner/grant policy. The runtime
  posture toggle and permissive builder path were removed.
- **EG-side OTEL epistemic span attributes.** No span previously wrapped the epistemic query
  handlers, so `src/server/handlers/query.rs`'s `explain_belief`/`explain_belief_redacted_wire`/
  `epistemic_status_wire`/`explain_evidence_wire` each now open a
  `tracing::debug_span!("epistemic.<op>", ...)` (the exact same `debug_span!(...).entered()`
  idiom `write_coalescer.apply_batch`/`ann_index_build` already use) carrying
  `epistemic.confidence`, `epistemic.status`, `epistemic.contradiction_count`, and
  `epistemic.policy_labels` — sourced from the already-computed proof tree/`EpistemicStatus`/
  redaction result (a new `eg_epistemic::classify_policy_labels` free function, extracted from
  `contract.rs`'s existing `policy_labels()` logic, derives the label; no new epistemic
  computation). Additive only: a build without `otel`, or a process with no
  `EPISTEMIC_GRAPH_OTLP_ENDPOINT` configured, is unaffected — these are ordinary `tracing`
  spans exported by the SAME OTLP layer `otel.rs` installs, matching the existing
  `tracing::` idiom exactly).

---

## [2.20.0] - 2026-07-11 — Universal Modality, Distributed Planes & Epistemic Differentiation

Closes out the Epistemic OS Hardening program's Phases 1-3 plus two "exceed" tracks on top
of 2.19.0's trustworthy core. Phase 1 gives every data modality a mandatory conformance
contract and wires the served planner directly to its persistent indexes; Phase 2 adds a
real multi-group distributed plane (placement authority, durable analytics jobs, lakehouse
lineage); Phase 3 makes the engine's `RowSet` result surface epistemically self-aware
(universal claim/evidence writeback, truth maintenance, calibrated causal reasoning, policy
redaction, bitemporal explainability). All of it is additive and feature-gated — the
default `full` build is unchanged; every new surface here needs an explicit opt-in feature.
Also closes out 2.19.0's EG-P0-2 mutation-gateway rollout in full.

### Fixed — EG-P0-2 mutation-gateway rollout closeout (Phase 0 loose end)
- **Every mutating `Method` is now either gateway-routed or documented `JUSTIFIED_NA`
  (0 open/unjustified).** The L11 rollout batches (`src/server/mutation.rs`) grew
  `MutationPlan::GATEWAY_ROUTED` from the initial 7 methods to ~80 (plain graph-core CRUD,
  the broker/stream family, both runtime-conditional families —
  `GraphLearnFit`/`GraphLearnPredict` and every writeback-capable `Mine*` — plus, in the
  final batch, `Sql`/`CypherQuery`/`GraphQl` via a new `commit_conditional_mutation_async`
  and `AddTriples`/`RemoveTriples`/`DropNamedGraph` at the RDF dispatch site). Every
  remaining mutating method is triaged into `JUSTIFIED_NA` with a real architectural reason
  (registry-lifecycle op, cross-shard/cluster admin action, process-global registry, OCC
  txn self-routing, a separate durability domain such as `series.redb`/`blob.redb`/
  `kv.redb`) — `RunRules` was found to be genuinely read-only and corrected in the policy
  table itself rather than routed. `OPEN_NOT_JUSTIFIED` is now a machine-checked-empty
  const (`mutation::tests::gateway_routed_set_matches_mutating_policy_surface`), so a
  future mutating method that is routable-but-unrouted is a hard test failure, not a silent
  gap.
- **`docs/capabilities.generated.md` regenerated** off the above: the WAL-durability-gap
  count drops from 18 to **9 remaining** (`FromMsgpack`, `ClearLedger`, `ApplyLedger`,
  `CompactNodesByType`, `RunDatalogReasoning`, `Reconcile`, `ApplyMutation`,
  `ApplyMultisigMutation`, `IcvConfigure` — each already documented as recomputable/
  bulk-restore/CRDT-merge and not lost data in practice, but still open WAL-log gaps).

### Added — Phase 1: universal modality/work contracts
- **`eg-modality` mandatory runtime registry + 12-point TCK (EG-P1-1).** Every
  `ModalityContract` implementer now self-registers (`register_modality`/
  `registered_modalities`) via the `modality_conformance_tests!` macro, and the new
  `TckReport`/`tck_report`/`render_fleet_table` machinery scores each one Pass/N-A/
  Not-Implemented against all 12 contract points — no silently-green gaps. Retrofitted
  across 16 existing modality-shaped crates (`eg-tensor`, `eg-geo`, `eg-tsdb`, `eg-stream`,
  `eg-rdf`, `eg-epistemic`, `eg-ann`, `eg-text`, `eg-shacl`, `eg-shex`, `eg-lake`,
  `eg-kvcache`, `eg-numeric`, `eg-image`, `eg-audio`, `eg-video`, `eg-compute`, `eg-core`),
  each behind its own opt-in `contract` feature (default off — a conformance/testing seam,
  not a serving-tier feature).
- **Arrow-columnar `KnowledgeBatch` (EG-P1-2).** A third, still-opt-in `RowSet` projection
  (behind `knowledge-batch`, implies `query`) that lays a `KnowledgeSet` out as a real
  `arrow::RecordBatch` — id/kind/per-named-score/confidence/`evidence_kind` (a filterable
  summary of the row's evidence, covering all 12 `EvidenceAddress` variants)/
  `evidence_refs_json`/bitemporal columns/provenance/policy labels/a lazy `blob_handle` —
  for callers that want to hand results to DataFusion/Parquet/Polars/pandas over Arrow
  instead of iterating rows. `RowSet` and `KnowledgeSet` themselves are unchanged.
- **`eg-document` + `eg-image`/`eg-audio`/`eg-video` + `eg-alignment` (EG-P1-3).** Four new
  leaf crates (a typed document → pages → layout-blocks → tables → spans model, plus
  image/audio/video header-parse + region/segment/shot evidence types, plus a shared
  `EvidenceResolver` alignment seam) exist, compile, and are unit-tested, each behind its
  own opt-in `contract`/crate feature. **Not yet folded into any serving tier** (pi/node/
  cluster/full) — a capability-discovery/testing seam today, referenced by
  `src/server/blob/cas_resolver.rs`'s `CasEvidenceResolver` (feature `alignment`, off by
  default) which resolves a `CharacterRange`/`TableCellRange` locus to a real UTF-8 excerpt
  off the blob CAS, and every other locus kind (image/audio/video/code/trace, no in-tree
  codec) to a real CAS-digest reference rather than a fabricated excerpt.
- **Persistent index pushdown in the served planner (EG-P1-4).** The served planner now
  binds directly to the maintained persistent **BM25 text index** and the live
  **SemanticStore** (vector) instead of rebuilding/cloning a snapshot copy per query
  (`ServedTextIndex` downcast seam over `IndexManager`; the whole-`SemanticStore` clone on
  every `UnifiedQuery`/`NlQuery` request is gone). Adaptive cardinality re-optimization now
  runs automatically mid-execution (same `EPISTEMIC_GRAPH_COST_OPT` kill-switch as plan-time
  optimization), a streaming/spillable/cancellable SQL collect path replaces eager
  whole-result buffering, and the governed `KnowledgeBatchStream` pulls bounded batches
  directly from result iterators. **Documented rollout backlog, not done here:** no
  spatial/R-tree index pushdown (vector was the one index type wired this pass, not both);
  `ExplainPlan`/`ExplainProvenance`/`ExplainPolicy` diagnostics still clone `SemanticStore`
  per call; the mining `RankText` leg still falls back to the snapshot text index; the
  opt-in `par-runtime` driver doesn't run adaptive-reopt yet; SQL cancellation isn't wired
  end-to-end from the wire protocol.

### Added — Phase 2: distributed planes
- **`PlacementCatalog` — one placement authority (DIST-P2-1, `cluster`/`raft` feature).**
  An epoch'd catalog (`src/raft/placement.rs`) tracking which `(group, epoch)` a graph or
  a split partition-key range currently belongs to; online split/merge/move runs a
  prepare-then-fenced-cutover sequence (`MultiRaft::placement_fence_cutover` bumps the
  epoch so any caller still presenting a pre-cutover epoch is redirected, never served
  stale) — the catalog takes priority over the hash-ring router for any graph with an
  explicit placement entry.
- **Multi-group production startup + cross-shard read fan-out (DIST-P2-2).**
  `EPISTEMIC_GRAPH_RAFT_GROUPS` (default `1`, unset ⇒ byte-for-byte the pre-existing
  single-group path) stands up `1..groups` additional Raft groups at boot and spreads
  un-pinned graphs across the ring; `CrossShardReader::read_cross_shard` fans a read across
  every group a query's graphs resolve to (each leg routed via `PlacementCatalog` ahead of
  the ring, mirroring the write side) and merges the result, while a single-group read is
  correctly never flagged cross-shard. Proven by a live one-node/two-group harness
  (`src/raft/xread_harness.rs`, `xshard_harness.rs`, `placement_harness.rs`).
- **Lazy graph lifecycle + bounded hot-context cache (DIST-P2-3).**
  `EPISTEMIC_GRAPH_LAZY_STARTUP=1` swaps the eager `load_all` boot recovery for a
  catalog-only scan — a graph's identity is known at boot but its node/edge data doesn't
  hydrate until first access; `EPISTEMIC_GRAPH_MAX_RESIDENT_GRAPHS` (default `0` =
  unbounded, byte-for-byte unchanged) caps how multiple graphs are simultaneously RESIDENT,
  evicting the coldest by last-access recency through the same durability-gated
  cold-offload hibernate path R6 already uses; `__commons__` is never evicted. Both default
  off/unbounded, so a small deployment is unaffected.
- **Durable analytics-job plane (INT-P2-1, opt-in `jobs` feature).** `Method::AnalyticsJob`
  (async submit/status/cancel/resume) over a redb-backed `AnalyticsJob` state machine
  (`eg-jobs`): an immutable input-snapshot handle (`graph` + pinned OCC version, re-readable
  later via `AS OF`, never a row copy), algorithm/params/code-version lineage, and a result
  commit path that writes the same `:Claim`/`:Evidence` convention `eg-epistemic` reads.
  Off by default, not folded into any tier.
- **Arrow dataset-handle seam for external heavy compute (INT-P2-2).** A `KnowledgeBatch`-
  backed handle a job/foreign-compute leg can hand off (Arrow IPC) without re-serializing
  through the wire protocol row-by-row.
- **WAL → lake materialization + Iceberg-REST catalog + OpenLineage (INT-P2-3, `lake`
  feature).** Every `LakeManager` materialize/compact/remove run now emits a real
  OpenLineage `RunEvent` (job/run/input-dataset/output-dataset with schema/datasource/
  output-statistics facets + an engine-specific LSN/Iceberg-snapshot custom facet),
  optionally pushed over HTTP to `EPISTEMIC_GRAPH_OPENLINEAGE_URL` (unset ⇒ silent no-op —
  lineage export never blocks or fails a materialization run).

### Added — Phase 3: epistemic differentiation
- **Universal `Observation`/`Claim`/`Evidence` across results + writebacks.** The
  opt-in mining-family `as_claim` write-back convention (introduced in 2.16.0) now spans
  the full mining catalog (224 call sites materialize a `:Claim`+`:Evidence` pair,
  SUPPORTS-linked for `eg-epistemic` propagation), and `AnalyticsJob` result-commits use the
  same convention — so a derived fact from a mining run, a job, or a query result all read
  as the same claim/evidence shape.
- **Durable truth-maintenance projection (X-6/EPI-P3-2, feature
  `epistemic-tms`).** The original process-local committed-mutation hook is superseded
  by the per-graph incremental projection. It consumes ordered authoritative
  MutationBatch records, persists before cursor acknowledgement, supports explicit
  policy/model/ontology invalidations, and fences recompute against both graph and
  projection versions.
- **Calibrated causal reasoning (EPI-P3-3) — engine-native library, not yet wire-exposed.**
  `eg-epistemic::causal` implements a linear-Gaussian structural causal model with genuine
  Pearl do-calculus: `observe` (conditional, backward-inference-aware), `intervene` (graph
  surgery — cuts incoming edges, doesn't just condition), and `counterfactual`
  (abduction/action/prediction), every query returning a calibrated credible interval.
  Gated by `eg-epistemic`'s own `epistemic-causal` feature — **this feature is not
  currently passed through the facade `Cargo.toml`**, so it is exercised by
  `cargo test -p eg-epistemic --features epistemic-causal` today, not by any server build
  or wire `Method`; wiring it onto the facade/protocol is open follow-on work.
- **Policy-aware proof redaction (EPI-P3-4, feature `epistemic-redaction`).**
  `Method::ExplainBelief`'s new `disclosure_level` masks (never silently drops) an evidence
  node inside a proof tree the caller's per-agent RLS context can't see, reusing the exact
  `RowVisibility`/`can_see_row` check every other read path enforces. A build without the
  feature answers a `disclosure_level: Some(_)` request with an explicit error rather than
  ignoring the parameter.
- **Bitemporal why/why-not/what-changed + the `epistemic_status` capstone (EPI-P3-5,
  feature `epistemic-tms`).** New `Method::EpistemicStatus`/`Method::WhatChanged` wire ops
  answer "is this still believed, as of when, and why" and "what changed between two
  points" over the bitemporal `AsOf` axis, layered on the paraconsistent TMS.

### Added — Exceed
- **X-1: multimodal evidence-graph spine.** `eg_modality::EvidenceLocus` carries one
  governed subject plus one of **12** `EvidenceAddress` kinds — `CharacterRange`,
  `TableCellRange`, `ImageRegion`, `PageRegion`, `AudioRange`, `VideoTimeRange`,
  `FrameRange`, `MetricWindow`, `Point`, `RowVersion`, `CodeSymbol`, `TraceSpan`
  (the wire shape is reachable under the facade `epistemic` feature; the page/frame/
  metric/row address families completed the set in
  this release). The citation-resolver logic (`evidence_citations`/`resolve_locus`/
  `justification_citations` in `eg-epistemic::evidence`) is gated by `eg-epistemic`'s own
  `evidence-graph` feature, which — like `epistemic-causal` — **is not passed through the
  facade `Cargo.toml`**; the parallel, facade-reachable resolution path is the `alignment`
  feature's `CasEvidenceResolver` described under Phase 1 above.
- **X-6: reversible intelligence, via the TMS recompute engine.** Realized by the
  truth-maintenance + live CDC hook above: a retraction propagates `Stale` along real
  dependency edges (never across an unrelated contradiction, preserving paraconsistency),
  and `TruthMaintenance::recompute` re-derives a stale id to `Fresh` or `Retracted` —
  reversible, not just forward-append, derived-knowledge maintenance.

### Historical security note

This release preceded the current single-envelope, mandatory-security cutover.
Its transitional request-auth and row-filtering postures were removed in the
Unreleased changes above and are not supported configuration paths.

## [2.19.0] - 2026-07-11 — Trustworthy Core (Phase 0)

Assimilates the P0 audit findings: acknowledged-write durability, one commit path,
canonical time-series visibility, an enterprise request envelope, default-deny row security,
exhaustive audit, and ledger-driven admin scoping. Staged locally (not yet pushed).

### Added (Phase-0 Wave 2)
- **`MutationPlan` + single commit gateway (EG-P0-2)** — new `src/server/mutation.rs`.
  `MutationPlan::for_method` is populated straight from `eg_capabilities::policy` (a test asserts the
  plan never diverges from the ledger), and `commit_mutation` is the one place where authz → idempotency
  dedup → CDC pre-image → `eg-core` apply → `mark_dirty` → WAL/redb durable commit → CDC emit happen
  together, declared by policy. Coalescable routed writes (`AddNode`/`RemoveNode`/`AddEdge`/`RemoveEdge`)
  flow through the per-graph write-coalescer so hot-path batching is preserved. 7 methods routed (their
  direct `eg-core` bypass arms were removed); the remaining 131 mutating methods
  are enumerated machine-visibly by the bypass-guard test as the rollout backlog.
- **Default-deny RLS + ledger-driven admin scopes + exhaustive audit (EG-P0-6).**
  `crates/eg-core/src/isolation.rs` introduced the default-deny row-filtering
  posture that the current server now enforces unconditionally. Admin methods
  (identity/RBAC/reshard/consensus/backup-restore
  and any future admin-tier method) are gated once in `dispatch_inner` off
  `eg_capabilities::policy(m).authz_action` — no parallel table. `src/audit.rs::audit_line` extended
  from ~7 CRUD arms to the full 64-method durable surface, so every acknowledged mutation emits an
  immutable audit entry.

### Fixed (Phase-0 Wave 2)
- **Time-series unification (EG-P0-4).** Cross-modal-committed measurements (written into `graph.redb`
  SERIES tables) are now materialized into the served `SeriesStore` so they are visible through the
  public `TsRange`/`TsScan`/UQL read path immediately after commit **and after a full restart**
  (previously durable-but-unreachable). A narrow crash window between the two redb commits is documented
  (no reconciliation pass yet).
- **Time-series startup reconciliation (L16, CONCEPT:EG-KG.backend.ts-startup-reconcile).** Closes the EG-P0-4 crash
  window above: `RedbBackend::reconcile_time_series` runs once at boot (after both stores are open,
  before the server accepts traffic), scans every shard's `graph.redb` SERIES tables, and replays into
  the served `series.redb` any series whose durable point count hasn't yet converged. An exact multiset
  point-diff (not a positional "skip the first N" heuristic, which is unsafe when interleaved batches
  share a time bucket) makes the pass idempotent and duplicate-free — a converged series is skipped with
  no `I/O`, so running it twice in a row is a true no-op.
- **L10 privilege gap (EG-P0-6).** Eight mutating broker/stream ops (`StreamDeclare`/`StreamPublish`/
  `StreamTrim`/`StreamCommitOffset`/`PublishConfirmed`/`PublishIdempotent`/`BrokerAckTag`/`BrokerNackTag`)
  were classified as Read in `access::requires_write` while durable-logging in `wal.rs` — a caller with
  only READ access can invoke them. Now correctly require write access.
- **Capability ledger reconciliation (EG-P0-6).** Regenerated `docs/capabilities.generated.md` and the
  `eg-capabilities` divergence snapshot so the five EG-P0-3-fixed methods are no longer counted as open
  WAL gaps (23 → 18).

### Added (Phase-0 Wave 1)
- **`crates/eg-capabilities` (EG-P0-1)** — a new leaf crate (dependency: `eg-types` only) declaring an
  exhaustive, compiler-enforced `MethodPolicy` (mutates / `DurabilityDomain` /
  authz action / idempotent / audited / emits-CDC / txn-participation) for every one of the 337
  `Method` wire-protocol variants — adding a new variant without declaring its policy is now a
  compile error. Generates the machine-authoritative `docs/capabilities.generated.md` ledger
  (`cargo run -p eg-capabilities --features jobs,knowledge-batch,modality-serving --bin gen_ledger`) plus a consistency test cross-checking the policy
  table against `access.rs`/`wal.rs`/`audit.rs`/`cdc.rs`, currently reporting 106 documented
  `KNOWN_DIVERGENCE` findings (22 runtime-conditional, 23 WAL-durability gaps, 61 access.rs coverage
  gaps — see `docs/capabilities.md`'s new "Known limitations" section). Workspace member only, not
  linked by default builds; handlers are not yet refactored to consume this table (EG-P0-2/EG-P0-6).
- **Signed request-envelope groundwork (EG-P0-5)** — introduced canonical
  audience, tenant, principal, graph, method/body digest, timestamp, nonce, and
  idempotency binding under HMAC-SHA256 with constant-time verification. The
  transitional format from this release was after removed; the current
  `eg2.` authority contract adds complete policy context and durable replay.

### Fixed
- **WAL durability closure (EG-P0-3)** — `access::requires_write` classified `MineSequence` /
  `MineForecast` / `MineText` (non-`tfidf` writeback) / `MineSubgraph` (`gspan` writeback) /
  `AddEmbedding` as mutations (Write ACL + implied durability), but `wal::is_durable_mutation` never
  returned `true` for them: an acknowledged write can be silently lost on crash, and the
  `MineSequence`/`MineForecast`/`MineText`/`MineSubgraph` replay arms in `apply()` were dead code.
  Closed by adding all five to the durable-mutation set (mirroring `access.rs`'s exact conditions) and
  adding the missing `AddEmbedding` replay arm. Also fixes a related post-restart bug: `replay()` now
  calls `core.mark_dirty()` after a non-empty replay so the lazy label-index cache doesn't hide
  nodes written by a graph-derived mining replay from `get_nodes_by_label` until an unrelated write.
  18 other write-classified-but-not-WAL-logged methods remain open per the new capability ledger
  (`ApplyMutation`, the ledger ops, `Reconcile`, `RunDatalogReasoning`, etc.) — **not** addressed by
  this fix; see `docs/capabilities.md`'s "Known limitations".

### Added — dependency-driven truth maintenance (X-6 / EPI-P3-2)
- **`eg-epistemic::recompute` (feature `epistemic-tms`)** — a live recompute/truth-maintenance
  engine layered on top of the shipped paraconsistent TMS + Dung argumentation (2.16.0): tracks
  every derived materialization (an inferred edge/cluster/summary/classification/agent-fact) as
  a `Materialization` with an explicit `depends_on` set (the invalidation-dependency edges) and
  optional `generating_activity` (model/job/ontology version). `TruthMaintenance::on_change`
  takes a `ChangeEvent` (`Deleted`/`Updated`/`PolicyChanged`/`ModelRetired`/`OntologyEvolved`),
  walks the reverse dependency index to find every materialization transitively depending on the
  changed id (or generator), and marks it `Stale` — never silently leaving stale truth behind.
  `TruthMaintenance::recompute` re-derives a stale id against a (possibly new) dependency set,
  landing `Fresh` or `Retracted` (never resting at `Stale`). `TruthMaintenance::retract_and_propagate`
  wires the existing `tms::retract` dependency-directed retraction straight into the same index:
  retracting a claim in the argumentation graph marks its dependents `Stale` one tracking level up.
  `TruthMaintenance::dependents_of` answers "what depends on X"; `TruthMaintenance::stale` answers
  "what's stale". Paraconsistency is preserved end-to-end — two materializations built from
  directly contradicting claims coexist independently, and a retraction only propagates along real
  dependency edges, never across an unrelated contradiction. Reuses the shipped TMS/`JustificationGraph`
  verbatim (no reimplementation); no new persistence — an in-memory index, same feature gate.
  Coordinates with the invalidation-dependency edges EPI-P3-1 adds onto the stored graph (not yet
  landed in this repo): `register` currently takes explicit dependency ids and is meant to be
  populated from those real `:DerivedFrom`/`:GeneratedBy` edges once they exist; a server-side CDC
  hook mapping `CdcKind::RemoveNode`/`UpdateNode` onto `ChangeEvent::Deleted`/`Updated` is the
  other open wiring point (`eg-epistemic` has no `streaming` dependency by design).

## [2.17.0] - 2026-07-10 — Semi-naive reasoning + GPU transitive-closure

Re-architects the compiled semantic reasoner (`CONCEPT:EG-KG.compute.compiled-semantic-reasoner`)
into a **semi-naive** evaluator and adds the GPU offload the S4 deferral note identified as
the natural target (`CONCEPT:EG-KG.compute.reasoning-closure-gpu`).

### Added
- **`crates/eg-compute/src/reasoning_closure.rs`** — the five OWL/RDFS rules evaluated
  semi-naively over **integer-interned** relations (each round derives only from the prior
  round's delta rather than re-scanning the whole accumulated fact set), with Rule 5
  (transitive closure) — the one sparse-matrix-shaped rule — factored behind a
  `ClosureBackend` seam: an always-compiled `CpuBackend` (hash-join) plus a feature-gated
  `cuda::CudaBackend` that NVRTC-compiles a two-pass CSR-join kernel (binary-search count →
  host exclusive-scan → scatter) and degrades to CPU on any device/compile/start failure.
  Mirrors the `eg-ann::kmeans_gpu` `AssignBackend` seam.
- New `eg-compute` `gpu`/`gpu-cuda` features (+ optional `cudarc`, dynamic-loading so a
  `gpu-cuda` build needs no CUDA toolkit); facade `gpu`/`gpu-cuda` pass them through. Kept
  **out of `pi`/`default`/`full`** — a `pi` build links no `cudarc`.
- Tests: a differential oracle proving the semi-naive evaluator derives the SAME fact set
  as the prior naive fixpoint over 40 randomized ontologies, and a `#[cfg(feature =
  "gpu-cuda")]` GPU↔CPU parity test that SKIPs cleanly on a GPU-less host and auto-validates
  on a compatible CUDA device.

### Changed
- `reasoning.rs::run_datalog_reasoning` now extracts base facts and delegates inference to
  the semi-naive evaluator on the active backend, keeping the identical write-back tail.
  The prior string-keyed naive fixpoint is removed (No-Legacy) — the `full` build's
  reasoning path is now the semi-naive evaluator (same results, less repeated work).

## [2.16.0] - 2026-07-10 — Epistemic Substrate

Turns the engine's `RowSet` multimodal center into an explicitly **epistemic** substrate
(claims, evidence, belief, provenance, contradiction, confidence, validity, agent-action
history as engine-native concepts), addressing + exceeding the external functional review.

### Added — epistemic core & planner
- **`eg-epistemic` crate** — engine-native Claim/Evidence/Source/BeliefState/Contradiction/
  Support-Attack + cycle-guarded confidence propagation (reuses the `Beta` conjugate
  `bayesian_update`), `JustificationGraph`, and (feature `epistemic-tms`) **paraconsistent
  truth-maintenance + Dung argumentation** (grounded/preferred/stable extensions,
  dependency-directed retraction).
- **Belief/evidence UQL + wire ops** — `EVIDENCE FOR`/`CONTRADICTS`/`SUPPORTED BY`/
  `BELIEF AS OF`/`VALID AS OF`/`SOURCE RELIABILITY`/`CONFIDENCE`/`EXPLAIN BELIEF`
  (feature `epistemic`); `VALID AS OF` is a strict-superset alias of `AS OF`.
- **`KnowledgeSet` (RowSet v2)** — additive typed frame carrying kind/projection/bitemporal/
  confidence/**source/evidence/policy refs** with located multimodal `EvidenceLocus`s
  (`CharacterRange`/`TableCellRange`/`ImageRegion`/`PageRegion`/`AudioRange`/
  `VideoTimeRange`/`FrameRange`/`MetricWindow`/`Point`/`RowVersion`/`CodeSymbol`/
  `TraceSpan`);
  bare `RowSet` unchanged.
- **Planner v2 typed DAG** — `PlanDag`/`dag_exec` alongside the untouched linear path, proven
  byte-identical by a **differential oracle**; DAG-aware optimizer (narrowed EG-405 guard),
  multi-branch joins, `EXPLAIN PLAN/PROVENANCE/POLICY/BELIEF`, `stage_plan_writeback` ACID
  seam, and a cluster-gated cross-shard **exchange operator** (X4).
- **`eg-modality` Modality Contract** trait + conformance harness, retrofitted across the
  crate fleet.
- **Mining → epistemic objects** — every mined result (incl. new families:
  entity-resolution, record-linkage, causal-impact, process-mining, root-cause,
  risk-propagation, ontology-gap, retrieval-quality, community) materializes a candidate
  Claim + Evidence + confidence + validation-state (opt-in `as_claim`).
- **New modality engines** — `eg-image`/`eg-audio`/`eg-video` (pure-Rust header parse +
  region/segment/shot evidence; heavy codecs gated); modality-depth analytics (vector drift/
  versioning, TS change-point, code call-graph, text table/layout spans).
- **GPU ANN-build offload** (`gpu-cuda`), **Calvin multi-node epoch routing** (`calvin`),
  and materialize-belief + ICV SHACL/RLS enforcement.

### Added — CycloneDDS-C `rmw` ROS2 leg (S5, follow-on to EG-347/EG-349)
- **`ros2-rmw` feature** — a THIRD `DdsTransport` impl (`CycloneDdsTransport`,
  `src/server/dds.rs`), alongside the WS bridge (`ros2-bridge`) and the pure-Rust
  `rustdds` leg (`ros2-dds`). Links the REAL `rmw_cyclonedds`/CycloneDDS-C stack via the
  safe `cyclonedds` Rust crate (`cyclonedds` → `cyclonedds-rust-sys` → `cyclonedds-src`,
  which vendors the CycloneDDS C sources IN the crate — no network fetch at build time;
  `cmake`-built static lib + prebuilt bindgen output, no libclang needed). Genuine
  zero-config live-`ros2` interop: a real `ros2` node discovers/pubs/subs with no bridge.
- Reuses the SAME `mangle_topic_name`/`mangle_type_name` rmw mangling as the `ros2-dds`
  leg (no forked shaping) and the SAME `std_msgs/String` CDC↔ROS2 payload convention. A
  hand-written `DdsType` impl for the single-string sample type (no IDL compiler needed)
  with a `clone_out` override to avoid a double-free across the DDS loan boundary.
  Exercised by a real RTPS loopback pub/sub test over the CycloneDDS-C wire
  (`eg347_cyclone_dds_loopback_pub_sub_roundtrip`), mirroring the `ros2-dds` leg's test.
- Toolchain-gated (needs `cc`/`cmake`) + heavy — kept OUT of `pi`/`default`/`node`/`full`,
  folded ONLY into the opt-in `full-extras` bundle alongside `ros2-dds`/`gpu-cuda`
  (a `pi`/`full` build links no cyclonedds/cyclonedds-rust-sys/cyclonedds-src, asserted
  by `cargo tree`).

## [2.11.0] - 2026-07-04

> **Minor, additive.** Closes **handoff-1** in full — the cross-modal query engine gains a
> cost-based optimizer, a single physical/parallel runtime, unified materialized views with
> federation and an RLS-aware result cache, incremental write-path index coherence, and a
> query test harness (bench/recall gate + fuzz/chaos). Five end-to-end use-case validation
> suites and the advanced cross-modal correctness specs are green; the served-query surface is
> completeness-closed; and the warm-fork cross-modal fan-out lands (in agent-utilities). No
> wire-shape change; new capabilities are feature-gated (`cost-opt` folded into `full`,
> `par-runtime` opt-in, `matview` onto `cluster`).

### Added — cross-modal cost optimizer (track A)
- **Cross-modal cost optimizer** (`eg-plan/optimizer.rs`) — cardinality + `CostEstimate`
  estimators over the Lane-0 exec-dispatch seam, driving `plan_optimize`; routes cross-modal
  plans (graph / vector / text / timeseries / SQL) by estimated cost. Gated by the `cost-opt`
  feature, folded into `full`.

### Added — single physical / parallel runtime (track B)
- **Physical runtime** (`eg-plan/runtime.rs`) — one pluggable `ParallelDriver`
  (rayon morsel-parallel with spill) behind the Lane-0 `Driver` seam, plus `Window` /
  `WindowAgg` execution arms. Opt-in via the `par-runtime` feature.

### Added — unified materialized views + federation + RLS-aware result cache (track C)
- **Materialized-view subsystem** — plan-backed matviews with CDC invalidation, a symmetric
  `ForeignScan` federation path, and an **RLS-scoped result cache** (row-level-security-aware,
  so cache hits never leak across security scopes). Persisted via `plan_matviews` redb rows.
  Gated by the `matview` feature (onto `cluster`).

### Added — incremental write-path index coherence (track D, incl. D3)
- **IndexManager write seam** — change-set–driven incremental maintenance of ANN, text,
  temporal, and derived-OWL indexes on the write path, with a `write_coalescer` and index
  state persisted to redb rows. **D3** completes the text / temporal / derived-OWL incremental
  maintenance behind the D1 seam, so all four index families stay coherent without full rebuilds.

### Added — query test harness: bench / recall gate + fuzz / chaos (track E, EG-420..426)
- **Criterion benchmarks + recall gate** and a **query fuzzing / chaos harness**, wired into a
  CI bench job. Includes **EG-426** — a libFuzzer target for the UQL parser.

### Added — 5 use-case validation suites (track G, EG-434..EG-440)
- End-to-end validation suites covering hybrid RAG + analytics (EG-436), observability RCA
  (EG-437, fused dependency/vector/TSDB root-cause + native ts-scan), KG lifecycle
  (validate → commit → infer → reindex under concurrency, EG-438), and related flows —
  exercising the full cross-modal seam at the engine surface.

### Fixed / Closed — advanced cross-modal specs (track F, EG-427..433)
- Advanced cross-modal correctness specs brought green, plus a **post-overlay RLS filter seam**
  that fixes a row-level-security leak in the overlaid result path.

### Closed — advanced specs: cross-shard 2PC + fuzz (cluster-fuzz)
- **EG-396** — cross-shard two-phase-commit **coordinator-kill** harness un-ignored and green
  under the `cluster` feature (both the raft-level `cross_shard_raft_2pc_single_decision_eg396`
  and the cross-shard modality harness variant).
- **EG-426** — libFuzzer UQL-parser fuzz target (see track E).

### Closed — served-query completeness
- **EG-439** — decay factored into the plan (decay-in-plan) rather than only post-hoc.
- **EG-440** — served `TextIndex` (the served surface now serves the real text index).
- Optimizer routing surfaced on the served path.
- **EG-405** — intentional-semantics determination documented (behaviour is by-design, not a gap).

### Added — warm-fork cross-modal fan-out (agent-utilities, ORCH-1.106)
- Warm-fork cross-modal fan-out lands in **agent-utilities** (`feat/warmfork-crossmodal`,
  ORCH-1.106); the north_star row is flipped to *implemented*.

> **Documented remainders (not regressions):** cross-**node** Raft soak validation needs real
> multi-host hardware; per-graph Tantivy heap tuning is a follow-up knob; and **EG-405**
> intentional-semantics is by-design.

## [2.10.0] - 2026-07-04

> **Minor, additive.** Closes the cross-modal seam backlog `docs/north_star.md` tracked: the
> in-transaction cross-modal seam is now proven at EVERY SQL wire (per-wire roundtrip tests),
> reaches the GraphQL surface with a DURABLE atomic commit, and the advanced cross-modal
> correctness set + a query-surface differential test harness are in the tree — plus four UQL
> front-end fold-ins that close builder-vs-UQL expressiveness asymmetries. No wire-shape change.

### Added — per-wire cross-modal roundtrip tests
- **EG-377 / EG-378** — executable mysql-wire (`tests/mysql_roundtrip.rs`, hand-rolled
  Handshake-v10 / `COM_QUERY` client) and mssql-wire TDS (`tests/mssql_roundtrip.rs`,
  hand-rolled `SQLBatch` client) cross-modal roundtrip tests: an in-txn `UPDATE` + `SET
  EMBEDDING` read back by an in-txn `UQL` (RYOW), and `BEGIN; SET EMBEDDING; INSERT INTO
  series; <UQL join>; COMMIT` with off-txn isolation until COMMIT. Proves both wires inherit
  the shared EG-074/EG-372 seam — test-only, no src change.

### Added — GraphQL cross-modal transaction seam (durable)
- **EG-379..383** — the GraphQL surface gains the in-txn cross-modal verbs
  (`beginTransaction` / `stageEmbedding` / `addMeasurement` / `sparqlUpdate` /
  `sparqlConstruct` / in-txn `unifiedQuery` / `commitTransaction` / `rollbackTransaction`) via
  a multi-request `txnId` handle in an `eg_graphql::CrossModalTxnRegistry`. `eg-graphql` sits
  below the facade in the crate DAG, so it routes onto the SAME lower primitives the facade's
  `GraphTxnState` / `run_unified_overlaid` are built on — no plan/lowering duplicated.
- **EG-419** — GraphQL cross-modal **durable** commit: the facade GraphQL carrier
  (`handlers::query.rs` `Method::GraphQl` → `handlers::txn::commit_graphql_cross_modal`) routes
  a `commitTransaction` into a facade `GraphTxnState` and lands ALL modalities (graph + vector
  + tsdb measurements) in ONE redb `WriteTransaction` via `commit_cross_modal_txn` — exactly as
  pgwire's `commit_txn_state`, replacing the crate's in-memory-only tier. The facade `full` tier
  enables `eg-graphql/crossmodal-tsdb` so `addMeasurement` rides `full`. Proven durable (survives
  a persist-dir reopen) by `tests/graphql_crossmodal_durable.rs`.

### Added — advanced cross-modal correctness + query test harness
- **EG-384..398** — 14 advanced cross-modal seam tests (`crates/eg-plan/src/advanced_crossmodal_tests.rs`
  + `tests/advanced_crossmodal_roundtrip.rs`): 8 green (bitemporal AsOf×vector×OWL×graph,
  federation fusion, geo×vector×temporal, tensor×graph×vector + CAS dedup, CEP×graph×tsdb,
  probabilistic×OWL×vector + MMR, the 5-modality in-txn RYOW capstone, concurrent serializable
  phantom) + 6 `#[ignore]`d as explicit north_star open rows (RLS, multi-listener snapshot,
  encryption wrong-key, CDC matview, cross-shard Raft 2PC, KV warm-fork). Includes **EG-398** —
  an RPC-routing leak fix: `TxnAddMeasurement`/`TxnAxiom`/`TxnConstruct` staging handlers existed
  but `dispatch.rs` never routed them (worked over pgwire, errored over native RPC); three
  cfg-gated dispatch arms close the leak.
- **EG-400..406** — query-surface test harness proving modality interchangeability: a differential
  multi-surface oracle (`differential_oracle.rs`), a cross-modal composition matrix
  (`composition_matrix.rs`), property-based proofs (`plan_proptest.rs`, proptest), and plan
  snapshots (`plan_snapshots.rs`, insta). It surfaced two documented open findings — **EG-404**
  (UQL `RANK` rejects negative vector components) and **EG-405** (op composition is not freely
  commutative under empty-intermediate reseed).

### Added — UQL cross-modal fold-ins
- **EG-411 / EG-412** — `RANK BY ~ "text"` server-side NL→vector: a quoted rank ref lowers to
  `Op::RankEmbed` resolved by a `TextEmbedder` bound on `PlanCtx` (facade injection point in
  `run_unified`); unbound ⇒ a clean typed error.
- **EG-413 / EG-414** — real tumbling `WINDOW` time-series aggregate: `WINDOW <secs>` /
  `WINDOW <secs> <agg>` (`Op::WindowAgg`) consumes `(ts,value)` rows and emits one row per
  bucket via eg-tsdb `time_bucket` (closes EG-404's sibling — the TsScan→Window gap).
- **EG-417** — negative vector components in UQL `RANK BY ~[-0.1, …]` (closes the lexer/parser
  asymmetry EG-404 flagged; the builder/wire always accepted them).
- **EG-418** — UQL `FUSE` stage dispatch to the same `Op::FuseRrf` the builder/wire build
  (RRF was builder/wire-only though the grammar listed it).

## [2.9.0] - 2026-07-03

> **Minor, additive.** Extends the in-transaction cross-modal seam onto the SQL wire
> family: a single psql `BEGIN…COMMIT` can now stage and atomically commit ALL modalities
> and read its own uncommitted writes across them — routed onto the SAME committed RPC seam
> the native transport uses (no re-implementation). Plus the North Star "Smooth" doc that
> makes the seam-at-every-surface discipline explicit and tracks the remaining open sub-seams.

### Added — pgwire / mysql / mssql cross-modal transaction seam
- **EG-372** — pgwire (+ inherited mysql-wire / mssql-wire) in-transaction cross-modal
  RYOW over the wire: inside a psql `BEGIN…COMMIT`, `UQL …`,
  `SET EMBEDDING FOR …`, `INSERT INTO series …`, `SPARQL UPDATE …`, and `SPARQL CONSTRUCT …`
  stage into the txn's write-set and read their own uncommitted writes across modalities,
  committing atomically. Each SQL-wire statement is a thin parser/router onto the existing
  committed RPC seam (`WireSession` → the EG-359..363 machinery) — never a re-implementation.
  The two previously-`#[ignore]`d pgwire specs are un-ignored + green, plus a new in-txn
  cross-modal isolation test. mysql-wire / mssql-wire inherit the verbs structurally via the
  shared EG-074 core (per-wire executable roundtrip tests still pending — see north_star.md).

### Added — North Star
- **EG-373** — `docs/north_star.md` "Smooth" goal doc: every cross-modal seam must be fully
  implemented at EVERY surface (RPC, SQL wire family, SPARQL, GraphQL), never merely flagged;
  a seam that works over RPC but errors over psql is a leak. Includes the seam backlog table
  tracking the remaining open sub-seams as explicit concept-owned rows rather than buried TODOs:
  REASON-by-IRI mid-plan, the string→IRI class bridge, an in-txn tsdb RYOW
  overlay, per-wire mysql/mssql roundtrip tests, and GraphQL cross-modal.

## [2.8.0] - 2026-07-03

> **Minor, additive.** Closes the in-transaction cross-modal seam so a single ACID
> transaction can stage and atomically commit ALL modalities (graph + vector + time-series
> + OWL + SPARQL Build), read its own uncommitted writes across modalities, and fuse a
> time-series leg into a unified plan — plus a KV-cache data-version invalidation and the
> collapse of the pi/pi-max/node deployment tiers into ONE full-featured build.

### Added — in-transaction cross-modal seam
- **EG-359** — in-txn cross-modal RYOW: `Method::TxnUnifiedQuery{,Text}` run
  the SAME `wire::Plan`/UQL over the committed snapshot OVERLAID with the txn's staged
  write-set, so a staged node/edge/embedding is visible to THIS txn pre-commit and invisible
  off-txn until commit. Client: `client.txn.unified_query` / `unified_query_plan`.
- **EG-360/361/362** — five-modality atomic staging: `TxnAddMeasurement` (time-series),
  `TxnAxiom` (OWL Turtle), and `TxnConstruct` (SPARQL Build) stage into the SAME redb
  `WriteTransaction` as the txn's graph/vector/blob writes, so all modalities land atomically
  at commit or none do. Client: `client.txn.add_measurement` / `axiom` / `construct`.
- **EG-363** — tsdb-in-plan + planner reason-mid-pipeline: `wire::Op::TsScan{series,from,to}`
  seeds a plan's RowSet from the native eg-tsdb `SeriesStore` (threaded via `PlanCtx::with_tsdb`)
  and mid-pipeline `Op::Reason` composes so `Scan→Rank→Reason→Traverse` / `TsScan→Rank→Limit`
  fuse the time-series and OWL legs with the graph/vector/relational legs in ONE plan. The
  committed unified-query path now attaches the tsdb store for time-series fusion.

### Added — KV-cache data-version invalidation
- **EG-364** — `DataVersion{Agnostic,At(u64)}` stamps each shared/tiered KV-cache entry with
  the `GraphCore::version()` epoch it was derived at (mirrors the version-keyed result cache);
  a graph write retires stale entries so no stale agent/LLM context is served, while pure
  content-addressed (`Agnostic`) KV pages are never invalidated. HTTP surface wires
  `X-EG-Data-Version` + `PUT|GET /kv/version/<n>`.

### Added — cross-modal seam regression suite
- **EG-365..370** — planner mid-pipeline composition proofs, bitemporal decay×AsOf, vector⇄
  reasoning cross-txn consistency, SPARQL-UPDATE→reasoning visibility, SQL result-cache
  coherence, and a served E2E cross-modal seam.

### Changed — one full-featured build (tier collapse)
- **EG-371** — the compiled pi/pi-max/node deployment tiers are collapsed into ONE main build:
  `default == full` (`cargo build` links every MAIN feature that compiles without an external
  GPU/robotics toolchain), removing the shared-wheel-filename collision (one build ⇒ one wheel
  per platform). `cluster` (openraft HA) and `full-extras` (GPU/ROS2) remain opt-in build
  layers, NOT published wheels. Preserved invariants: no pyo3 (`bindings=bin`), no openraft in
  default, no cudarc/rustdds in default. The release wheel matrix collapses to one wheel per
  platform while retaining the org-standard `DOCKER_REGISTRY/USERNAME/PASSWORD` image auth.

## [2.7.0] - 2026-07-03

> **Minor, additive.** Completes the `eg-numeric` Surface-A kernel so `agent-utilities` can drop
> its numpy/scipy dependency on the hot path, and fixes the published wheel so the injected kernel
> binary stays executable/importable.

### Added — numeric kernel surface (Surface-A completion)
- **EG-354** — array constructors + dtype/module-attr surface re-exported from
  `epistemic_graph.numeric`: `array`/`asarray`/`zeros`/`ones`/`empty`/`full`/`arange`/`linspace`/
  `eye`/`diag`/`fill_diagonal`/`diff`/`sort`/`concatenate`/`reshape`/`vstack`/`stack` plus
  `float64`/`float32`/`int64`/`ndarray`/`newaxis`/`pi`/`inf`/`nan`. numpy is the engine-private
  container substrate; the `agent_utilities` `xp` shim imports containers from the kernel, not numpy.
- **EG-355** — axis/keepdims/integer-array reductions: `sum`/`prod`/`mean`/`std`/`var`/`amin`/
  `amax`/`argmin`/`argmax` now accept `axis` (`int|None`) + `keepdims` and coerce `int64`/`int32`/
  `float32` input, closing the bare-1D-float64 gap so e.g. `np.mean(m, axis=1)` routes through the kernel.
- **EG-356** — `eigsh_smallest`: partial symmetric eigensolver returning the k smallest-magnitude
  eigenpairs of a dense Laplacian (faer selfadjoint eig + k-select), matching
  `scipy.sparse.linalg.eigsh(L, k, which="SM")`; used by `spectral_navigator`.
- **EG-357** — `spearmanr` (rank-transform + Pearson + Student-t two-sided p) and `ks_2samp`
  (two-sample Kolmogorov-Smirnov D + asymptotic p via the Kolmogorov Q series) — the `scipy.stats`
  ops `agent-utilities` needs (analytics feature; `statrs` for the t p-value).
- **EG-358** — normal-distribution `ppf` (inverse CDF) + `pdf` via `statrs` (analytics feature, out of
  the pi/default tier) — replaces `scipy.stats.norm.ppf`/`pdf`.

numpy/scipy parity checked (13/13).

### Fixed
- **EG-346** — the numeric-kernel wheel-packaging step (`scripts/inject_numeric_kernel.py`) now
  preserves the zip `external_attr` unix mode when injecting the kernel `.so` into the node wheel, so
  the server binary stays `0755` (executable) and the published wheel is installable/importable. The
  release workflow's strict kernel smoke test was restored, running under `$RUNNER_TEMP` to avoid
  source-directory shadowing of the installed package.

## [2.6.0] - 2026-07-03

> **Minor, additive.** Reclaims two orphaned-branch capabilities as finished, validated code, and
> makes the release image build in seconds instead of ~25 min/arch.

### Added
- **KG-2.132** — hybrid `Discover` engine op: dense HNSW fetch + lexical keyword re-rank + text
  hydration (`{id,name,description,type,score}`) in one round-trip, complementing `SemanticSearch`.
- **EG-352** — release Docker image now `uv pip install`s the published `node`-tier wheel (no in-image
  cargo compile; multi-arch clean) and **pgwire** is folded into the `node`/`full` tiers so the node
  wheel is a complete Postgres-wire single-node DB. Pi contract preserved (pgwire never enters pi/pi-max).

### Fixed
- **CI publish** — eg-numeric aarch64 pyo3 cross-build made best-effort so it can't block `publish-pypi`
  (x86_64 wheel + sdist still ship; arm builds from sdist).

## [2.5.0] - 2026-07-03

> **Minor, additive.** Closes the remaining *deferred/follow-on* items from the 2.4.0 roadmap tail,
> publishes the `eg-numeric` kernel wheel to PyPI (unblocking a numpy-free agent-utilities), and fixes
> the release pipeline so the PyPI publish no longer stalls on best-effort macOS/windows runners.

### Fixed
- **CI publish gating** — dropped the best-effort macOS/windows wheel legs from the gating `wheels`
  matrix so `publish-pypi` fires on the always-available `ubuntu-latest` legs (they no longer block the
  release when a macOS runner is unavailable). macOS/Windows users install the sdist.

### Added — deferred follow-ons closed
- **EG-348** — Calvin OLLP recon-staleness **restart**: a txn whose reconnaissance-predicted read/write
  set changes before lock acquisition is deterministically re-sequenced + re-reconnoitred and re-run,
  closing the last EG-342 gap (bounded retry; all nodes make the same restart decision).
- **EG-349** — ROS2 **rmw topic/type name mangling** (`rt/<topic>`, `<pkg>::msg::dds_::<Msg>_`, CDR-LE
  encapsulation) so the EG-347 native DDS leg is discoverable by a live `ros2` daemon.
- **EG-350** — Iceberg **per-column stats** (the deferred EG-333 follow-on): value/null/nan counts, typed
  min/max bounds and Parquet column sizes in the Avro manifest, for external predicate pushdown / file skipping.
- **EG-351** — **numeric kernel folded into the `epistemic-graph` wheel** (`epistemic-graph[numeric]` — ONE
  published package, the kernel `.so` injected into the node wheel as `epistemic_graph.numeric`; the separate
  `eg-numeric` publish leg is removed, unblocking a numpy-free agent-utilities) + a **GPU-gated CUDA parity test**
  that asserts the cudarc kernels == the CPU ground truth where a GPU is present and skips cleanly in CI.

### Added — lakehouse interop
- **EG-350** — Iceberg **per-column stats** (the deferred EG-333 follow-on). The LTAP tier gathers per-column `value_count`/`null_count`/`nan_count`, typed min/max bounds and Parquet `column_size` as each data file is materialized (`materialize_with_column_stats`), carries them on `FileEntry.column_stats`, and the Avro manifest writer emits the six spec stats maps (`column_sizes`/`value_counts`/`null_value_counts`/`nan_value_counts`/`lower_bounds`/`upper_bounds`, keyed by field-id, bounds in single-value binary) so external readers (Spark/Trino/DuckDB) do predicate pushdown / file skipping. Partition `field_summary` stays null by design — the spec is unpartitioned. Same `lake` gate; `pi`/`full` still link no `apache-avro` (`cargo tree` = 0).

## [2.4.0] - 2026-07-03

> **Minor, additive.** Closes the analytics-kernel axis and the remaining "master of all databases"
> roadmap tail. All new capability is feature-gated per the Pi-contract (a `pi`/`full` build links no
> new heavy dep — asserted by `cargo tree`). Also fixes two test-isolation bugs that were red/hanging CI.

### Fixed
- **Blob CAS test deadlock** — a manifest test issued a raw `begin_write` while the group-commit batch
  txn was open (redb single-writer), hanging `Test (facade full)` for hours. Flush-first, as the API does.
- **Process-RSS memory tests** — `bounded_memory_*` assert whole-process RSS; moved to `#[ignore]` +
  a serial isolated CI step so the parallel harness no longer pollutes the measurement.

### Added — analytics (Surface B, in-DB numeric)
- **EG-329/330** — Surface-B numeric SQL UDFs (`cosine_sim`/`l2_normalize`/`zscore`/`covariance`) + in-engine `BatchL2Normalize`.
- **EG-335/336** — `pca`/`svd` column→matrix UDAFs (faer-backed).
- **EG-344/345** — `kmeans` UDAF + **cross-modal join→analytics in-engine** (graph⋈vector⋈timeseries → pca/kmeans/covariance; impossible in numpy — no data layer).
- **EG-346** — `eg-numeric` pyo3 Surface-A wheel + a `numeric-parity` CI gate asserting the compiled kernel == numpy (np.allclose) op-for-op.

### Added — database parity tail
- **EG-331/332** — on-disk `sqlite3` `.db` file import/export (gated `sqlite-file`, out of `pi`/`default`).
- **EG-333/334** — real Iceberg v2 Avro manifest + manifest-list writer (LTAP tier; pure-Rust `apache-avro`).
- **EG-337** — Python LMCache/vLLM remote-backend driver for the EG-187 KV-cache endpoint.
- **EG-338/339** — raster tile pyramids (hand-rolled zero-dep PNG codec; Web-Mercator XYZ).
- **EG-340/341** — PL/pgSQL procedural interpreter (`DECLARE`/`IF`/`LOOP`/`WHILE`/`FOR`/`RETURN`/`RAISE`/`SELECT INTO`).
- **EG-342/343** — Calvin OLLP reconnaissance + `GlobalSeq`-ordered read-lock manager (serializable) + multi-node sequencer epoch fan-in (raft tier).
- **EG-347** — native DDS/RTPS ROS2 transport seam via pure-Rust `rustdds` (real RTPS loopback; `ros2-dds` in `full-extras` only).

## [Unreleased — Program B]

> **Minor, additive.** Program B (waves B-1..B-6) turns the previously-deferred
> roadmap tail from stubs into real implementations and pushes a fresh batch of "master of all databases"
> depth: an **LTAP lakehouse-interop tier** (Databricks-interoperable), real pgvector ANN pushdown,
> GDS-over-Cypher, real ParadeDB BM25 ranking, exactly-once broker delivery, OTel/remote-write egress,
> a QoS/SLO scheduler, durable RBAC/JSONPath, `ALTER TABLE`, R2RML, Shapefile/KML, routing
> turn-restrictions, an HNSW index, real KV-cache compression, the memory/scene/trajectory wire surface,
> and cross-shard kNN. Every feature stays behind its own Cargo feature + opt-in listener/env; a
> default/`pi`/`node`/`full` build that sets no new address is byte-for-byte the prior engine. All feature
> work is merged + tested on `feat/program-b`; all pre-commit gates green. See
> [`docs/roadmap.md`](docs/roadmap.md#shipped-in-program-b) for the per-item status and
> [`docs/concepts.md`](docs/concepts.md) for the authoritative `CONCEPT:EG-*` definitions.

### Added

- **LTAP lakehouse interop (`CONCEPT:EG-317`)** — a new async columnar-materialization crate **`eg-lake`**
  transcodes engine table/columnar data → **Parquet-on-object-store** with **Delta** + **Iceberg**
  transaction logs, an **Iceberg-REST catalog**, and **LSN-style as-of snapshots** (reusing the versioned
  snapshots + `Op::AsOf`), so external lakehouse engines (Databricks / Spark / Trino / DuckDB) read this repository's
  tables with **zero ETL** — making epistemic-graph an **LTAP** (lakehouse-transactional-analytical) superset.
  `arrow`/`parquet` + delta/iceberg deps behind a `lake` feature; out of `pi`. (The Iceberg Avro **manifest**
  writer is still a stub — the Delta path + Iceberg-REST catalog are the complete surfaces; see
  [`docs/architecture/lakehouse-ltap.md`](docs/architecture/lakehouse-ltap.md).)
- **Real pgvector ANN pushdown (`CONCEPT:EG-313`)** — `ORDER BY col <-> $1 LIMIT k` now pushes down to the
  eg-ann **HNSW/IVF** index for a real top-k (with an exact re-rank tier) whenever a matching
  `CREATE INDEX … USING hnsw/ivfflat` (EG-116) exists, replacing the brute-force fallback (which stays as the
  no-index path). eg-query/pgwire + eg-ann.
- **HNSW vector index (`CONCEPT:EG-301`)** — a hierarchical-navigable-small-world graph index in eg-ann for
  higher recall-per-probe than IVF-PQ, with insert/search/serde-persist, tuned by the EG-297 recall harness.
- **Cross-shard kNN scatter-gather (`CONCEPT:EG-319`)** — a vector kNN query scatters across per-shard
  eg-ann indexes and merges to a deterministic global top-k via the existing `merge_topk` leaf (EG-069),
  for cluster-wide vector search. eg-ann + server (raft/router).
- **GDS over Cypher `CALL gds.*` (`CONCEPT:EG-298`)** — the EG-144 graph-data-science library
  (PageRank/Louvain/WCC/SCC/betweenness/Dijkstra/similarity) is wired into the Cypher surface as
  `CALL gds.<algo>(…) YIELD …`, projecting the current graph into the eg-compute adjacency and streaming
  results as Cypher rows. eg-query/cypher.
- **Real ParadeDB BM25 ranking + snippets (`CONCEPT:EG-311`)** — real BM25 relevance scoring + highlighted
  snippets via the eg-text index behind the EG-119 `@@@` / `paradedb.score()` / `paradedb.snippet()` surface
  (previously a placeholder `1.0`). eg-text (+ minimal eg-query lowering).
- **`ALTER TABLE` beyond `ADD COLUMN` (`CONCEPT:EG-310`)** — `DROP COLUMN`, `RENAME COLUMN`, `RENAME TO`,
  `ALTER COLUMN … TYPE` (with data migration), and `DROP CONSTRAINT` on the durable user-table catalog
  (EG-018). eg-query/tables.
- **Live CEP standing-query subscription (`CONCEPT:EG-299`)** — a server surface (Method + subscription
  stream) over the EG-088 live-CEP standing-query engine: register a CEP pattern, subscribe, and receive
  pushed matches fed by the EG-064 CDC broadcast bus. server + eg-stream.
- **Broker exactly-once + AMQP/MQTT frame exposure (`CONCEPT:EG-314`)** — idempotent-producer dedup
  (producer id + sequence → drop duplicate publishes) for effectively-exactly-once delivery, plus the
  EG-283/284 stream/confirm/ack ops exposed over the **AMQP** `confirm.select` and **MQTT 5** wire frames
  (previously reachable only via engine Methods). eg-core/broker + amqp_wire/mqtt_wire.
- **Redis pub/sub + S3 multipart completeness (`CONCEPT:EG-307`)** — Redis
  `SUBSCRIBE`/`PSUBSCRIBE`/`PUBLISH`/`UNSUBSCRIBE` pub-sub + `MULTI`/`EXEC` transactions on the RESP wire
  (EG-174), and S3 **multipart upload** (Create/Upload-Part/Complete/Abort) + **range GET** on the S3
  surface (EG-176). server/redis_wire + server/s3.
- **ICV write-path enforcement (`CONCEPT:EG-300`)** — EG-146 integrity-constraint-validation wired into the
  commit/write path: a guard evaluates the proposed change set against registered SHACL-as-constraints and
  **rejects** a transaction that will introduce a violation (constraint-enforced transactions), configurable
  enforce/warn. eg-rdf/eg-shacl + commit hook.
- **OBDA full R2RML Turtle parse (`CONCEPT:EG-305`)** — standard R2RML mapping documents in Turtle
  (`rr:TriplesMap`/`rr:logicalTable`/`rr:subjectMap`/`rr:predicateObjectMap`/`rr:template`/`rr:column`) parse
  into the EG-101 VirtualGraph model, so a real R2RML file drives an OBDA virtual graph. eg-rdf.
- **Geospatial format `I/O`: Shapefile/KML/GeoParquet (`CONCEPT:EG-306`)** — a reader/writer for ESRI
  **Shapefile** (.shp/.dbf/.shx), **KML/KMZ**, and **GeoParquet**, round-tripping eg-geo geometries +
  attributes and completing the map-data ingest/export matrix alongside GeoJSON/WKB/GPX (EG-264). eg-geo.
- **Routing turn-restrictions + time-windows (`CONCEPT:EG-312`)** — EG-266 routing extended with
  turn-restriction penalties (via edge/turn cost) and **time-window / time-dependent** edge weights (cost as
  a function of departure time) for realistic logistics routing. eg-geo.
- **PromQL extended function set (`CONCEPT:EG-302`)** — the EG-172 PromQL evaluator gains the `_over_time`
  family (sum/avg/min/max/count/stddev/quantile), `delta`/`idelta`/`deriv`, `topk`/`bottomk`/`quantile`,
  `label_replace`/`label_join`, and `clamp*`. eg-tsdb.
- **OTel export + Prometheus remote-write + OTLP (`CONCEPT:EG-316`)** — the engine exports its **own**
  metrics/traces to an external OTel collector (OTLP push) and accepts a **Prometheus remote-write**
  receiver, closing the observability loop (the engine ingests **and** emits). Adds a protobuf (`prost`) dep
  behind an `otel-export` feature; out of `pi`. server/obs.
- **Real KV warm-tier compression (`CONCEPT:EG-315`)** — the eg-kvcache warm tier's RLE fallback is replaced
  with real **zstd** (optional lz4) compression behind a feature, for effective RAM offload of KV blocks.
  eg-kvcache; out of `pi`.
- **Memory/scene/trajectory wire-Op + MCP surface (`CONCEPT:EG-318`)** — the eg-core agent-memory +
  scene-graph + trajectory library APIs (EG-087/099/220/221/222) are exposed over the wire as additive
  `Method`s (CreateSummary/Consolidate/Maintain/SceneObject/Trajectory ops) + dispatch handlers + WAL replay,
  so AU/MCP can drive them remotely (previously in-process only). eg-core + protocol/dispatch.
- **Real-time QoS/SLO scheduler (`CONCEPT:EG-320`)** — a QoS/SLO-aware request scheduler in the
  server/transport: per-tenant/priority admission + deadline scheduling + backpressure so latency-critical
  requests meet SLOs under load. server.
- **Durable persistence hardening (`CONCEPT:EG-303`/`304`/`308`/`309`)** — RBAC roles/grants + agent
  identities persist to redb and reload at boot (EG-303, previously in-memory); derived tensors from
  `Op::TensorOp`/`Op::TensorScan` write **back** into the EG-085 content-addressed tensor store on the exec
  path (EG-304, durable + dedup-shared); the EG-084 inverted JSONPath index persists to redb + rehydrates at
  boot and feeds planner cost `Stats` (EG-308); and EG-243 federated search gains **typed** SQL + SPARQL
  result fusion (schema-aware column union + typed dedup/merge, not just hashed-key union) (EG-309).

## [2.2.0] - 2026-07-02

> **Minor, additive.** The "Universal-DB parity" session (waves 18–22,
> ~115 shipped concepts). Every feature below is behind its own Cargo feature and its own
> opt-in listener/env — a default/`pi`/`node`/`full` build that sets no new address is
> byte-for-byte the 2.1.0 engine. All pre-commit gates green. New surfaces fold into the
> deployment tiers per [`docs/operations/runbook.md`](docs/operations/runbook.md) (broker /
> PromQL / traces / S3 / NL-query / GeoSPARQL / federated-search / kvcache-server → `node`+`full`;
> the AMQP/MQTT/STOMP/Bolt/Redis wires → `cluster`).

### Added

- **Multi-wire keystone + the new protocol wires (`CONCEPT:EG-074`..`077`/`159`/`174`/`176`/`275`/`281`/`282`)** —
  the wire-agnostic `WireProtocol` trait (`EG-074`, parse→classify→`eg_query` exec→encode) that Postgres
  refactored behind with no behavior change now backs a family of hand-rolled listeners, each reusing the
  ONE exec path: **SQLite** NDJSON served surface (`EG-075`), **MySQL/MariaDB** handshake-v10 protocol
  (`EG-076`), **MSSQL** TDS (`EG-077`), **Neo4j Bolt** v4.4 / PackStream v2 routing RUN's Cypher to eg-query
  (`EG-159`), **Redis** RESP2/RESP3 over the durable KV surface (`EG-174`), an **S3-compatible** REST object
  surface over the BLOB CAS with SigV4-lite auth (`EG-176`), and the **AMQP 0.9.1** broker wire (`EG-275`).
- **Message broker + streams (`CONCEPT:EG-275`..`284`)** — the `KG-2.303` claim/ack work-queue is extended
  into a RabbitMQ-class broker: durable direct/topic/fanout exchanges + bindings/routing-keys + queues as
  `__control__` nodes (`EG-275`), **DLQs** (`EG-276`), **message TTL + queue expiry** (`EG-277`), **priority
  queues** (`EG-278`), **delayed/scheduled delivery** (`EG-279`), Kafka-style **replayable append-log streams**
  (`EG-283`), and **publisher confirms + consumer QoS acks** (`EG-284`). Reached over AMQP (`EG-275`), **MQTT
  3.1.1** (`EG-281`), and **STOMP 1.2** (`EG-282`) wires that map pub/sub onto the same primitives.
- **Observability suite (`CONCEPT:EG-163`/`165`/`172`/`243`)** — a **PromQL** evaluator + Prometheus HTTP query
  API over the eg-tsdb metric series (`EG-172`); **distributed traces** — OTLP/OTLP-JSON span ingest on
  `/v1/traces` into a span store + trace search (`EG-163`); **VRL-style ingest pipelines** (parse/filter/set/
  rename transforms at log/event ingest) (`EG-165`); and **super-cluster federated search** — a `/federated`
  entry that fans a read across a peer registry, unions/de-dups + RRF-re-ranks, tolerating slow/dead peers
  (`EG-243`). These build on the `EG-160`/`161` OpenObserve-style log ingestion + Parquet segments.
- **Postgres parity (`CONCEPT:EG-089`/`103`/`104`/`114`/`116`/`117`/`118`/`119`)** — `pg_catalog` +
  `information_schema` system views (`EG-103`), array/range types + common functions (`EG-104`), Apache-AGE
  `cypher()` over pgwire (`EG-114`), pgvector index pushdown (`EG-116`), TimescaleDB hypertables + continuous
  aggregates (`EG-117`), SQL stored functions via `CREATE FUNCTION` (`EG-118`), ParadeDB `@@@` BM25 full-text
  (`EG-119`), and columnar storage + SQL window frames (`EG-089`) — the drop-in surface for unmodified
  Postgres clients/ORMs and the pg-extension ecosystem (gated by the `EG-102` `CREATE EXTENSION` catalog).
- **RDF / SPARQL / OWL completeness (`CONCEPT:EG-101`/`133`..`137`/`146`/`155`/`261`)** — OGC **GeoSPARQL**
  baseline (`geo:`/`geof:` vocab, WKT/GML literals, `sfWithin`/`sfIntersects`/`distance`) (`EG-261`); **RCC8 +
  Egenhofer** topological relation families (`EG-155`); **JSON-LD** serialize/parse (`EG-136`); **TriG +
  N-Quads + RDF/XML** serialization (`EG-137`); SPARQL algebra completeness — ORDER BY/VALUES/MINUS/EXISTS
  (`EG-135`); **Integrity Constraint Validation** (ICV) (`EG-146`); **OBDA virtual graphs** (R2RML) (`EG-101`);
  **ShEx** shape-expression validation (`EG-133`); and the SPARQL 1.1 **Graph Store Protocol** + `COPY`/`MOVE`/
  `ADD` (`EG-134`).
- **Graph / Cypher / GraphQL (`CONCEPT:EG-144`/`159`/`295`/`296`)** — graph-data-science algorithms
  (centrality/community/pathfinding, reusing eg-compute) (`EG-144`); Neo4j **Bolt** wire (`EG-159`); GraphQL
  **Apollo Federation v2** subgraph support — `_service{sdl}` + `_entities` + `@key`/`@shareable`/`@external`
  (`EG-295`); and GraphQL **enterprise hardening** — APQ, query depth/complexity limits (`EG-296`).
- **New modalities (`CONCEPT:EG-084`..`089`)** — document/JSON deep indexing (`EG-084`), array/tensor store
  (`EG-085`), probabilistic / uncertainty distribution-valued properties (`EG-086`), scene-graph / 3D world
  model (`EG-087`), event-stream + complex-event-processing (`EG-088`), and columnar storage + SQL window
  frames (`EG-089`).
- **GIS / logistics (`CONCEPT:EG-255`..`267`)** — coordinate-reference-systems + reprojection (`EG-255`, CRS
  registry `EG-262`), geodesic ops (`EG-256`), full geometry model incl. multi-geometries + holes (`EG-257`),
  DE-9IM topological relations (`EG-258`), constructive geometry algebra (`EG-259`), durable **R-tree** spatial
  index (`EG-263`), geospatial format `I/O` — GeoJSON/WKB/GPX (`EG-264`), **map tiling** XYZ/TMS + Mapbox Vector
  Tiles (`EG-265`), **weighted routing + isochrones + TSP** (`EG-266`), and geo-anchored **map-based task
  tracking** (`EG-267`). Pure-Rust, no PROJ/C dep.
- **Agent-native memory + retrieval (`CONCEPT:EG-078`/`080`/`195`/`220`/`221`/`222`)** — the hierarchical
  summary-node memory tier (`EG-220`), episodic→semantic consolidation primitive (`EG-221`), memory decay +
  reinforcement maintenance (`EG-222`), **LeanRAG** hierarchical retrieval that drills summary→supporting
  through provenance edges (`EG-195`), and the **NL→query** seam: an injected `NlPlanner` (`EG-078`) plus the
  standalone `Method::NlQuery` + `/nl` HTTP route + `nl_query('…')` SQL UDF (`EG-080`).
- **LLM KV-cache tier (`CONCEPT:EG-185`/`186`/`187`)** — a new `eg-kvcache` crate: a tiered hot/warm/cold
  key→block cache with promotion/demotion (`EG-185`), a content-addressed `SharedKvBackend` so parallel
  instances dedup + share KV blocks by token-hash (`EG-186`), and a gated HTTP endpoint + vLLM/LMCache
  connector (`EG-187`).
- **Robotics, OBDA, vector, RBAC, backup/PITR, docs & benchmarks** — multimodal sensor fusion (`EG-098`),
  action/policy/trajectory episodic memory (`EG-099`), OBDA virtual graphs (`EG-101`), an exact/flat vector
  index + recall harness alongside IVF-PQ ANN (`EG-297`), RBAC-at-scale — durable roles + hierarchy + grants
  on the `security` tier (`EG-092`), online backup / restore + **PITR** (`EG-090`), the massive-scale benchmark
  harness (`EG-096`), and the complete interface + operations documentation pass (`EG-095`).

## [2.1.0] - 2026-06-29

### Documentation
- **Universal-DB documentation accuracy pass** — `README.md`, `docs/capabilities.md`,
  `docs/roadmap.md`, `docs/interfaces/{sparql,sql,cypher,graphql}.md`, and
  `docs/architecture/engine.md` now reflect the engine's true, source-checked state. Features
  previously marked `🔶`/`🗺` but actually shipped are flipped to `✅`: SQL DDL + arbitrary user
  tables + `COPY`; SPARQL `ASK`/`CONSTRUCT`/`DESCRIBE` + `UPDATE` + the W3C `/sparql` HTTP
  endpoint + the named-graph quad dataset; Cypher writes (`CREATE`/`MERGE`/`SET`/`DELETE`);
  GraphQL mutations; the generic namespaced KV surface; multi-Raft groups + `GroupRouter` +
  online resharding; and N-participant cross-shard 2PC. `roadmap.md` is rewritten around the
  remaining "Universal-DB Program" items (`CONCEPT:EG-045..082`), each of which flips its
  capability-matrix row to `✅` as it lands.

### Added
- **Reserved read-admission lane (`CONCEPT:EG-044`)** — an interactive MCP read/query is now
  NEVER shed to `BUSY` behind an ingestion write firehose. The transport admission classifies
  read vs write (`requires_write`) and routes through a pure, unit-testable `admit_request`: a
  READ that loses the normal global+per-graph admission FALLS BACK to a dedicated
  `ServerState::read_admission` semaphore (auto-sized `max_inflight/8`, clamped 8..1024; env
  `EPISTEMIC_GRAPH_READ_RESERVED`) that writes can never touch and that BYPASSES the per-graph
  cap — so even when the `__commons__` firehose saturates both the global pool and that graph's
  cap, reads keep an open lane. Writes stay strictly back-pressured (shed `BUSY`, retry; never
  dropped). Only a genuine read flood that also fills the reserved lane is shed. New counter
  `epistemic_graph_read_reserved_admitted_total`. Reads continue to serve from MVCC snapshots
  (in-memory `GraphCore` snapshot for Cypher/SQL/GraphQL; `begin_read()` for the redb
  read-through, `CONCEPT:EG-027`), so the engine's redb tier never returns "database is locked".
  Proven by 3 new `transport::tests` (saturated-pool read admit, read-lane bound, 200 concurrent
  reads survive max write load on the hot graph).

## [0.32.0]

### Added
- **Per-graph write coalescer (`CONCEPT:KG-2.182`)** — concurrent single-op writes to ONE hot
  graph (the `__commons__` ingestion firehose) now batch onto a lazily-created per-graph writer
  (`src/write_coalescer.rs`) and apply under ONE `topo.write()` per batch, collapsing N
  topology-lock acquisitions into ⌈N/batch⌉. Writers are keyed by graph name in a `DashMap`
  (`ServerState.write_coalescer`) — created automatically for any new graph/connector, no
  hardcoded list (mirrors `per_graph_inflight`). `dirty`/WAL/gauge side-effects stay centralized
  in the dispatch shell, so durability and checkpoint contracts are byte-for-byte unchanged; CAS
  stays exactly-once; a full bounded queue falls back to the inline single-op path (never a stall
  or a drop). Default ON, batch auto-sized from cpu count; opt out with
  `EPISTEMIC_GRAPH_WRITE_COALESCE=0`. New Prometheus counters
  `epistemic_graph_write_batches_total` / `epistemic_graph_write_batched_ops_total` per graph.
  Micro-benchmark (50k writes, 64 pipelined producers, one graph): **57.5× fewer lock
  acquisitions, ~2× wall-clock**. See `docs/architecture/write-coalescer.md`.

### Added (prior, unreleased)
- **Per-graph memory cap (E1/E3)** — `EPISTEMIC_GRAPH_MAX_NODES_PER_GRAPH` (0=off): a periodic
  sweep (`EPISTEMIC_GRAPH_MEMCAP_INTERVAL`, default 10s) evicts any over-cap graph back to the cap
  via the existing LRU, so a shard **degrades instead of OOM-killing every tenant on it** (evicted
  nodes re-hydrate from the durable tier). Sweep never touches the write hot path. Also documents
  the durability model in `AGENTS.md`: the engine is a **rebuildable cache** over the abstracted
  durable backend (Postgres/neo4j/falkordb/ladybug), not the source of truth — hence no in-engine
  replication/consensus.
- **Rust CI gate (D1)** — `rust-ci.yml` runs `clippy -D warnings` + tests across the cargo feature
  matrix, the mechanical gate keeping the workspace from re-forming into a monolith.

### Changed
- **Cargo workspace decomposition** — the engine is now a 4-crate workspace along an acyclic
  dependency DAG `eg-types → eg-core → eg-compute → epistemic-graph` (imports point left only; a
  cycle won't compile). The Tokio server is decomposed into a thin `server/dispatch.rs` routing
  table over one `handlers/<domain>.rs` per protocol section, with write side-effects (in-flight
  gauge / `mark_dirty` / WAL enqueue) centralized in the shell. Cargo feature flags are now **real**
  (a slim `--features server` build links neither nalgebra nor tree-sitter), and a gated-out method
  falls to an explicit "not available in this build" arm. Dead `compute`/`execution` modules removed
  (No-Legacy). `tokio` trimmed from `"full"` to its used feature set + `deny(unsafe_code)`.
- **`__bus__` commons graph renamed to `__commons__` (C3)** — the default commons graph was never a
  message bus; the misleading name is gone (atomic across every consumer, no alias kept).

### Removed
- **In-engine Kafka event bus (C1)** — removed as dead code; event distribution is the durable
  backend's job, not the cache layer's.

### Fixed
- **WAL append moved off the tokio reactor (A1/A5)** — the synchronous WAL write that stalled the
  reactor is now off the hot path with group-commit fsync.
- **Per-call RPC timeout in the Python client (B1)** — every client RPC is now bounded by a
  per-call timeout; a hung shard no longer blocks the caller forever.
- **Batched node/edge property reads (A2)** — property reads are batched into one round-trip
  instead of per-element calls.
- **HNSW tombstones + deferred compaction (A4)** — vector overwrites tombstone instead of rebuilding
  the index per write, with compaction deferred.
- **Kyle insider/stealth surveillance kernels (CONCEPT:KG-2.20k)** — `kyle_lambda`
  (empirical Kyle's λ price impact, OLS of Δprice on signed net flow) and
  `surveillance_risk` (informed-flow share via `vpin_pm`, detection hazard,
  cumulative suspicion, stealth ratio, and a squashed `legal_risk_score` ∈ [0,1])
  in `crates/eg-compute/src/finance/quant.rs`, wired across `protocol.rs`,
  `handlers/finance.rs` and the Python client (`finance.kyle_lambda` /
  `finance.surveillance_risk`). Distils arXiv:2605.27684; defensive
  surveillance + maker adverse-selection protection only. Round-trip + unit
  tests added.
- **Protocol drift gate (CONCEPT:KG-2.19)** — `tests/test_protocol_parity.py` asserts the
  hand-written Python client and the Rust `Method` enum (165 variants) stay in lockstep across the
  PyO3-free MessagePack boundary: no client `_send("X")` without a matching variant, and the set of
  variants with no client binding is ratcheted against `tests/protocol_unbound_baseline.txt`. Wired
  into `rust-ci.yml` as a fast `--noconftest` job (no wheel build). Documented in
  `docs/transport_boundary_adr.md`.

- **`ParseFiles` batch AST op (CONCEPT:KG-2.16)** — parse N files in ONE round-trip instead of N
  per-file `ParseFile` calls. `Method::ParseFiles { files_msgpack }` (a MessagePack
  `Vec<(path, source)>`) → `parser::tree_sitter::parse_files`, which fans the files across rayon
  (each parse is stateless), returns an **ordered** `Vec<ParseResult>` (1:1 with input), and maps a
  per-file parse failure to an empty result so the batch never aborts. `Health` now advertises
  `version` + `ops` (e.g. `["ParseFiles"]`) for client capability negotiation. Client:
  `GraphOperationsClient.parse_files()` + `EpistemicGraphClient.supports()`. Version → 0.27.0.
- **Training loss / optimizer kernels (CONCEPT:KG-2.22)** — `src/datascience/training.rs`: pure-Rust
  `softmax` / `log_softmax`, `cross_entropy` (+ analytic grad), `dpo_loss` (Bradley-Terry, + chosen/rejected
  grads), `grpo_surrogate` (PPO/GRPO clipped, + grad with zero-grad clip region), `kl_divergence` (Schulman k3),
  and `adam_step` / `sgd_step` optimizers. The Wave-C / C1 performance path for the in-house training substrate
  — mirrors the pure-Python reference (`agent-utilities graph/training_signals.py`) and the torch kernels
  (`data-science-mcp trainers/objectives.py`), letting a trainer batch a step over the wire in one round-trip.
  Exposed end-to-end: `Method::Ds*` variants (`src/protocol.rs`), dispatch arms (`src/server.rs`), and
  `client.datascience.{softmax,log_softmax,cross_entropy,dpo_loss,grpo_surrogate,kl_divergence,adam_step,sgd_step}`
  (`epistemic_graph/client.py`, auto-exposed on the sync client). No candle/GPU — matches the existing pure-Rust
  `datascience` style. Tests: 8 inline Rust unit tests + 8 Python round-trip tests (`tests/test_compute_primitives.py`).

## [0.1.0] — 2026-05-24

### Added
- Initial Rust `epistemic-graph` engine implementation using `petgraph` stable graph.
- PyO3-based Python native extension bindings.
- DFS-based cycle detection returning exact cycle paths.
- BFS-based shortest path search and blast radius calculator.
- Applied ecosystem package standards including pre-commit, bumpversion, gitattributes, codespell, and pytest suite.
- Multi-stage testing Dockerfile and compose layout.
