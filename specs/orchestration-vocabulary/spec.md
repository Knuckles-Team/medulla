# MEDULLA-ORCH-VOCAB — Orchestration vocabulary

Component: Orchestration vocabulary
Part: eg.packs.vocab.orch — Orchestration vocabulary

## Outcome

The graph answers how a task runs. It states which steps a task has and in what order, which agents staff a topology, which skills, tools, prompts and models bind to each step, and how each harness run performed. The vocabulary adds no planner, router or generator. `AgentAssemble` (`MEDULLA-DECISION-ENGINE-R036`) reads it for its task list and writes the committed result back.

## Scope

Owner: `medulla` (native Rust and ontology files). The ontology files are in `crates/medulla-core/ontology/`. Writers are the Agent Library projection worker, the topology projection, the assemble commit, the harness admission path and the repository index route. Cross-repo consumers: arbora (`ARBORA-OPS`), meristem (`MERISTEM-HARNESS-CYCLE`) and the connector SDK (`SCION-SOURCE-INGEST-R013`).

Non-goals: the engine never generates text, never executes an agent and never applies an adjustment. Arbora owns admission and the served door. Meristem owns agent execution.

Why a spec of its own: no other spec owns the terms, shapes and run-trace records that the seven part-queries of `MEDULLA-CQ-ORCH` need.

## User Scenarios & Testing

### User Story 1 - Ask what steps a task has and in which order (Priority: P1)

The user is an operator or agent that plans work. The outcome is that one graph query returns the ordered steps and hand-offs of a task.

**Acceptance scenarios**

1. **Given** an operator has a task with `:hasStep` steps ordered by `:precedes`, **When** the Q1 query runs over the graph, **Then** the four steps come back in order, and a planted `:precedes` cycle is rejected by `:TaskStepShape`.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R001.4`, `MEDULLA-ORCH-VOCAB-R006.6` run this story through a production entry point.

### User Story 2 - Staff a topology from agent kinds and the Agent Library (Priority: P1)

The user is an assembly caller. The outcome is that slots, kinds, templates, A2A members, best practices and bindings answer from one graph.

**Acceptance scenarios**

1. **Given** a topology template has slots that require an agent kind and a library with templates and an A2A card, **When** `AgentAssemble` reads the vocabulary, **Then** only candidates of the required kind fill a verifier slot, and the answer abstains when none is visible.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R002.5`, `MEDULLA-ORCH-VOCAB-R003.7`, `MEDULLA-ORCH-VOCAB-R005.6`, `MEDULLA-ORCH-VOCAB-R007.4` run this story through a production entry point.

### User Story 3 - Register and gate the vocabulary (Priority: P1)

The user is a maintainer of the ontology. The outcome is that every ontology file and shape file is composed by the engine and kept in step with its gate.

**Acceptance scenarios**

1. **Given** the orchestration shapes file is a core schema source, **When** the engine composes the core sources, **Then** the shapes load and a stale ledger entry fails the gate.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R008.1` run this story through a production entry point.

### User Story 4 - Ingest and read back harness run traces and steps (Priority: P1)

The user is a harness that runs agents. The outcome is that a trace, its step digests, its observation windows and its durable units are stored once and read back in order.

**Acceptance scenarios**

1. **Given** a harness sends a shape-valid trace with three steps through `add_node`, **When** the engine admits it, **Then** the trace and steps read back in index order, and a replay differs first at the changed step.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R009.15`, `MEDULLA-ORCH-VOCAB-R009.17`, `MEDULLA-ORCH-VOCAB-R013.3`, `MEDULLA-ORCH-VOCAB-R013.6` run this story through a production entry point.

### User Story 5 - Compare configurations by metrics and measured facts (Priority: P2)

The user is an evaluator that tunes harness configuration. The outcome is that per-model and per-task-class metrics and measured model facts close the loop to `HarnessConfig`.

**Acceptance scenarios**

