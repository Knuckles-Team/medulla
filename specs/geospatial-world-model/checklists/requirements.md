# MEDULLA-GEOSPATIAL — Requirements quality checklist

## Content quality

- [x] No implementation detail leaks into the user stories
- [x] Every story states a user, an outcome and a reason
- [x] Every mandatory section is complete

## Requirement completeness

- [x] No `[NEEDS CLARIFICATION: ...]` marker remains
- [x] Each row is testable and unambiguous
- [x] Each `SC-` criterion is measurable and technology-agnostic
- [x] Acceptance scenarios cover each story
- [x] Edge cases are listed
- [x] Scope is bounded and dependencies are named by row ID
- [x] Assumptions are listed

## Readiness

- [x] The owner repository is named (medulla) and matches the ecosystem
      boundary: vocabulary and facts are medulla's; served operations
      (arbora), feed fetching (connectors) and rendering (overstory,
      arbora-city, tuig, axil) are routed to their owners
- [x] The spec was searched against first: world-view-ontology (city space),
      environment-v1 (weather), life-v1 (organisms), the vocabulary specs —
      none owns real-world geospatial; "why a new spec" records the search
- [x] Cross-repo seams are named with the pattern they follow
      (ARBORA-FLEET-R084 served-read; world-reference `ontology_class`)
- [x] Bound tests exist for the landed rows (R001, R002); planned rows
      (R003–R005) name their planned tests and stay PENDING
- [x] The ethics boundary is a requirement, not a comment: no `:Person`
      domain, range or subclass, asserted by a bound test
- [x] Status is computed at read time; no status.json is committed
