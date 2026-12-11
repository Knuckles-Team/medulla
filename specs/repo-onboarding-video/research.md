# MEDULLA-VIDEO — Research

## Grounding

- Existing row: none -- this is a new family; the nearest neighbours are the privacy surfaces of `MEDULLA-CONTRACT-R003` (the suite that will scan these two files) and the renderer of `PIPE-PAGES-R068` (pipelines, the only owner of encoding).
- Caller: `.github/workflows/pages.yml:29` (the `uses: Knuckles-Team/pipelines/.github/workflows/pages_pipeline.yml@main` call whose `with:` block gains `repo_video_enabled: true`).

## Assumptions

- A-1: the shared Pages renderer can consume a committed JSON source without engine code. Status: decided D-1. Decision: the renderer is pipelines' (`PIPE-PAGES-R068`), consumed by reference; this repository commits sources only.
- A-2: a narrated video is a new capability no existing medulla family owns. Status: decided D-2. Decision: a new family, because the thirty-six existing families own engine subsystems and none owns the repository's onboarding surface; extending a wire-contract family with documentation words would misplace the behaviour.

## Decisions

- D-1: consume pipelines' renderer by workflow reference instead of vendoring its scripts. Reason: a vendored copy would drift from the skill and the pipeline that own encoding; the rejected alternative was copying the explainer-video scripts into this repository.
- D-2: one new family (`repo-onboarding-video`, id `MEDULLA-VIDEO`) instead of a child row in `public-engine-contract-and-release`. Reason: that family governs the published wire contract, wheel composition and hosted gates; narration words and their opt-in are not part of it, and a rollup child there would cite an owner that refuses the behaviour.

## Gap sweep

- crud: n/a: the sources are static documents; the suite only reads them.
- consumers: `MEDULLA-VIDEO-R001.2` is the caller side of the render seam; the provider renderer is owned in pipelines (see `contracts/pages-video-render.md`).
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
