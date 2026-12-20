"""MEDULLA-CONTRACT-R083.5: the nextest build is archived once per tree SHA.

The bound test checks the archive path builder and the reuse rule over a temp
directory: one archive per tree SHA under the gitignored ``.validate/``
directory, a missing or stale archive is not reusable (the run rebuilds it),
and a present archive is reused by reruns and shards instead of rebuilding.
"""

from __future__ import annotations

import pytest
import validate

pytestmark = pytest.mark.no_engine


@pytest.mark.spec("MEDULLA-CONTRACT-R083.5")
def test_the_archive_is_created_once_per_sha_and_reused_by_rerun_and_shard(tmp_path):
    sha = "abc123def456"
    relative = validate.archive_path_for_sha(sha)
    assert relative == f".validate/nextest-{sha}.tar.zst"
    # The path is deterministic and lives under the gitignored store dir.
    assert relative == validate.archive_path_for_sha(sha)
    assert relative.startswith(".validate/")
    # A SHA with characters the filesystem dislikes is sanitized, not refused.
    sanitized = validate.archive_path_for_sha("feat/weird sha^1")
    assert sanitized.startswith(".validate/nextest-")
    assert sanitized.endswith(".tar.zst")
    assert "/" not in sanitized[len(".validate/") :]

    # A missing archive is not reusable: the full run rebuilds it once.
    assert not validate.archive_is_reusable(tmp_path, sha)
    archive = tmp_path / relative
    archive.parent.mkdir(parents=True)
    archive.write_bytes(b"archived test build")

    # The archive of this SHA is reusable by every rerun and shard; another
    # tree SHA's archive is not (a changed tree archives again).
    assert validate.archive_is_reusable(tmp_path, sha)
    assert not validate.archive_is_reusable(tmp_path, "other-sha")

    # An empty file is not an archive: it triggers the rebuild, never a run
    # against nothing.
    archive.write_bytes(b"")
    assert not validate.archive_is_reusable(tmp_path, sha)
