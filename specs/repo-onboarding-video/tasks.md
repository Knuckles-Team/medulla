# MEDULLA-VIDEO — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

- [x] T001 [P] [US1] MEDULLA-VIDEO-R001.1 Commit the narration source: docs/video/script.json and docs/video/scene.json, grounded in the repository's own documents.
- [x] T002 [US1] MEDULLA-VIDEO-R001.1 Bind the docs test tests/docs/test_repo_video_doc.py and add both sources to the privacy suite's PUBLIC_SURFACES.
- [ ] T003 [US1] MEDULLA-VIDEO-R001.2 Publish the video as a release asset of the dedicated immutable `video-<version>` release, record the scene content digest in docs/video/digest.json, link the video from README.md by release asset URL and drop the Pages video opt-in.
- [x] T004 [US1] MEDULLA-VIDEO-R001.3 Declare the scene per sentence in docs/video/script.json and bind the scene test in tests/docs/test_repo_video_doc.py.
- [ ] T005 [US1] MEDULLA-VIDEO-R001.4 RETIRED: the explainer-video skill refuses code scenes; the video is conceptual.
- [x] T006 [US1] MEDULLA-VIDEO-R001.5 Make the committed narration complete, closed and ramped — every set fully named, every diagram act closed with its plain summary, every term ramped at first use — and bind the docs test.
