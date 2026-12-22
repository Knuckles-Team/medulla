# MEDULLA-VIDEO — Test specification

Governing spec: [spec.md](spec.md).

## Row test entries

- `MEDULLA-VIDEO-R001.1`: `tests/docs/test_repo_video_doc.py::test_the_video_source_shape_is_valid`, `::test_the_video_source_stays_inside_the_sentence_ceiling`, `::test_the_video_source_names_its_grounding`, `::test_the_video_source_is_a_privacy_surface`. The committed source validates against its shape, stays inside the sentence ceiling, names an existing document for each sentence and checks the one `pip install` command against it, and appears in the privacy suite's public surfaces.
- `MEDULLA-VIDEO-R001.2`: `tests/docs/test_repo_video_doc.py::test_the_pages_deploy_carries_no_video_input`, `::test_the_readme_links_no_video_and_only_served_addresses`. The Pages caller passes no video input, the README names no video file, and each Pages address in the README is a page of `docs/` or one of the fixed addresses.

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-VIDEO-R001.1` | `MEDULLA-VIDEO-R001.1` (an empty sentence or a broken palette color refuses by index or slot, caught by `::test_the_video_source_shape_is_valid`) | n/a: the source is committed JSON; the bound test reads no external service | n/a: one test process reads two files | n/a: validation is whole-file; nothing is written half-way | n/a: rerunning revalidates from the committed bytes | `MEDULLA-VIDEO-R001.1` (40 sentences and 32 words per sentence, bounded by `::test_the_video_source_stays_inside_the_sentence_ceiling`) | n/a: the files hold no credential and the privacy suite refuses private content | n/a: editing the source is an ordinary docs commit |
| `MEDULLA-VIDEO-R001.2` | `MEDULLA-VIDEO-R001.2` (a README link to an address the site does not serve fails `::test_the_readme_links_no_video_and_only_served_addresses`, which names the address) | n/a: the test derives the served addresses from the tree and calls no network | n/a: one deploy runs per tag under the Pages concurrency group | n/a: the deploy renders nothing | n/a: a re-dispatched deploy writes the same redirects | n/a: no render runs | n/a: the row grants no access | n/a: rollback is a revert of the README text |
