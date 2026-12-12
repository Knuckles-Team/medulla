# MEDULLA-VIDEO — Repo onboarding video

Owner: medulla. Cross-repo IDs: PIPE-PAGES-R068 (the renderer and the Pages wiring that consume this source).

## Delivery mapping

Component: Repository documentation and onboarding
Part: eg.video — Repository video

## User Scenarios & Testing

### User Story 1 - Repo onboarding video (Priority: P1)

A new contributor opens the repository's Pages site or README and, inside one
minute, learns what medulla is, how it sits under the surrounding ecosystem,
two concrete ways to use it and how to start with it. The reason is onboarding
without reading thirty-six specs first: the video is the shortest truthful path
in, and its words come only from this repository's own documents.

**Acceptance Scenarios**:

1. **Given** the default branch carries `docs/video/script.json` and `docs/video/scene.json`, **When** a version tag deploys GitHub Pages with the video opt-in on, **Then** the site serves the rendered video and its poster under `/video/` and the narration runs between 60 and 120 seconds.

### Edge Cases

- A repository without a committed video source renders nothing: the deploy
  publishes the site unchanged and says so in the run log.
- A defective source (an empty sentence, a broken palette color) fails the
  render with the first defect named, never a half-rendered video.

## Requirements

- **FR-001** (rows `MEDULLA-VIDEO-R001`, `MEDULLA-VIDEO-R001.1`): The repository commits `docs/video/script.json` (one sentence per
  beat) and `docs/video/scene.json` (title and palette) as the single source of
  the narrated video; a bound test validates their shape and the documentation
  privacy suite scans both as public surfaces.
- **FR-002** (row `MEDULLA-VIDEO-R001.2`): The repository's Pages deploy opts into the shared renderer and the
  README links the rendered video on the site.
- **FR-003** (rows `MEDULLA-VIDEO-R001.3`, `MEDULLA-VIDEO-R001.4`): Every sentence declares the scene that
  paints it, and each code scene paints the documented public symbol its narration names.

## Success Criteria

- **SC-001** (row `MEDULLA-VIDEO-R001`): The rendered video is 1920x1080 at 30 fps and its narration lasts
  between 60 and 120 seconds.
- **SC-002** (row `MEDULLA-VIDEO-R001.1`): Every committed sentence holds at most 32 words and the committed
  source holds at most 40 sentences, so one video stays inside one minute and a
  half.
- **SC-003** (row `MEDULLA-VIDEO-R001.4`): A code frame paints a documented public symbol the narration
  names, at most eighteen lines, never constructor boilerplate.

## Assumptions

- The offline voice model and the browser are cached by the Pages renderer,
  which pipelines owns (PIPE-PAGES-R068); this repository owns the words, the
  palette and the opt-in, never the encoder.
- A narration sentence states only what this repository's README, AGENTS.md or
  specs already state; the video adds no claim of its own.
