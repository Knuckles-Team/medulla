"""MEDULLA-OBJECT-STORAGE-BACKEND-R002.3: the loopback object-store fixture."""

from __future__ import annotations

import urllib.error
import urllib.request

import pytest
from _loopback_object_store import (  # noqa: F401
    LoopbackObjectStore,
    loopback_object_store,
)

pytestmark = pytest.mark.no_engine


def _request(
    store: LoopbackObjectStore,
    method: str,
    key: str,
    body: bytes | None = None,
    headers: dict[str, str] | None = None,
) -> tuple[int, dict[str, str], bytes]:
    request = urllib.request.Request(
        f"{store.url}/{store.bucket}/{key}",
        data=body,
        method=method,
        headers=headers or {},
    )
    try:
        with urllib.request.urlopen(request) as response:
            return response.status, dict(response.headers), response.read()
    except urllib.error.HTTPError as error:
        return error.code, dict(error.headers), error.read()


# proves R002.3: Loopback object-store fixture for served Python tests
@pytest.mark.spec("MEDULLA-OBJECT-STORAGE-BACKEND-R002.3")
def test_conditional_puts_and_listing(
    loopback_object_store: LoopbackObjectStore,  # noqa: F811
) -> None:
    store = loopback_object_store
    status, headers, _ = _request(
        store, "PUT", "root/a", b"one", {"If-None-Match": "*"}
    )
    assert status == 200
    first_etag = headers["ETag"]
    assert _request(store, "PUT", "root/a", b"two", {"If-None-Match": "*"})[0] == 412

    assert _request(store, "PUT", "root/a", b"two", {"If-Match": '"stale"'})[0] == 412
    status, headers, _ = _request(
        store, "PUT", "root/a", b"two", {"If-Match": first_etag}
    )
    assert status == 200
    current_etag = headers["ETag"]
    assert current_etag != first_etag
    assert (
        _request(store, "PUT", "root/missing", b"x", {"If-Match": first_etag})[0] == 412
    )

    assert _request(store, "PUT", "root/b", b"three")[0] == 200
    assert _request(store, "PUT", "other/c", b"four")[0] == 200
    assert store.keys("root/") == ["root/a", "root/b"]
    listing = (
        urllib.request.urlopen(f"{store.url}/{store.bucket}?list-type=2&prefix=root/")
        .read()
        .decode()
    )
    assert "<Key>root/a</Key>" in listing and "<Key>root/b</Key>" in listing
    assert "other/c" not in listing
    assert "<IsTruncated>false</IsTruncated>" in listing

    assert _request(store, "GET", "root/nope")[0] == 404

    store.corrupt("root/a")
    status, headers, body = _request(store, "GET", "root/a")
    assert status == 200
    assert body != b"two" and len(body) == 3
    assert headers["ETag"] == current_etag


# proves the S3 LIST grouping the served restore's archive scope enumeration
# relies on: MEDULLA-ENGINE-PARITY-R016.2 lists the scope directories under
# {root}/archive/{tenant}/ with list_with_delimiter; a flat LIST answers no
# CommonPrefixes, the scope enumeration stays empty and the archive bounds
# stay at the epoch, so every point-in-time target refuses.
@pytest.mark.spec("MEDULLA-OBJECT-STORAGE-BACKEND-R002.3")
def test_list_delimiter_groups_common_prefixes(
    loopback_object_store: LoopbackObjectStore,  # noqa: F811
) -> None:
    store = loopback_object_store
    assert _request(store, "PUT", "root/graph-a/0-100.seg", b"seg")[0] == 200
    assert _request(store, "PUT", "root/graph-a/manifest.mp", b"m")[0] == 200
    assert _request(store, "PUT", "root/graph-b/0-200.seg", b"seg")[0] == 200
    assert _request(store, "PUT", "root/loose.txt", b"l")[0] == 200

    listing = (
        urllib.request.urlopen(
            f"{store.url}/{store.bucket}?list-type=2&prefix=root/&delimiter=/"
        )
        .read()
        .decode()
    )
    assert "<CommonPrefixes><Prefix>root/graph-a/</Prefix></CommonPrefixes>" in listing
    assert "<CommonPrefixes><Prefix>root/graph-b/</Prefix></CommonPrefixes>" in listing
    assert "<Key>root/loose.txt</Key>" in listing
    assert "0-100.seg" not in listing  # a grouped key is not listed as a key

    # Without a delimiter every match stays a key and no group exists.
    flat = (
        urllib.request.urlopen(f"{store.url}/{store.bucket}?list-type=2&prefix=root/")
        .read()
        .decode()
    )
    assert "CommonPrefixes" not in flat
    assert "<Key>root/graph-a/manifest.mp</Key>" in flat
