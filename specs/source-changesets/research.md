# MEDULLA-SCM research

## 2026-12-05: gates, embeddings and releases inside the engine

### Question

What is still missing for the ecosystem to be developed inside the engine, with the source graph as the working system of record, gates run natively, and releases cut from it?

### Inputs

Two published redesigns of source control for very large monorepositories (2026) were read.

- **A changeset-log system.** It replaced git outright. A changeset lists only the files changed against its first parent, with content-addressed blob pointers. A ref update is one compare-and-swap. Blame, path history and the commit graph are derived data. Commits, rebases and merges run on the server; there is no push. Clients are always online, and the working copy is optional and sparse. Jobs read a diff against a merge base without a checkout. It runs tiered read caches with the same calls at every tier, and post-landing testing with automated bisect and revert in place of a global merge queue.
- **A git-compatible backend.** It kept the git protocol and client and rebuilt the server. Pushes stream into immutable packs in a blob store. Each ref is versioned in a metadata store with per-ref compare-and-swap and causal, not global, consistency. Fetch planning is logarithmic, packs are compacted in levels and reused across clients, and regional caches serve them.

### What this repository already has

The first design is close to this spec: the changeset log (R001 to R003), trees by query (R004), derived history and blame (R005), a live code graph (R006), path grants (R007), verdict records (R008), bisect and revert (R009), git import and export with identical ids (R010, R014), agent provenance (R012) and symbol edits (R013). `MEDULLA-SDLC-R012` already makes every ecosystem repository ingested, spec rows records, and changesets bound to rows. So the work here is the gaps, not a new system.

### Gaps and decisions

1. **The engine records verdicts but does not run gates.** Today a harness runs the hooks and posts verdicts. Decision: gates become engine tasks (R015). Their definitions are records (R015.1). Structural gates run over the graph as shapes or queries (R015.2), which is where an ontology-driven engine is stronger than a file-based one. Selection uses the reasoned dependency closure (R015.3). Verdicts are reused per gate input closure (R015.4). Admission honours declared worker capacity, cheap first (R015.5). One task registry and one state machine carry every background job (R015.6). Tool gates read only their input closure and run in the meristem sandbox (R015.7).
2. **Merge model.** The first design drops the global merge queue for post-landing tests plus bisect and revert. Decision: support both per branch (R015.8). `PreLand` stays the default for public repositories, because the public mirror keeps owner-only merges.
3. **Embeddings.** Freshness was implicit. Decision: re-embed only changed bodies, off the accept path, and expose `freshness: pending` rather than a stale vector (R006.1).
4. **Footprint.** Ingesting the whole ecosystem must not repeat the disk pressure that retired a build host. Decision: a bound derived from the laptop-size targets, checked before write (R006.2).
5. **Release.** Package index trusted publishing accepts identities from hosted CI providers only. Decision: a sandboxed build runs as a tool gate and the engine records its artifact (R016.1), tags through the mirror (R016.2), public CI publishes keylessly, and the two digests are compared (R016.3). The engine never holds an index token.
6. **Read tiers.** Both designs serve reads through tiered caches. Not specified yet: at the ecosystem's current size one engine serves the reads. Revisit when the read rate of agents measures above one engine's capacity.

### Dependencies and order

- Reasoner speed gates R015.2 and R015.3: the shape and closure work needs the reasoner's 1 s bound met on the ecosystem code graph first (tracked in the reasoner performance issue).
- Owner and tenant stamping at the write chokepoint (`MEDULLA-IDENTITY-R760.6`) must land before agents edit code nodes at scale.
- Order: R006.1 and R006.2, then R015.1, .6, .5, .4, .3, .7, then R015.2 one gate at a time with its parity test, then R015.8 and .9, then R016.

### Rows to file in other repositories

- `PIPE`: the gate catalog record each repository adopts (gate id, kind, inputs, cost class), and the release rule that a publish reads engine verdicts for the tagged head.
- `ARBORA`: served gate operations (status of a changeset's gates, re-run, landing policy) over the door.
- `MERISTEM`: the sandbox that materializes a `Tool` gate's input closure, runs the tool with no network, and returns the verdict and any build artifacts.
- `SCION`: the client calls for gate status and verdict reads.
