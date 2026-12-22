# MEDULLA-VIDEO — Narration source and README links

Owner: medulla. Cross-repo IDs: PIPE-PAGES-R123 (the Pages deploy, which publishes redirects only).

## Delivery mapping

Component: Repository documentation and onboarding
Part: eg.video — Repository video

## User Scenarios & Testing

### User Story 1 - Narration source and README links (Priority: P1)

A new contributor opens the README and follows a link. Each link into the
repository's Pages site leads to a page. A maintainer who edits the narration
source learns at once when a sentence loses its document. The reason is trust:
a dead link or an ungrounded sentence is the first thing a newcomer meets.

**Acceptance Scenarios**:

1. **Given** the README links an address of the Pages site, **When** the documentation page behind it is removed, **Then** the bound test fails and names the address.
2. **Given** a narration sentence names a document, **When** the document is removed, **Then** the bound test fails and names the document.

### Edge Cases

- The Pages deploy publishes the same redirects with and without a committed
  narration source.
- The README names no video file, because no deploy publishes one.

## Requirements

- **FR-001** (rows `MEDULLA-VIDEO-R001`, `MEDULLA-VIDEO-R001.1`): The repository commits `docs/video/script.json` (one sentence per
  beat) and `docs/video/scene.json` (title and palette) as the single narration
  source; a bound test validates their shape and the documentation privacy
  suite scans both as public surfaces.
- **FR-002** (row `MEDULLA-VIDEO-R001.2`): The README links no video and no address the Pages site does not
  serve, and the Pages deploy carries no video input.

## Success Criteria

- **SC-001** (rows `MEDULLA-VIDEO-R001`, `MEDULLA-VIDEO-R001.2`): No link from the README into the repository's Pages
  site is dead.
- **SC-002** (row `MEDULLA-VIDEO-R001.1`): Every committed sentence holds at most 32 words and the committed
  source holds at most 40 sentences.

## Assumptions

- This repository owns the words and the palette, never an encoder or a voice
  model.
- A narration sentence states only what this repository's README, AGENTS.md or
  specs already state; it adds no claim of its own.
