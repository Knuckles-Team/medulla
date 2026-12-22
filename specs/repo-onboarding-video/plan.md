# MEDULLA-VIDEO — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

Keep the narration source (`docs/video/script.json`, `docs/video/scene.json`)
validated and privacy-scanned, and keep dead Pages addresses out of the README.
This repository owns the words and the palette; the Pages deploy renders no
video.

## Technical Context

- **Language/Version**: Python 3.12 (the repository's pinned test interpreter); JSON for the sources.
- **Primary Dependencies**: none added; the bound test uses `json`, `re` and the repository's own privacy scanner.
- **Storage**: the two committed JSON files; no rendered artifact is committed.
- **Testing**: `tests/docs/test_repo_video_doc.py` (static, `no_engine`) plus the existing privacy suite.
- **Target Platform**: the repository's GitHub Pages deploy and the repository's test suite.
- **Project Type**: documentation and onboarding asset inside an existing repository.
- **Performance Goals**: none beyond the suite's; the Pages deploy renders no video.
- **Constraints**: the sentence ceilings of `MEDULLA-VIDEO-R001.1`; no private content in public surfaces.
- **Scale/Scope**: one narration source.

## Constitution Check

- Spec-first: pass -- the family exists before any source is committed; rows bind their tests.
- Public surfaces stay private: pass -- both sources enter `PUBLIC_SURFACES`.
- No second owner of a capability: pass -- the Pages deploy is pipelines' (PIPE-PAGES-R123), cited, not copied; this repository owns no renderer file.
- Generated artifacts are never committed: pass -- the two sources are written by hand.

## Project Structure

- `docs/video/script.json`, `docs/video/scene.json`: the committed sources.
- `tests/docs/test_repo_video_doc.py`: the bound test (new).
- `tests/test_documentation_privacy.py`: two `PUBLIC_SURFACES` entries (edit).
- `README.md`: links to served addresses only (edit).

## Phase 0: Research

The unknowns and their resolutions are in [research.md](research.md).

## Phase 1: Design

- **Owner.** This repository's docs surface; the test module sits beside the other docs tests.
- **Cohesion.** One family, two leaves: the source and the README links; no engine code joins.
- **Dependency direction.** The repository reads pipelines' workflow by reference; pipelines never reads this repository's JSON.
- **Interface depth.** The JSON shape is the whole interface; the test is its contract.
- **Special cases.** The Pages deploy is the same with and without a source.
- **State.** None: the sources are committed bytes.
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

`.github/workflows/pages.yml` → pipelines `pages_pipeline.yml`, with no video
input. The reader-side caller is the README.

## Cross-repo seams

- The Pages deploy: `PIPE-PAGES-R123` provides, `MEDULLA-VIDEO-R001.2` consumes. Contract: [contracts/pages-redirects.md](contracts/pages-redirects.md).
