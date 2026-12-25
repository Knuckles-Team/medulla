"""A source uses only a credential that the operator named for its tenant and address.

MEDULLA-FEDERATED-QUERY-R043.4: the engine sends the value of a credential to the address of
the source, so a stand-in server at two addresses tells what it was sent.
"""

from __future__ import annotations

import threading
import uuid
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any

import pytest

from medulla.client import EngineResponseError

try:
    from conftest import TEST_TENANT
except ModuleNotFoundError:  # package-root import
    from tests.conftest import TEST_TENANT

REFUSED = "OUTBOUND_TARGET_DENIED"
SETTING = "foreign.clickhouse.credentials"
NAMED, OTHER = "STAND_IN_LOGIN", "STAND_IN_OTHER"
VALUES = {NAMED: "reader:stand-in-one", OTHER: "stand-in-two"}  # sanitizer:ignore


class Address:
    """A server that keeps the login headers of each request and answers with an error."""

    def __init__(self) -> None:
        self.logins: list[tuple[str | None, str | None]] = []
        self.forward_to: Address | None = None
        address = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                login = (
                    self.headers.get("X-ClickHouse-User"),
                    self.headers.get("X-ClickHouse-Key"),
                )
                address.logins.append(login)
                if address.forward_to is None:
                    self.send_error(500)
                    return
                self.send_response(307)
                to = f"http://127.0.0.1:{address.forward_to.port}/"
                self.send_header("Location", to)
                self.send_header("Content-Length", "0")
                self.end_headers()

            def log_message(self, *_: Any) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = int(self.server.server_address[1])
        threading.Thread(target=self.server.serve_forever, daemon=True).start()


@pytest.fixture(scope="module")
def addresses() -> Iterator[tuple[Address, Address]]:
    pair = Address(), Address()
    yield pair
    for address in pair:
        address.server.shutdown()
        address.server.server_close()


@pytest.fixture(scope="module")
def engine_env(addresses: tuple[Address, Address]) -> dict[str, str]:
    named, other = addresses
    return {
        **VALUES,
        "MEDULLA_FEDERATION_ALLOW": f"127.0.0.1:{named.port},127.0.0.1:{other.port}",
        "MEDULLA_FOREIGN_CLICKHOUSE_CREDENTIALS": (
            f"{TEST_TENANT}/{NAMED}@127.0.0.1:{named.port},"
            f"another-tenant/{OTHER}@127.0.0.1:{named.port}"
        ),
    }


def _source(address: Address, reference: str | None) -> dict[str, Any]:
    source = {
        "host": "127.0.0.1",
        "port": address.port,
        "database": "sales",
        "table": "orders",
        "columns": ["id"],
        "id_column": "id",
    }
    if reference is not None:
        source["auth_ref"] = reference
    return {"ClickHouse": source}


def _read(graph: Any, source: dict[str, Any]) -> str:
    plan = [{"ForeignScan": {"source": source, "join": False}}]
    with pytest.raises(EngineResponseError) as failed:
        graph.query.unified(plan)
    return str(failed.value)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R043.4")
@pytest.mark.parametrize(
    ("place", "reference"),
    [
        (1, f"env://{NAMED}"),  # named for the other address
        (0, f"env://{OTHER}"),  # named for another tenant
        (0, "env://PATH"),  # set, named for nobody
        (0, "env://STAND_IN_ABSENT"),  # not set
        (0, "openbao://kv/sales"),
        (0, "stand-in-value"),
    ],
)
def test_a_credential_the_operator_did_not_name_is_not_read(
    clean_graph: Any,
    addresses: tuple[Address, Address],
    place: int,
    reference: str,
) -> None:
    address = addresses[place]
    before = [len(a.logins) for a in addresses]
    name = f"sales-{uuid.uuid4().hex[:8]}"
    with pytest.raises(EngineResponseError) as refused:
        clean_graph.query.register_foreign_source(name, _source(address, reference))
    answers = [str(refused.value), _read(clean_graph, _source(address, reference))]
    for answer in answers:
        assert REFUSED in answer and SETTING in answer, answer
        assert reference not in answer, answer
    assert [len(a.logins) for a in addresses] == before


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R043.4")
def test_a_named_credential_goes_to_its_address(
    clean_graph: Any, addresses: tuple[Address, Address]
) -> None:
    named, other = addresses
    name = f"sales-{uuid.uuid4().hex[:8]}"
    clean_graph.query.register_foreign_source(name, _source(named, f"env://{NAMED}"))
    assert REFUSED not in _read(clean_graph, {"Named": {"name": name}})
    assert named.logins[-1] == tuple(VALUES[NAMED].split(":"))
    # An answer that points to another address is not followed.
    named.forward_to = other
    before = len(named.logins), len(other.logins)
    assert REFUSED not in _read(clean_graph, {"Named": {"name": name}})
    named.forward_to = None
    assert (len(named.logins), len(other.logins)) == (before[0] + 1, before[1])
    # A source without a credential is read at every address the operator allows.
    assert REFUSED not in _read(clean_graph, _source(other, None))
    assert other.logins[-1] == (None, None)
