# MEDULLA-WORLD-VIEW tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Producer first: the vocabulary (R001) lands before the layout derivation (R002), and the envelope read (R003) last; each row lands with its bound test.

- [ ] T001 [US1] MEDULLA-WORLD-VIEW-R001 Declare the spatial vocabulary (District, Building, Room, Street as `:Place` subclasses; hasInterior, position, positionX, positionZ, extentWidth, extentDepth; core locatedIn reused) in the existing world-view module `worldview-v1.ttl`.
- [ ] T002 [US1] MEDULLA-WORLD-VIEW-R002 Implement the layout derivation over the tenant connector catalog (districts by catalog group, deterministic plots) and the override store (stored only, with reason; stale reporting for removed connectors).
- [ ] T003 [US1] MEDULLA-WORLD-VIEW-R003 Implement the client-side world layout envelope in `medulla/world_view.py` (no new engine method; no writes on read).
- [ ] T004 [US1] MEDULLA-WORLD-VIEW-R001 Land the bound vocabulary test from [test-spec.md](test-spec.md) and run the ontology gate checks.
- [ ] T005 [US1] MEDULLA-WORLD-VIEW-R002 Land the bound layout test from [test-spec.md](test-spec.md) (derived placement never stored; override wins; stale override reported).
- [ ] T006 [US1] MEDULLA-WORLD-VIEW-R003 Land the bound test from [test-spec.md](test-spec.md) (envelope; empty catalog; no write on read).
- [ ] T007 MEDULLA-WORLD-VIEW-R004 Revisioned city-state facts
- [ ] T008 MEDULLA-WORLD-VIEW-R004.1 One function names a subject's human node
- [ ] T009 MEDULLA-WORLD-VIEW-R004.2 One read names the live city
- [ ] T010 MEDULLA-WORLD-VIEW-R004.3 A heartbeat writes only the caller's own node
- [ ] T011 MEDULLA-WORLD-VIEW-R005 Declare the link-keys vocabulary module (LinkKey, hasLinkKey, referencesLinkKey)
- [ ] T012 MEDULLA-WORLD-VIEW-R006 Declare the robotics vocabulary (Robot, Controller, Mission)
- [ ] T013 MEDULLA-WORLD-VIEW-R007 Declare the land-development and community vocabulary
