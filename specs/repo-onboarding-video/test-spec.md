# MEDULLA-VIDEO — Test specification

Governing spec: [spec.md](spec.md).

## Row test entries

- `MEDULLA-VIDEO-R001.1`: `tests/docs/test_repo_video_doc.py::test_the_video_source_shape_is_valid`, `::test_the_video_source_stays_inside_the_sentence_ceiling`, `::test_the_video_source_names_its_grounding`, `::test_the_video_source_is_a_privacy_surface`. The committed source validates against its shape, stays inside the sentence ceiling, names the document each sentence echoes, and appears in the privacy suite's public surfaces.
- `MEDULLA-VIDEO-R001.2`: `tests/docs/test_repo_video_doc.py::test_the_pages_deploy_opts_into_the_video_render`, `::test_the_readme_links_the_rendered_video`. The Pages caller passes the opt-in and the README links the rendered video on the site.
- `MEDULLA-VIDEO-R001.3`: `tests/docs/test_repo_video_doc.py::test_every_sentence_declares_its_scene`. Every sentence declares a grounded scene and the script paints at least six distinct kinds.

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-VIDEO-R001.1` | `MEDULLA-VIDEO-R001.1` (an empty sentence or a broken palette color refuses by index or slot, caught by `::test_the_video_source_shape_is_valid`) | n/a: the source is committed JSON; the bound test reads no external service | n/a: one test process reads two files | n/a: validation is whole-file; nothing is written half-way | n/a: rerunning revalidates from the committed bytes | `MEDULLA-VIDEO-R001.1` (40 sentences and 32 words per sentence, bounded by `::test_the_video_source_stays_inside_the_sentence_ceiling`) | n/a: the files hold no credential and the privacy suite refuses private content | n/a: editing the source is an ordinary docs commit |
| `MEDULLA-VIDEO-R001.2` | `MEDULLA-VIDEO-R001.2` (the caller without the opt-in line fails `::test_the_pages_deploy_opts_into_the_video_render`) | `MEDULLA-VIDEO-R001.2` (the link without the render is a dead link `::test_the_readme_links_the_rendered_video` catches) | n/a: one deploy runs per tag under the Pages concurrency group | n/a: a failed render fails the deploy loudly; the site keeps the previous revision | n/a: a re-dispatched deploy re-renders from the cached model | n/a: the renderer's own 600 s narration ceiling bounds a runaway source (owned in pipelines) | n/a: the deploy job's Pages scope gates the render step | n/a: rollback is a revert of the input line and the README link |
| `MEDULLA-VIDEO-R001.3` | `MEDULLA-VIDEO-R001.3` (a missing scene, an unknown kind or an empty ref refuses by sentence index, caught by `::test_every_sentence_declares_its_scene`) | n/a: the bound test reads the committed source and repository files only | n/a: one test process reads the source | n/a: validation is whole-file; nothing is written half-way | n/a: rerunning revalidates from the committed bytes | n/a: the script stays inside the R001.1 sentence ceiling | n/a: the source holds no credential | n/a: editing the source is an ordinary docs commit |
