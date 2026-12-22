# MEDULLA-BUSINESS-OPS — Business operations pack and deterministic rule evaluation

Owner: medulla. Cross-repo IDs to file: ARBORA-OPS (scheduling, approval queue serving, served digest operations), SCION-SDK (connector mappings into the pack), MERISTEM-HARNESS-CYCLE (role-agent runs that call these queries), OVERSTORY-APPS and TUIG (digest views).

## Outcome and boundary

A small organization, or one person, runs its operations through role agents on a small local model. The engine holds the organization's facts with full provenance. The engine also computes the answers that a small model computes badly: due dates, thresholds, matches, reorder points and phrase checks. The model asks a question. The engine returns a deterministic answer with the inputs it used.

Medulla owns the vocabulary, the stored rules, the evaluation and the queries. Medulla never schedules a run, never serves an approval queue and never executes an action. The caller supplies the as-of time. A rule never reads a clock.

The pack is business-agnostic. No class IRI, property IRI or rule name contains a brand, a product or an organization name. Every class rolls up to a core class.

## Why a new spec

Search: `git grep -n -iE "obligation|recurrence|reconcil|reorder|ApprovalMatrix|TaxReturn|Refund|Payout" -- specs crates/medulla-core/ontology`. Result: no spec owns an operations pack or rule evaluation over it. `commercial-v1.ttl` owns `:Customer`, `:PurchaseOrder` and `:PurchaseInvoice`. `supply_chain-v1.ttl` owns `:Supplier`. `finance-v1.ttl` owns accounts and ledger lines. `personal-v1.ttl` owns `:RecurringEvent`. Core owns `:Order`, `:Incident`, `:Policy` and `:LegalEntity`. This spec reuses all of them and adds only the missing terms. Action provenance extends `MEDULLA-DECISION-ENGINE-R869`. Tenant separation extends `MEDULLA-IDENTITY-R727`.

## Scope

Component: ontology and packs, UQL evaluation stages, stored queries.
Part: eg.bizops — Business operations

Non-goals:
- The engine never moves money, files a return or publishes content.
- The engine never schedules evaluation. Arbora triggers it.
- The engine adds no `Method` variant for any question. Every question is a UQL query over the pack.

## User Scenarios & Testing

### User Story 1 - Hold the organization's facts in one pack (Priority: P1)

An operator loads orders, payments, batches and obligations from connectors. The engine stores them as typed nodes that roll up to core classes.

1. **Given** an order, a payment and a payout from three sources, **When** they are ingested, **Then** one query joins them with provenance per leg.
2. **Given** a class in the pack, **When** the census runs, **Then** it has a subclass path to a core class and no product name in its IRI.

### User Story 2 - Offload reasoning to the engine (Priority: P1)

A role agent asks "when is the next filing due" or "does this obligation apply at revenue X". The engine returns the answer and the inputs.

1. **Given** a monthly rule and an as-of time, **When** the agent queries, **Then** the next three due dates return with the holiday calendar revision.
2. **Given** copy text with one forbidden phrase, **When** the agent checks it, **Then** the verdict is `fail` with the matched span.

### User Story 3 - Answer the owner's weekly questions (Priority: P1)

The owner asks what needs approval, what is overdue and what changed this week. Each is a stored query over the pack.

1. **Given** two pending approvals and one overdue obligation, **When** the digest queries run, **Then** each returns its rows with the facts behind them.

### User Story 4 - Cook and shop from what the household has (Priority: P1)

1. **Given** a stock system and a week of planned meals, **When** the shortfall rule runs, **Then** each ingredient is covered, short or reported as not convertible (`MEDULLA-BUSINESS-OPS-R008.3`).
2. **Given** food that ends in 7 days, **When** the expiry query runs, **Then** the soonest item is first (`MEDULLA-BUSINESS-OPS-R008.1`).

### User Story 5 - Pay less for food that meets the rules of the household (Priority: P1)

1. **Given** three own price observations, **When** an offer is judged, **Then** the verdict compares it with their median (`MEDULLA-BUSINESS-OPS-R008.4`).
2. **Given** a grass-fed requirement and an offer with only a seller statement, **When** offers are chosen, **Then** the offer is excluded as unverified (`MEDULLA-BUSINESS-OPS-R008.5`).

### User Story 6 - Eat for the training goal (Priority: P1)

1. **Given** a weight, a height, an age and a goal, **When** the target rule runs, **Then** a proposal with steps and a notice returns and nothing is written (`MEDULLA-BUSINESS-OPS-R009.2`).
2. **Given** 10 logged days of 14, **When** the trend rule runs, **Then** it returns the gap and at most one capped change (`MEDULLA-BUSINESS-OPS-R009.4`).

