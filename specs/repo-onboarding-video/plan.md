# MEDULLA-VIDEO — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

Commit the narrated video source (`docs/video/script.json`, `docs/video/scene.json`),
bind a docs test that validates it and keeps it privacy-scanned, and opt the Pages
deploy into the shared pipelines renderer. This repository owns the words, the
palette and the opt-in; the encoder, the voice model and the cache live in
pipelines (PIPE-PAGES-R068).

## Technical Context

- **Language/Version**: Python 3.12 (the repository's pinned test interpreter); JSON for the sources.
- **Primary Dependencies**: none added; the bound test uses `json`, `re` and the repository's own privacy scanner.
- **Storage**: the two committed JSON files; rendered artifacts are never committed.
- **Testing**: `tests/docs/test_repo_video_doc.py` (static, `no_engine`) plus the existing privacy suite.
- **Target Platform**: the repository's GitHub Pages deploy and the repository's test suite.
- **Project Type**: documentation and onboarding asset inside an existing repository.
- **Performance Goals**: none beyond the suite's; the render cost is pipelines' concern.
- **Constraints**: narration stays inside 60-120 s and the sentence ceilings of `MEDULLA-VIDEO-R001.1`; no private content in public surfaces.
- **Scale/Scope**: one video per repository release line.

## Constitution Check

- Spec-first: pass -- the family exists before any source is committed; rows bind their tests.
- Public surfaces stay private: pass -- both sources enter `PUBLIC_SURFACES`.
- No second owner of a capability: pass -- the renderer is pipelines' (PIPE-PAGES-R068), cited, not copied.
- Generated artifacts are never committed: pass -- MP4, poster and audit stay in the run or the lane.

## Project Structure

- `docs/video/script.json`, `docs/video/scene.json`: the committed sources.
- `tests/docs/test_repo_video_doc.py`: the bound test (new).
- `tests/test_documentation_privacy.py`: two `PUBLIC_SURFACES` entries (edit).
- `.github/workflows/pages.yml`: the opt-in input (edit).
- `README.md`: the link to the rendered video (edit).

## Phase 0: Research

The unknowns and their resolutions are in [research.md](research.md).

## Phase 1: Design

- **Owner.** This repository's docs surface; the test module sits beside the other docs tests.
- **Cohesion.** One family, two leaves: the source and its wiring; no engine code joins.
- **Dependency direction.** The repository reads pipelines' workflow by reference; pipelines never reads this repository's JSON except through its renderer.
- **Interface depth.** The JSON shape is the whole interface; the test is its contract.
- **Special cases.** A missing source must render nothing (pipelines' contract); a defective source must refuse with the first defect named.
- **State.** None: the sources are committed bytes; renders are derived.
- **Environment.** Tests run without the native engine (`no_engine` marker).

## Phase 2: Task approach

Tasks follow the rows, producer first.

## Complexity Tracking

none

## Build contract

- `uvx pre-commit run --config .config/pre-commit.yaml --all-files`
- `uv run pytest tests/docs/test_repo_video_doc.py tests/test_documentation_privacy.py -q`
- The hosted python-suite job runs the privacy scanner over `PUBLIC_SURFACES`.

## Production caller chain

`.github/workflows/pages.yml` (the `repo_video_enabled: true` input) → pipelines
`pages_pipeline.yml` step "Render repository video" →
`scripts/render_repo_video.py` → the site's `/video/` artifacts. The reader-side
caller is the README link.

## Cross-repo seams

- MEDULLA-VIDEO-R001.2 (this repository) with PIPE-PAGES-R068.3 (pipelines): the committed `docs/video/script.json` and `docs/video/scene.json` are the consumer side of the seam; the renderer and the Pages wiring contract are the provider side. The seam document `contracts/pages-video-render.md` fixes the wire shape and the refusal codes.
