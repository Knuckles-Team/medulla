"""Fixtures of the served connector-competency journeys.

``pg_source`` is a disposable PostgreSQL server the served engine reads as an external
SQL source (MEDULLA-CQ-CONN-R067.5). It is provisioned without a container runtime from
the ``test`` extra's PostgreSQL wheel (`tests/_postgres_server.py`, which also names its
loopback endpoint in the engine's outbound allow-list at import time).
"""

from __future__ import annotations

from collections.abc import Iterator

import pytest
from _postgres_server import PostgresServer, provisioned_postgres


@pytest.fixture(scope="session")
def pg_source() -> Iterator[PostgresServer]:
    with provisioned_postgres() as server:
        yield server