1. **Given** fixture traces are ingested through `AddNode`, **When** a metric statement runs through `Method::Uql`, **Then** the success rate, cost per solved task and overflow rate come back per group, and an empty group abstains.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R010.1` and `MEDULLA-ORCH-VOCAB-R011.11` run this story through a production entry point.

### User Story 6 - Index spec folders and policy as typed nodes (Priority: P2)

The user is a repository owner. The outcome is that spec files, requirement rows and policy sources become typed graph nodes behind review.

**Acceptance scenarios**

1. **Given** a scoped `IndexRepository` carries a fixture spec folder, **When** the repository route classifies the files, **Then** one task, goal, document, memory and policy node appear, each naming its rule, and an unknown file becomes a plain document.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R012.4`, `MEDULLA-ORCH-VOCAB-R012.6`, `MEDULLA-ORCH-VOCAB-R012.7.3` run this story through a production entry point.

### User Story 7 - Run an organization, teams and definitions (Priority: P2)

The user is an operator of an agent organization. The outcome is that roles, offers, twins, teams, prompt templates and workflow patterns are graph facts selected by named rules.

**Acceptance scenarios**

1. **Given** an organization chart, a team store and published definitions exist, **When** `recruit`, team scoring and template rendering run through the decision ladder, **Then** the answer names its ranking, and an edit creates a new revision without changing a published one.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R750.751`, `MEDULLA-ORCH-VOCAB-R800.3` run this story through a production entry point.

### User Story 8 - Keep harness components and lessons as versioned facts (Priority: P2)

The user is an improvement loop. The outcome is that component versions, adopted harnesses, contrasts and lessons keep their evidence and history.

**Acceptance scenarios**

1. **Given** two versions of a component exist with evidence runs, **When** the second is promoted and then rolled back, **Then** the pointer history shows both moves and the older version stays readable.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R801.7`, `MEDULLA-ORCH-VOCAB-R802.2` run this story through a production entry point.

### User Story 9 - Read standard process and decision models through core terms (Priority: P2)

The user is an analyst or a planner. The outcome is that BPMN 2.0 and DMN elements answer queries for the six core process terms.

**Acceptance scenarios**

