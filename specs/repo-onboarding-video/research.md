# MEDULLA-VIDEO — Research

## Grounding

- Existing row: none -- this is a new family; the nearest neighbours are the privacy surfaces of `MEDULLA-CONTRACT-R003` (the suite that will scan these two files) and the renderer of `PIPE-PAGES-R068` (pipelines, the only owner of encoding).
- Caller: `.github/workflows/pages.yml:27` (the `uses: Knuckles-Team/pipelines/.github/workflows/pages_pipeline.yml@main` call whose `with:` block gains `repo_video_enabled: true`).

## Assumptions

- A-1: the shared Pages renderer can consume a committed JSON source without engine code. Status: decided D-1. Decision: the renderer is pipelines' (`PIPE-PAGES-R068`), consumed by reference; this repository commits sources only.
- A-2: a narrated video is a new capability no existing medulla family owns. Status: decided D-2. Decision: a new family, because the thirty-six existing families own engine subsystems and none owns the repository's onboarding surface; extending a wire-contract family with documentation words would misplace the behaviour.

## Decisions

- D-1: consume pipelines' renderer by workflow reference instead of vendoring its scripts. Reason: a vendored copy would drift from the skill and the pipeline that own encoding; the rejected alternative was copying the explainer-video scripts into this repository.
- D-2: one new family (`repo-onboarding-video`, id `MEDULLA-VIDEO`) instead of a child row in `public-engine-contract-and-release`. Reason: that family governs the published wire contract, wheel composition and hosted gates; narration words and their opt-in are not part of it, and a rollup child there would cite an owner that refuses the behaviour.

- D-3: The render-side edge cases (no source renders nothing, a defective source names its first defect) stay owned by PIPE-PAGES-R068.1 and R068.3 in pipelines and are verified there; this family asserts only the committed shape and the opt-in. Rejected: duplicating the renderer's refusals as rows here — a second owner of the same refusals would drift.
- D-4: The lower bound of the narration length (60 seconds) is a property of the rendered audio, which depends on the voice, the pauses and the renderer; the source gate in this repository asserts the shape, the sentence ceiling and the grounding only, and the margin (62 seconds measured against a 60 second floor) is accepted as a measurement of the render, to be asserted by the renderer in pipelines when it reports the duration. Rejected: a word-count floor in the bound test, which would encode a speech-rate guess as a requirement and fail for a correct source with longer pauses.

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
- Reviewer: independent review agent (not the author), 2026-12-17
- R-1: the hosted render cost was measured at 30 minutes of wall time and 2.3 GiB peak RSS for a 62-second video on a 24-core host, which makes per-push hosted rendering too heavy for a fleet of this size. Closed by: MEDULLA-VIDEO-R001.2 (opt-in, tag-gated deploy; `.github/workflows/pages.yml` gates the job on `workflow_dispatch` or a `v*` tag, verified at line 25).
- R-2: R001.1 described `script.json` beats without the `source` field, yet `test_the_video_source_shape_is_valid` requires a string `source` on every sentence and the committed file carries one. The row now names it. Closed by: MEDULLA-VIDEO-R001.1
- R-3: R001.1 claimed the test checks "the grounding of every narration sentence". The test only checks that `source` is an existing file and, for a `pip install` sentence, that the command text appears in it; the other eleven sentences are unchecked (for example "Rust-native" and "remembers why every fact is true" rest on a human reading of README.md). The row and test-spec now state the real check. Closed by: MEDULLA-VIDEO-R001.1
- R-4: The failure-mode cell of R001.2 said the README-link test catches a dead link; the test asserts only that the README text contains two URLs. The cell is now `n/a` with the true reason. Closed by: MEDULLA-VIDEO-R001.2
- R-5: `test_the_pages_deploy_opts_into_the_video_render` greps `pages.yml` as text for `repo_video_enabled: true`, so the string inside a comment or a different job would pass. The row's Outcome (the caller passes the input to `pages_pipeline.yml@main`) is not what the test proves, and no row or decision accepts the gap. Closed by: MEDULLA-VIDEO-R001.2
- R-6: SC-001 and the story require 60 to 120 seconds of narration. The source holds 138 words at speed 165, about 50 seconds of speech before pauses; the lane measured 62 seconds, within two seconds of the floor. No row or test checks the lower bound here, and the pipelines renderer enforces only a 600 s ceiling (PIPE-PAGES-R068.2). Closed by: decided D-4
- R-7: The spec's edge cases (missing source renders nothing, a defective source fails with the first defect named) have no row in this family. They are PIPE-PAGES-R068.1 and R068.3 behaviour, and the seam contract records them. Closed by: decided D-3
- R-8: Grounding cited `pages.yml:29` for the `uses:` call; it is at line 27. Corrected. Closed by: MEDULLA-VIDEO-R001.2
