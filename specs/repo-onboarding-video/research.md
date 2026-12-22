# MEDULLA-VIDEO — Research

## Grounding

- Existing row: none -- this is a new family; the nearest neighbours are the privacy surfaces of `MEDULLA-CONTRACT-R003` (the suite that will scan these two files) and the Pages deploy of `PIPE-PAGES-R123` (pipelines).
- Caller: `.github/workflows/pages.yml:27` (the `uses: Knuckles-Team/pipelines/.github/workflows/pages_pipeline.yml@main` call, which passes `content_source` only).

## Assumptions

- A-1: a renderer outside this repository can consume a committed JSON source without engine code. Status: decided D-1. Decision: this repository commits sources only and owns no renderer; the Pages deploy (`PIPE-PAGES-R123`) renders no video.
- A-2: a narrated video is a new capability no existing medulla family owns. Status: decided D-2. Decision: a new family, because the thirty-six existing families own engine subsystems and none owns the repository's onboarding surface; extending a wire-contract family with documentation words would misplace the behaviour.

## Decisions

- D-1: hold no renderer; whoever renders the source uses the shared explainer-video skill. Reason: a vendored copy would drift from the skill that owns encoding; the rejected alternative was copying the explainer-video scripts into this repository.
- D-2: one new family (`repo-onboarding-video`, id `MEDULLA-VIDEO`) instead of a child row in `public-engine-contract-and-release`. Reason: that family governs the published wire contract, wheel composition and hosted gates; narration words and README links are not part of it, and a rollup child there would cite an owner that refuses the behaviour.
- D-3: the test derives the served addresses from `docs/` instead of asking the live site. Reason: a test that needs the network fails for reasons outside the change; the rule of the provider (one redirect for each Markdown page) is fixed in the contract. Rejected: a list of allowed addresses, which a person must keep in step.

## Gap sweep

- crud: n/a: the sources are static documents; the suite only reads them.
- consumers: `MEDULLA-VIDEO-R001.2` is the caller side of the Pages deploy (see `contracts/pages-redirects.md`).
- config: n/a: no configuration surface; the JSON shape is documented in spec.md.
- docs: `MEDULLA-VIDEO-R001.1` covers the sources themselves; the README links are `MEDULLA-VIDEO-R001.2`.
- observability: n/a: static files; this repository adds no metric.
- security-privacy: `MEDULLA-VIDEO-R001.1` puts both sources in `PUBLIC_SURFACES`; the privacy suite refuses private content.
- performance: `MEDULLA-VIDEO-R001.1` bounds the narration (SC-002).
- deploy: `MEDULLA-VIDEO-R001.2` is the deploy seam; the deploy renders no video, with or without a source.
- non-goals: n/a: no encoder, voice model or cache in this repository; no rendered artifact committed.

## Contradictions

- same-repo: none found -- no existing row claims the narration source or the README links.
- cross-repo-index: none found -- `pipelines-hook spec` reports no other family claiming `docs/video`.
- constitution: none found -- the family inherits the organization constitution through the repository's `.specify/memory/constitution.md`.
- ecosystem-boundaries: none found -- the Pages deploy belongs to pipelines per the routing standard; the words and the README stay here.

## Alternatives

- Extend `public-engine-contract-and-release` with a documentation child row. Rejected: that family's owner boundary is the published contract and release composition; narration words and README links are outside it, and the row would cite an owner that refuses the behaviour.

## Review

- Author: opencode lane video-pilot (Qwen4, opencode), 2026-12-11.
- Reviewer: independent review agent (not the author), 2026-12-17
- R-2: R001.1 described `script.json` beats without the `source` field, yet `test_the_video_source_shape_is_valid` requires a string `source` on every sentence and the committed file carries one. The row now names it. Closed by: MEDULLA-VIDEO-R001.1
- R-3: R001.1 claimed the test checks "the grounding of every narration sentence". The test only checks that `source` is an existing file and, for a `pip install` sentence, that the command text appears in it; the other eleven sentences are unchecked (for example "Rust-native" and "remembers why every fact is true" rest on a human reading of README.md). The row and test-spec now state the real check. Closed by: MEDULLA-VIDEO-R001.1
- R-8: Grounding cited `pages.yml:29` for the `uses:` call; it is at line 27. Corrected. Closed by: MEDULLA-VIDEO-R001.2
- Author of the README link rule and the reduced scope: the spec writer, 2026-12-21. An independent review of this change is open.
