# MEDULLA-CQ-RESEARCH data model

## Question and report wire types

```text
ResearchQuestion
  question: ResearchQuestionKind

ResearchQuestionKind (closed enum)
  StatusReport | ThemeOverlap | OpenPredictions | MachineChecked | CitationAgreement

ResearchEvidenceReport
  rows:          Vec<ResearchClaimRow>   (sorted by claim_id)
  sources_used:  Vec<SourceUsed>         (reused from supply_chain_report.rs)
  abstentions:   Vec<ResearchAbstention>

ResearchClaimRow
  claim_id:         String
  quote:            String        (verbatim, non-empty)
  span:             String        (source address, non-empty)
  channel:          String        (video, document or feed identity)
  source_document:  String        (IRI of the :Document the claim is asserted in)
  layer:            ResearchLayer
  status:           EvidenceStatus
  verified_by:      Vec<String>  (IRIs of :Document)
  predictions:      Vec<PredictionRow>
  next_test:        Option<String>
  receipts:         Vec<ReceiptRow>    (claim_id, checker_id, toolchain_version,
                                        declaration, artifact_digest, axioms,
                                        has_sorry, verdict, standing)

ResearchLayer (closed enum, mirrors the vocabulary individuals)
  Interpretive | Pattern | Empirical

EvidenceStatus (closed enum, mirrors the vocabulary individuals)
  Established | ActiveFrontier | Unreplicated | ExcludedByConservation | NonFalsifiable

PredictionRow
  prediction_id: String
  statement:    String
  next_test:    String
  open:         bool

ResearchAbstention (closed enum)
  Source(ReportAbstention)          (delegated; supply_chain_report.rs)
  EngineUnavailable { method: String }
  NoPrediction    { claim_id: String }
  Unanswerable    { term: String }
```

All types derive `schemars::JsonSchema` under `contract-schema` and use
`deny_unknown_fields`. `ResearchClaimRow` refuses construction without `quote` and `span`.

## Vocabulary mapping (research-v1.ttl)

| Wire name | Ontology term | Kind |
|---|---|---|
| claim_id | `:claimId` | datatype on `:ResearchClaim` |
| quote | `:quote` | datatype on `:ResearchClaim` |
| span | `:span` | datatype on `:ResearchClaim` |
| channel | `:channel` | datatype on `:ResearchClaim` |
| layer | `:hasLayer` | object property → `:ResearchLayer` individual |
| status | `:hasStatus` | object property → `:EvidenceStatus` individual |
| theme | `:overlapsTheme` | object property → `:Theme` |
| prediction | `:predicts` | object property → `:TestablePrediction` |
| next test | `:nextTest` | datatype on `:TestablePrediction` |
| verification | `:verifiedBy` | object property → core `:Document` |
| asserted in | `:assertedIn` | object property → core `:Document` |
| conservation fact | `:conservationFact` | object property → `:Document` |
| reinterpretation | `:reinterpretation` | object property → `:Document` |
| citation | `:cites` (retrieval-v1.ttl, reused) | object property `:ResearchPaper` → `:ResearchPaper` |

## Join keys

- Research facts join engine claims by `:claimId` (literal) equal to the `ClaimRecord`
  claim id served by `Method::Claims`.
- Receipts join by claim id through the claims evidence path; the report never stores a
  receipt of its own.
- Authority verdicts join by class: the report's `sources_used` rows name the class each
  source served, as `SourceUsed` does.

## Recorded corpus fixture (`tests/research_competency/fixtures/recorded_corpus.json`)

```json
{
  "tenant": "research-acceptance",
  "documents": [ { "iri": "...", "title": "...", "channel": "..." } ],
  "claims": [
    { "claim_id": "...", "quote": "...", "span": "...", "channel": "...",
      "source_document": "...", "layer": "...", "status": "...",
      "themes": ["..."], "predictions": [ { "statement": "...", "next_test": "..." } ],
      "conservation_facts": ["..."], "reinterpretations": ["..."],
      "verified_by": ["..."], "receipts": [ { "verdict": "pass", "axioms": ["..."] } ] }
  ],
  "citations": [ { "citing": "...", "cited": "...", "doi": "..." } ]
}
```

The fixture is public repository content: a small slice of a research corpus with two claim
inventories, one passing receipt, one excluded claim with its conservation facts, and one
unreplicated claim with its prediction. It names no local path.
