"""A directory of an earlier store format is refused, and the earlier release keeps it.

Spec rows: MEDULLA-DURABLE-KERNEL-R070.2, MEDULLA-DURABLE-KERNEL-R070.10. The last
release of the earlier store format writes a store in place, the way arbora does. This
build refuses a start and the store commands by the name of the format, reads no
record for it and changes no file. The earlier release then opens the directory again.
The same holds when that release was killed, when one of its stores lies among those
of this build, and when only the security state of it is left.

`MEDULLA_PREVIOUS_PATCH_BINARY` names the engine of that release, the
`medulla/_bin/medulla-server` that `scripts/fetch_last_release.py <dir>` prepares.
"""

import shutil

import pytest
from _earlier_store import EARLIER_FORMAT, TOO_OLD, answered, assert_refused, contents
from test_upgrade_store_listing import (
    PREVIOUS_PATCH_ENV,
    _binary,
    _by_release,
    _env,
    _lists_both,
    _previous_patch,
    _Store,
    _written,
)

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its engines on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R070.2"),
]

earlier = pytest.mark.skipif(
    not _previous_patch(),
    reason=f"set {PREVIOUS_PATCH_ENV} to an engine of the earlier format",
)


@earlier
@pytest.mark.parametrize("killed", [False, True], ids=["closed", "killed"])
def test_a_store_of_the_earlier_format_is_refused_and_stays_as_it_was(killed, tmp_path):
    binary, before = _binary(), _previous_patch()
    store = _Store(tmp_path)
    store.run(
        before, lambda: _by_release(before, "_written", store.socket), hard=killed
    )
    assert_refused(
        binary, store.persist, store.start(binary), _env(store.state), store.state
    )
    # The release that wrote it opens it again and reads its graphs.
    store.run(before, lambda: _by_release(before, "_lists_both", store.socket))


@earlier
def test_one_earlier_store_among_the_stores_of_this_build_refuses_the_start(tmp_path):
    binary, before = _binary(), _previous_patch()
    (tmp_path / "earlier").mkdir()
    (tmp_path / "current").mkdir()
    source, store = _Store(tmp_path / "earlier"), _Store(tmp_path / "current")
    source.run(before, lambda: _by_release(before, "_written", source.socket))
    store.run(binary, lambda: _written(store.socket))
    unmixed = contents(store.persist)
    for name in ("s3-index/kv.redb", "sql-catalog/earlier.redb", "blob.redb"):
        placed = store.persist / name
        kept = placed.with_suffix(".kept")
        folder = placed.parent
        made = not folder.exists()
        folder.mkdir(exist_ok=True)
        if placed.exists():
            placed.rename(kept)
        shutil.copyfile(source.persist / "rbac.redb", placed)
        mixed = contents(store.persist, store.state)
        code, output = answered(store.start(binary), _env(store.state))
        assert code == 1, output
        assert TOO_OLD in output and EARLIER_FORMAT in output, output
        assert f"Stores: {name}\n" in output + "\n", output
        assert contents(store.persist, store.state) == mixed, name
        placed.unlink()
        if kept.exists():
            kept.rename(placed)
        if made:
            folder.rmdir()
    assert contents(store.persist) == unmixed
    store.run(binary, lambda: _lists_both(store.socket))


@earlier
def test_the_security_state_of_the_earlier_format_is_refused_too(tmp_path):
    binary, before = _binary(), _previous_patch()
    store = _Store(tmp_path)
    store.run(before, lambda: _by_release(before, "_written", store.socket))
    kept = store.persist.rename(tmp_path / "kept")
    store.persist.mkdir()
    state = contents(store.state)
    code, output = answered(store.start(binary), _env(store.state))
    assert code != 0, output
    assert TOO_OLD in output and EARLIER_FORMAT in output, output
    assert contents(store.state) == state
    shutil.rmtree(store.persist)
    kept.rename(store.persist)
    store.run(before, lambda: _by_release(before, "_lists_both", store.socket))


@earlier
def test_a_backup_of_the_earlier_format_is_refused_and_restores_nothing(tmp_path):
    binary, before = _binary(), _previous_patch()
    store = _Store(tmp_path)
    bundles = tmp_path / "bundles"
    bundles.mkdir(mode=0o700)

    async def backed_up() -> None:
        await _by_release(before, "_written", store.socket)
        await _by_release(before, "_backed_up", store.socket, "earlier")

    store.run(before, backed_up, MEDULLA_BACKUP_ROOT=str(bundles))
    bundle, target = bundles / "earlier", tmp_path / "target"
    held = contents(bundle)
    command = [binary, "restore", "--bundle", str(bundle), "--persist-dir", str(target)]
    code, output = answered([*command, "--shards", "1"], _env(store.state))
    assert code != 0, output
    assert TOO_OLD in output and EARLIER_FORMAT in output, output
    assert contents(bundle) == held
    assert not list(target.rglob("*.redb")), output


def test_an_invalid_switch_value_is_refused_by_name(tmp_path):
    binary = _binary()
    store = _Store(tmp_path)
    env = {**_env(store.state), "MEDULLA_STORE_AUTO_MIGRATE": "sometimes"}
    code, output = answered(store.start(binary), env)
    assert code != 0, output
    assert "STORE_AUTO_MIGRATE_INVALID_SWITCH" in output, output
