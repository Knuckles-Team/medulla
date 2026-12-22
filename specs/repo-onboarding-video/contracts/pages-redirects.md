# Seam: the Pages deploy carries no video input

Provider: pipelines PIPE-PAGES-R123
Consumer: medulla MEDULLA-VIDEO-R001.2

## Wire shape

`.github/workflows/pages.yml` calls `pages_pipeline.yml` with `content_source: docs` and no video input. The provider writes one redirect for each old address and a 404 page that forwards to the hub page. The served addresses are the pages of `docs/`, the site root, `spec-delivery/` and `architecture/`; the README links no other address of the site. The provider renders no video and does not read `docs/video/script.json` or `docs/video/scene.json`.

## Refusal codes

The provider stops the build with `REPOSITORY_NOT_LISTED` for a repository outside the front site registry and with `REGISTRY_UNREACHABLE` when it cannot read the registry. The consumer adds none.

## Authoritative types

The workflow inputs are the provider's (`pages_pipeline.yml`). The shape of the two video source files is this repository's own (`MEDULLA-VIDEO-R001.1`).

## Test vectors

`tests/docs/test_repo_video_doc.py::test_the_pages_deploy_carries_no_video_input` reads the committed workflow. `tests/docs/test_repo_video_doc.py::test_the_readme_links_no_video_and_only_served_addresses` compares the README with the served addresses.
