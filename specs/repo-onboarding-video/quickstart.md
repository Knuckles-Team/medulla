# MEDULLA-VIDEO — Quickstart

Governing spec: [spec.md](spec.md).

## Check the README links and the narration source

Run `uv run pytest tests/docs/test_repo_video_doc.py tests/test_documentation_privacy.py -q` from the repository root. No engine build is needed.

1. Expect every test to pass.
2. Add a link to `https://knuckles-team.github.io/medulla/no-such-page/` to the README and run the command again. `test_the_readme_links_no_video_and_only_served_addresses` (`MEDULLA-VIDEO-R001.2`) fails and names `no-such-page/`.
3. Point the `source` of one sentence in `docs/video/script.json` at a file that does not exist and run it again. `test_the_video_source_names_its_grounding` (`MEDULLA-VIDEO-R001.1`) fails and names the file.
4. Revert both edits.
