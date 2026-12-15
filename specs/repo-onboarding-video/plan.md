# MEDULLA-VIDEO — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

Commit the narrated video source (`docs/video/script.json`, `docs/video/scene.json`)
and its scene content digest (`docs/video/digest.json`), bind a docs test that
validates them and keeps them privacy-scanned, and publish the video as a release
asset of the repository's dedicated immutable `video-<version>` release. This
repository owns the words, the palette and the digest record; the render, the
voice model and the hosting rule live in pipelines (PIPE-PAGES-R071).

## Technical Context

- **Language/Version**: Python 3.12 (the repository's pinned test interpreter); JSON for the sources.
- **Primary Dependencies**: none added; the bound test uses `json`, `hashlib`, `re` and the repository's own privacy scanner.
- **Storage**: the three committed JSON files; rendered artifacts are never committed and never ride a Pages deploy.
- **Testing**: `tests/docs/test_repo_video_doc.py` (static, `no_engine`) plus the existing privacy suite.
- **Target Platform**: the repository's release assets and the repository's test suite.
- **Project Type**: documentation and onboarding asset inside an existing repository.
- **Performance Goals**: none beyond the suite's; the render cost is the production skill's concern.
- **Constraints**: narration stays inside 60-120 s and the sentence ceilings the success criteria of the spec name; no private content in public surfaces.
- **Scale/Scope**: one video per repository release line.

## Constitution Check

- Spec-first: pass -- the family exists before any source is committed; rows bind their tests.
- Public surfaces stay private: pass -- all three sources enter `PUBLIC_SURFACES`.
- No second owner of a capability: pass -- the render and the hosting rule are pipelines' (PIPE-PAGES-R071), cited, not copied.
- Generated artifacts are never committed: pass -- MP4, poster and audit ride the release, never Git and never the Pages artifact.

## Project Structure

- `docs/video/script.json`, `docs/video/scene.json`: the committed sources.
- `docs/video/digest.json`: the scene content digest record.
- `tests/docs/test_repo_video_doc.py`: the bound test (new).
- `tests/test_documentation_privacy.py`: three `PUBLIC_SURFACES` entries (edit).
- `.github/workflows/pages.yml`: no video render input (the Pages deploy carries zero video bytes).
- `README.md`: the links to the release assets (edit).

## Phase 0: Research

The unknowns and their resolutions are in [research.md](research.md).

## Phase 1: Design

- **Owner.** This repository's docs surface; the test module sits beside the other docs tests.
- **Cohesion.** One family, two leaves: the source and its hosting; no engine code joins.
- **Dependency direction.** The repository reads pipelines' hosting rule by reference; pipelines never reads this repository's JSON except through the digest check and the render.
- **Interface depth.** The JSON shape is the whole interface; the test is its contract.
- **Special cases.** A stale digest record refuses the release cut before any upload; a defective source refuses the render with the first defect named.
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

The video release procedure (pipelines `reference/video-hosting.md`) → the scene
content digest check → the release cut with its four assets → the README embed
by release asset URL. The Pages deploy is not in the chain: it carries zero
video bytes.

## Cross-repo seams

- MEDULLA-VIDEO-R001.2 (this repository) with PIPE-PAGES-R071 (pipelines): the committed `docs/video/script.json`, `docs/video/scene.json` and `docs/video/digest.json` are the consumer side of the seam; the hosting rule, the render and the digest reference implementation are the provider side. The seam document `contracts/video-hosting.md` fixes the wire shape and the refusal codes.
