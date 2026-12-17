# MEDULLA-VIDEO — Repo onboarding video

Owner: medulla. Cross-repo IDs: PIPE-PAGES-R071 (the video hosting rule that publishes this source as release assets).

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

1. **Given** the default branch carries `docs/video/script.json`, `docs/video/scene.json` and `docs/video/digest.json`, **When** the video release `video-0.1.0` is cut from the gated offline render, **Then** the release serves the video, its poster and the audit record at stable URLs, the README links them by release asset URL, the Pages deploy carries zero video bytes, and the narration runs between 60 and 120 seconds.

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
- **FR-002** (row `MEDULLA-VIDEO-R001.2`): The video publishes as a release asset of the dedicated immutable
  `video-<version>` release and the README links it by release asset URL; the scene content digest records the
  re-render rule and the Pages deploy carries zero video bytes.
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

- The offline render runs through the explainer-video production skill and the
  hosting rule pipelines owns (PIPE-PAGES-R071); this repository owns the words, the
  palette and the digest record, never the encoder.
- A narration sentence states only what this repository's README, AGENTS.md or
  specs already state; the video adds no claim of its own.
