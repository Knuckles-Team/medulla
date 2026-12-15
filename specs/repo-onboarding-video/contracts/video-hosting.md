# Seam: the narrated video hosting

Provider: pipelines PIPE-PAGES-R071
Consumer: medulla MEDULLA-VIDEO-R001.2

## Wire shape

The consumer commits `docs/video/script.json` (voice, speed, one object per
beat with a non-empty string `text`, an optional string `beat` and the document
the sentence echoes) and `docs/video/scene.json` (title and the five-slot
`#rrggbb` palette). The provider renders both fully offline with the
explainer-video production skill — narration, captions, the variety gate and
the length bounds are the skill's render gates — and publishes four assets of
the consumer's dedicated immutable `video-<version>` release: `final.mp4`
(1920x1080, 30 fps, H.264 with AAC), `poster.png`, `audit.jpg` and
`digest.json`. The README links the video and its poster by release asset URL.
The Pages deploy carries zero video bytes. The scene content digest — the
SHA-256 of the canonical JSON of the two scene sources, hashed in name order —
records when the video re-renders.

## Refusal codes

VIDEO_SOURCE_MISSING, DIGEST_FILE_MISSING, SCENE_DIGEST_STALE — the digest
check refuses before any upload; the render refuses without the skill's audit
record (the variety, leak, caption and claim gates).

## Authoritative types

The hosting rule and the digest reference implementation: pipelines
`PIPE-PAGES-R071`, `reference/video-hosting.md` and `scripts/video_digest.py`
(`compute_digest`, `check`). The scene sources and their record:
`docs/video/script.json`, `docs/video/scene.json` and `docs/video/digest.json`
in this repository.

## Test vectors

`tests/docs/test_repo_video_doc.py::test_the_scene_content_digest_matches_the_sources`
holds the digest vector; `::test_the_readme_links_the_video_by_release_asset_url`
holds the embed vector.
