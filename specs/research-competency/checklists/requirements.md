# MEDULLA-CQ-RESEARCH — Requirements quality checklist

- [x] Every requirement ID in `requirements.md` has a definition, acceptance and bound tests.
- [x] The five question kinds are stated verbatim in `spec.md` and each has an acceptance
  scenario and a served test.
- [x] The evidence-status vocabulary is a closed set of five individuals; the shapes refuse
  an open set (`RESEARCH_STATUS_OPEN_SET`).
- [x] The layer discipline is encoded: interpretive claims carry no mechanistic
  verification edge (`RESEARCH_INTERPRETIVE_VERIFIED`).
- [x] Excluded claims link a conservation fact and a reinterpretation; unreplicated claims
  link a prediction with a next test (`RESEARCH_EXCLUDED_UNLINKED`,
  `RESEARCH_UNREPLICATED_UNTESTED`).
- [x] No unsourced claim: quote and span are required at admission
  (`RESEARCH_CLAIM_UNSOURCED`).
- [x] Unavailable paths are typed abstentions, never silent gaps or invented rows
  (`EngineUnavailable`, `NoPrediction`, `Unanswerable`, delegated source reasons).
- [x] The machine-checked question is a projection of the served `ProvenClaims` answer; no
  second receipt store and no recomputed standing.
- [x] Claims, evidence, receipts, authority vocabulary, document ingestion and the served
  door are owned elsewhere and cited by ID; nothing is redeclared.
- [x] Fixtures name classes only; no fixture names a connector, endpoint or store.
- [x] Tenant isolation is proved in the journey test.
- [x] The spec directory is kebab-case and linked from `specs/README.md`.
- [x] No `status.json` is written by hand; delivery state is computed by the generator.