### User Story 7 - Know what exists, where it is and what it needs (Priority: P2)

1. **Given** three inventory systems, **When** the person asks where a thing is, **Then** one answer gives the storage path and the source (`MEDULLA-BUSINESS-OPS-R008.2`).
2. **Given** a parts list, **When** the shortfall and offer rules run, **Then** the result names the missing parts and the cheapest offers (`MEDULLA-BUSINESS-OPS-R008.5`).

### User Story 8 - Reach new customers without breaking a rule (Priority: P2)

1. **Given** a contact who opted out, **When** eligibility is asked, **Then** the answer is suppressed, also after a new import (`MEDULLA-BUSINESS-OPS-R010.4`).

### Edge Cases

- A rule with an unknown version refuses with `RULE_VERSION_UNKNOWN` and evaluates nothing.
- A phrase that is in neither set returns `needs_review`, never `pass`.
- A reconciliation with two equal candidates picks by the fixed tie-break and reports the tie.
- A request with no as-of time refuses with `ASOF_REQUIRED`.
- Two units of one food without a conversion: the line returns `unit_unconvertible` (`MEDULLA-BUSINESS-OPS-R008.3`).
- A seller calls every price a promotion: the verdict uses the own history only (`MEDULLA-BUSINESS-OPS-R008.4`).
- A diary with gaps returns `insufficient_data` (`MEDULLA-BUSINESS-OPS-R009.4`).
- A contact outside the United States is not eligible until a region record exists (`MEDULLA-BUSINESS-OPS-R010.2`).

### Assumptions

- The caller supplies the as-of time, the holiday calendar and the tax regime as facts; the engine ships no jurisdiction data.
- Arbora triggers evaluation on a schedule; this spec adds no scheduler.
- Connectors map external systems into the pack; this spec adds no connector.
- The money rule, the state-machine rule and the numeric registry of their owning specs apply unchanged.

## Requirements

- **FR-001**: One pack models profile, products, orders, money, procurement, compliance, tax, approvals, deploys and incidents. Rows: `MEDULLA-BUSINESS-OPS-R001`.
- **FR-002**: Five rule kinds evaluate deterministically through UQL. Rows: `MEDULLA-BUSINESS-OPS-R002`.
- **FR-003**: The owner digest answers as stored queries with as-of reads. Rows: `MEDULLA-BUSINESS-OPS-R003`.
- **FR-004**: Approvals, gate decisions and deploys are stored so that action provenance can link to them. Rows: `MEDULLA-BUSINESS-OPS-R001.7`. The provenance rows live in the decision-engine spec.
- **FR-005**: The digest runs under the caller's tenant and scope. Rows: `MEDULLA-BUSINESS-OPS-R003.3`. Tenant separation and sharing live in the identity spec.
- **FR-006**: The pack holds the household, offer, asset and parts terms. Rows: `MEDULLA-BUSINESS-OPS-R007`.
- **FR-007**: The engine answers the household and purchasing questions. Rows: `MEDULLA-BUSINESS-OPS-R008`.
- **FR-008**: The engine joins training, meals, stock and offers and proposes only. Rows: `MEDULLA-BUSINESS-OPS-R009`.
- **FR-009**: The engine decides per recipient whether a message may go. Rows: `MEDULLA-BUSINESS-OPS-R010`.

## Success Criteria

- **SC-001**: Every rule kind returns the same bytes for the same inputs on two architectures. Rows: `MEDULLA-BUSINESS-OPS-R002.9`.
- **SC-002**: No rule evaluation reads a wall clock. Rows: `MEDULLA-BUSINESS-OPS-R002.10`.
- **SC-003**: No pack class lacks a core subclass path. Rows: `MEDULLA-BUSINESS-OPS-R001.8`.
- **SC-004**: No meal, offer or parts answer hides an unconvertible unit, an unknown price or an unverified claim. Rows: `MEDULLA-BUSINESS-OPS-R008.3`, `MEDULLA-BUSINESS-OPS-R008.5`, `MEDULLA-BUSINESS-OPS-R009.3`.
- **SC-005**: No message is eligible for a contact with an active opt-out. Rows: `MEDULLA-BUSINESS-OPS-R010.4`.

## Cross-repository rows to file

| Owner | Needed row |
|---|---|
| ARBORA | Trigger recurrence evaluation on a schedule and call the digest queries. |
| ARBORA | Serve the approval queue and record the approver's signed decision. |
| SCION-SDK | Provide the generic order, payment, payout and stock mapping helpers. |
| CONN-* | Map each external system to the pack classes. |
| MERISTEM | Let a role run call the stored queries and cite the returned inputs. |
| OVERSTORY, TUIG | Render the digest and the "why" chain. |
