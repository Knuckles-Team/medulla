# MEDULLA-VIDEO — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

- [ ] T001 [P] [US1] MEDULLA-VIDEO-R001.1 Commit the narration source: docs/video/script.json and docs/video/scene.json, grounded in the repository's own documents.
- [ ] T002 [US1] MEDULLA-VIDEO-R001.1 Bind the docs test tests/docs/test_repo_video_doc.py and add both sources to the privacy suite's PUBLIC_SURFACES.
- [ ] T003 [US1] MEDULLA-VIDEO-R001.2 Publish the video as a release asset of the dedicated immutable `video-<version>` release, record the scene content digest in docs/video/digest.json, link the video from README.md by release asset URL and drop the Pages video opt-in.
- [ ] T004 [US1] MEDULLA-VIDEO-R001.3 Declare the scene per sentence in docs/video/script.json and bind the scene test in tests/docs/test_repo_video_doc.py.
- [ ] T005 [US1] MEDULLA-VIDEO-R001.4 Name the documented symbol in the code scene, rewrite the evidence sentence onto Evidence and its check, and bind the symbol test in tests/docs/test_repo_video_doc.py.
