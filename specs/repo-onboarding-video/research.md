# MEDULLA-VIDEO — Research

## Grounding

- Existing row: none -- this is a new family; the nearest neighbours are the privacy surfaces of `MEDULLA-CONTRACT-R003` (the suite that scans these files) and the hosting rule of `PIPE-PAGES-R071` (pipelines, the only owner of the render and the hosting).
- Caller: PIPE-PAGES-R071 (`reference/video-hosting.md` in pipelines), the video release procedure this family's hosting row consumes; the README embed and the digest record are this repository's side.

## Assumptions

- A-1: the video renders fully offline without engine code. Status: decided D-1. Decision: the render is the explainer-video production skill's (offline, deterministic, gated), consumed by reference; this repository commits sources and the digest record only.
- A-2: a narrated video is a new capability no existing medulla family owns. Status: decided D-2. Decision: a new family, because the thirty-six existing families own engine subsystems and none owns the repository's onboarding surface; extending a wire-contract family with documentation words would misplace the behaviour.

## Decisions

- D-1: consume the explainer-video production skill and pipelines' hosting rule by reference instead of vendoring the render. Reason: a vendored copy would drift from the skill and the pipeline that own encoding and hosting; the rejected alternative was copying the explainer-video scripts into this repository.
- D-2: one new family (`repo-onboarding-video`, id `MEDULLA-VIDEO`) instead of a child row in `public-engine-contract-and-release`. Reason: that family governs the published wire contract, wheel composition and hosted gates; narration words and their opt-in are not part of it, and a rollup child there would cite an owner that refuses the behaviour.

## Gap sweep

- crud: n/a: the sources are static documents; the suite only reads them.
- consumers: `MEDULLA-VIDEO-R001.2` is the caller side of the hosting seam; the provider hosting rule and the digest reference implementation are owned in pipelines (see `contracts/video-hosting.md`).
- config: n/a: no configuration surface; the JSON shape is documented in spec.md.
- docs: `MEDULLA-VIDEO-R001.1` covers the sources themselves; the README link is `MEDULLA-VIDEO-R001.2`.
- observability: n/a: the render log is the pipelines job's; this repository adds no metric.
- security-privacy: `MEDULLA-VIDEO-R001.1` puts both sources in `PUBLIC_SURFACES`; the privacy suite refuses private content.
- performance: `MEDULLA-VIDEO-R001.1` bounds the narration (SC-002); the renderer's ceiling is owned in pipelines.
- deploy: `MEDULLA-VIDEO-R001.2` is the deploy seam; a missing source renders nothing (pipelines' contract).
- non-goals: n/a: no encoder, voice model or cache in this repository; no rendered artifact committed.

## Contradictions

- same-repo: none found -- no existing row claims the repository's onboarding video or its JSON sources.
- cross-repo-index: none found -- `pipelines-hook spec` reports no other family claiming `docs/video`.
- constitution: none found -- the family inherits the organization constitution through the repository's `.specify/memory/constitution.md`.
- ecosystem-boundaries: none found -- encoding and Pages wiring are routed to pipelines per the routing standard; words and opt-in stay here.

## Alternatives

- Extend `public-engine-contract-and-release` with a documentation child row. Rejected: that family's owner boundary is the published contract and release composition; narration words and a Pages opt-in are outside it, and the row would cite an owner that refuses the behaviour.
- Commit the rendered MP4 as a repository artifact. Rejected: rendered video is a generated artifact; it rides the Pages deploy (and, at fleet scale, the release assets proposed in the lane report), never Git.

## Review

- Author: opencode lane video-pilot (Qwen4, opencode), 2026-12-11.
- Reviewer: none available -- the lane forbids subagents and parallel sessions, so no second reviewer ran `spec-red-team`; the readiness gate is advisory until 2026-12-15 and this gap is recorded here for the next human or agent review.
- R-1: the hosted render cost was measured at 30 minutes of wall time and 2.3 GiB peak RSS for a 62-second video on a 24-core host, which makes per-push hosted rendering too heavy for a fleet of this size. Closed by: MEDULLA-VIDEO-R001.2 (opt-in, tag-gated deploy) and the release-asset alternative argued in the lane report for the orchestrator's decision.

## Adoption of the release-asset hosting (PIPE-PAGES-R071)

- D-4: The repository adopts the release-asset hosting path and drops the Pages video opt-in. Reason: the Pages artifact path (PIPE-PAGES-R068.3) re-uploads the whole artifact on every deploy, so the video weight rides every deploy forever; the release-asset path costs nothing per deploy. The scene content digest records the re-render rule: a video re-renders only when the committed scenes change. Status: decided, piloted end to end in this repository and flagged for owner review before fleet adoption. R-1's release-asset alternative is now the adopted path.