1. **Given** a user task and a gateway as `:Bpmn` nodes, **When** a query asks for core classes, **Then** both return. The shapes refuse a flow without a target.
2. **Given** the `camunda-mcp` and `aris-mcp` pack ontologies, **When** they import, **Then** every BPMN and EPC class states one canonical step kind from the closed list and reaches a core process term, and no pack re-parents a core term.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R014.8` run this story through a production entry point.

### User Story 10 - Govern an action with one explicit machine (Priority: P1)

The user is a tenant admin or an operator. The outcome is that registering a work-item kind, elevating access or confirming a destructive plan is one governed action: proposed, previewed, approved by a distinct principal, spent once and audited.

**Acceptance scenarios**

1. **Given** a tenant principal proposes a new work-item kind, **When** the same principal tries to approve it, **Then** the engine refuses `GOVERNED_SELF_APPROVAL` and the kind stays unknown.
2. **Given** a `kind-registrar` approves the proposal, **When** the executor begins it twice, **Then** the first `begin` spends the approval, the second refuses `GOVERNED_ALREADY_SPENT`, and the kind submits for its tenant only.
3. **Given** an `Applied` registration, **When** a registrar revokes it, **Then** new submits refuse `WORK_ITEM_KIND_UNKNOWN` and items already submitted commit.

Independent test: the bound tests of `MEDULLA-ORCH-VOCAB-R821.4` and `MEDULLA-UNIFIED-DATA-PLANE-R766.3` run this story through the served methods.

### Edge Cases

- An unknown measurement stays unknown and never becomes zero or true.
- A refused write stores no partial node.
- A cross-tenant reference reads as absent and leaks no count.
- A duplicate requirement row id refuses that file and the other files continue.
- A version of a record that the decoder does not know fails closed.
- A stale review receipt or invariant generation keeps the prior policy set.

## Requirements

- **FR-001**: Every term, shape and import of the vocabulary exists in the named ontology file with its domain, range and constraint. Rows: `MEDULLA-ORCH-VOCAB-R001`, `MEDULLA-ORCH-VOCAB-R002`, `MEDULLA-ORCH-VOCAB-R003`, `MEDULLA-ORCH-VOCAB-R004`, `MEDULLA-ORCH-VOCAB-R005`, `MEDULLA-ORCH-VOCAB-R006`.
- **FR-002**: Assembly reads steps, kinds and bindings; the committed result is the sealed decision record, never a second graph copy. Rows: `MEDULLA-ORCH-VOCAB-R007`, `MEDULLA-ORCH-VOCAB-R616`.
- **FR-003**: The ontology sources are registered and the ledger stays in step. Rows: `MEDULLA-ORCH-VOCAB-R008`.
- **FR-004**: Run traces, steps, windows and durable units are admitted by shape and digest and read back in order. Rows: `MEDULLA-ORCH-VOCAB-R009`, `MEDULLA-ORCH-VOCAB-R013`.
- **FR-005**: Run-trace metrics and measured model facts are read and written through governed paths. Rows: `MEDULLA-ORCH-VOCAB-R010`, `MEDULLA-ORCH-VOCAB-R011`.
- **FR-006**: Spec folders and policy sources become typed nodes; policy activates only behind review. Rows: `MEDULLA-ORCH-VOCAB-R012`, `MEDULLA-ORCH-VOCAB-R806`.
- **FR-007**: Organization, team, definition and workflow records are graph facts with named selection rules. Rows: `MEDULLA-ORCH-VOCAB-R750`, `MEDULLA-ORCH-VOCAB-R751`, `MEDULLA-ORCH-VOCAB-R800`, `MEDULLA-ORCH-VOCAB-R808`.
- **FR-008**: Harness components and the improvement library keep versioned, evidenced history. Rows: `MEDULLA-ORCH-VOCAB-R801`, `MEDULLA-ORCH-VOCAB-R802`, `MEDULLA-ORCH-VOCAB-R810`.
- **FR-009**: BPMN 2.0 and DMN classes and the step binding properties roll up to six core process terms. Rows: `MEDULLA-ORCH-VOCAB-R014`.
- **FR-010**: every process class of every source, BPMN or EPC, states its canonical step kind with one closed annotation, so sources map onto one canonical workflow. Rows: `MEDULLA-ORCH-VOCAB-R014.9`, `MEDULLA-ORCH-VOCAB-R014.10`.
- **FR-011**: Each lifecycle named in these rows is an explicit state machine with one transition function, one stored state field, a typed refusal of illegal transitions and an ontology description (organization constitution Article XXXI). Rows: `MEDULLA-ORCH-VOCAB-R811`, `MEDULLA-ORCH-VOCAB-R811.1`, `MEDULLA-ORCH-VOCAB-R811.2`, `MEDULLA-ORCH-VOCAB-R811.3`, `MEDULLA-ORCH-VOCAB-R811.4`, `MEDULLA-ORCH-VOCAB-R811.5`, `MEDULLA-ORCH-VOCAB-R811.6`, `MEDULLA-ORCH-VOCAB-R811.7`, `MEDULLA-ORCH-VOCAB-R812`, `MEDULLA-ORCH-VOCAB-R812.1`, `MEDULLA-ORCH-VOCAB-R812.2`, `MEDULLA-ORCH-VOCAB-R812.3`, `MEDULLA-ORCH-VOCAB-R812.4`, `MEDULLA-ORCH-VOCAB-R812.5`, `MEDULLA-ORCH-VOCAB-R813`.
- **FR-012**: Every governed action is one record with one stored state, one transition function, a typed refusal, an ontology description, a declared kind, a distinct approver, a single spend, an audit event per edge, expiry as an event and tenant isolation. Rows: `MEDULLA-ORCH-VOCAB-R821`, `MEDULLA-ORCH-VOCAB-R821.1`, `MEDULLA-ORCH-VOCAB-R821.2`, `MEDULLA-ORCH-VOCAB-R821.3`, `MEDULLA-ORCH-VOCAB-R821.4`, `MEDULLA-ORCH-VOCAB-R821.5`, `MEDULLA-ORCH-VOCAB-R821.6`, `MEDULLA-ORCH-VOCAB-R821.7`, `MEDULLA-ORCH-VOCAB-R821.8`, `MEDULLA-ORCH-VOCAB-R821.9`, `MEDULLA-ORCH-VOCAB-R821.10`, `MEDULLA-ORCH-VOCAB-R821.11`, `MEDULLA-ORCH-VOCAB-R821.19`.
- **FR-013**: The graph keeps each output of a finished run with its author, step and digest, and serves them to a reader of the run. Rows: `MEDULLA-ORCH-VOCAB-R822`, `MEDULLA-ORCH-VOCAB-R823`.
- **FR-014**: Another way than the asked one is a declared record with its condition and its loss. Rows: `MEDULLA-ORCH-VOCAB-R824`, `MEDULLA-ORCH-VOCAB-R824.1`, `MEDULLA-ORCH-VOCAB-R824.2`.

## Success Criteria

- **SC-001**: Every closed set of the vocabulary (agent kinds, termination reasons) is declared once and enforced by a shape. Rows: `MEDULLA-ORCH-VOCAB-R002.1`, `MEDULLA-ORCH-VOCAB-R009.1`.
- **SC-002**: A planted `:precedes` or `swarm:feeds` cycle is rejected. Rows: `MEDULLA-ORCH-VOCAB-R001.3`, `MEDULLA-ORCH-VOCAB-R006.4`.
- **SC-003**: A refused run-trace write leaves the stored graph unchanged. Rows: `MEDULLA-ORCH-VOCAB-R009.15`, `MEDULLA-ORCH-VOCAB-R013.4`.
- **SC-004**: A metric group with no solved trace abstains and never reports zero cost. Rows: `MEDULLA-ORCH-VOCAB-R010.2`.
- **SC-005**: A measured fact without run evidence is refused at the `ModelProfile` publish. Rows: `MEDULLA-ORCH-VOCAB-R011`.
- **SC-006**: A replay of a stored trace names the first differing step. Rows: `MEDULLA-ORCH-VOCAB-R013.6`.
- **SC-007**: A policy rule that contradicts an invariant is never activated. Rows: `MEDULLA-ORCH-VOCAB-R012.7.3`.
- **SC-008**: A published definition revision is never changed by an edit. Rows: `MEDULLA-ORCH-VOCAB-R800.3`, `MEDULLA-ORCH-VOCAB-R800.4`.
- **SC-009**: Every `:Bpmn` and `:Dmn` class has exactly one core ancestor. Rows: `MEDULLA-ORCH-VOCAB-R014.2`, `MEDULLA-ORCH-VOCAB-R014.3`.
- **SC-010**: Every `:dagNodeKind` value in the core and pack ontologies is in the closed list. Rows: `MEDULLA-ORCH-VOCAB-R014.9`.
- **SC-011**: An effect never runs without an approved, unspent action, and the proposer never approves its own action. Rows: `MEDULLA-ORCH-VOCAB-R821.5`, `MEDULLA-ORCH-VOCAB-R821.6`.
- **SC-012**: A governed action of one tenant is absent for every other tenant, and a registered work-item kind is unknown to other tenants. Rows: `MEDULLA-ORCH-VOCAB-R821.9`.

## Assumptions

- Arbora supplies a verified principal and tenant on every served request.
- The reference host runs the nightly benchmark suite that measures each budget.
- Harness producers compute step digests with the one published recipe of `MEDULLA-ORCH-VOCAB-R013.2`.
- No generated artifact is committed, so there is no ledger to keep in step (`MEDULLA-SDLC-R020.1`).
