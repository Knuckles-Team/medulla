"""R005.3.4 L4: the served performance method returns TWR, MWR and XIRR figures over a
range with a benchmark, and refuses an unknown range, an unknown benchmark and an
unbound account."""

from __future__ import annotations

import os
from typing import Any

import pytest
from conftest import TEST_TENANT, tenant_request_context

from medulla.client import EngineResponseError, SyncMedullaClient

SCHEMA_VERSION = "finance-v1"
NS = "http://example.org/m#"


def _dt(text: str) -> str:
    return f'"{text}"^^xsd:dateTime'


def _dec(text: str) -> str:
    return f'"{text}"^^xsd:decimal'


def _put(
    graph: Any,
    kind: str,
    record_id: str,
    fields: dict[str, str],
    tenant: str = TEST_TENANT,
) -> None:
    graph.finance.record_put(
        kind,
        SCHEMA_VERSION,
        {"record_id": record_id, "tenant": tenant, "fields": fields},
    )


def _activity(
    graph: Any,
    record_id: str,
    kind: str,
    position: str,
    date: str,
    account: str = "acct",
    tenant: str = TEST_TENANT,
    **extra: str,
) -> None:
    fields = {
        "activityKind": f'"{kind}"',
        "activityPosition": f"<{NS}{position}>",
        "activityAccount": f"<{NS}{account}>",
        "activityTradeDate": _dt(date),
        "recordSource": '"broker"',
        "activitySession": '"regular"',
    }
    fields.update(extra)
    _put(graph, "Activity", record_id, fields, tenant)


def _seed(graph: Any) -> None:
    _put(
        graph,
        "Account",
        "acct",
        {
            "accountId": '"acct"',
            "baseCurrency": '"USD"',
            "accountKind": '"taxable"',
            "accountBindingState": '"verified"',
        },
    )
    _put(
        graph,
        "Account",
        "loose",
        {
            "accountId": '"loose"',
            "baseCurrency": '"USD"',
            "accountKind": '"taxable"',
            "accountBindingState": '"pending"',
        },
    )
    usd = {"activityCurrency": '"USD"'}
    _activity(
        graph,
        "v1",
        "valuation",
        "account-value",
        "2026-01-31T00:00:00Z",
        activityMarketValue=_dec("100"),
        **usd,
    )
    _activity(
        graph,
        "d1",
        "deposit",
        "account-cash",
        "2026-02-15T00:00:00Z",
        activityAmount=_dec("10"),
        **usd,
    )
    _activity(
        graph,
        "v2",
        "valuation",
        "account-value",
        "2026-03-01T00:00:00Z",
        activityMarketValue=_dec("121"),
        **usd,
    )
    _activity(
        graph,
        "b1",
        "benchmark_level",
        "SPX",
        "2026-01-31T00:00:00Z",
        account="account-benchmark",
        activityPrice=_dec("4000"),
    )
    _activity(
        graph,
        "b2",
        "benchmark_level",
        "SPX",
        "2026-03-01T00:00:00Z",
        account="account-benchmark",
        activityPrice=_dec("4400"),
    )


def _ask(
    graph: Any,
    method: str,
    range_: str,
    benchmark: str | None = None,
    account: str = "acct",
) -> Any:
    return graph.finance.finance_performance(
        account,
        "2026-03-01T00:00:00Z",
        "2026-03-01T00:00:00Z",
        "USD",
        method,
        range_,
        benchmark,
    )


# spec: MEDULLA-FINANCE-PRIMITIVES-R005.3.4
def test_twr_mwr_xirr_over_ranges_with_benchmark(clean_graph) -> None:
    _seed(clean_graph)
    twr = _ask(clean_graph, "twr", "1M", "SPX")
    # (121 - 10) / 100 - 1 over the window of the two valuations.
    assert twr["value"] == "0.11000000"
    assert twr["source"] == "broker" and twr["session"] == "regular"
    assert twr["benchmark"]["name"] == "SPX"
    assert twr["benchmark"]["value"] == "0.10000000"
    for method in ("mwr", "xirr"):
        card = _ask(clean_graph, method, "1M")
        assert card["value"] is not None and card["reason"] is None
    ytd = _ask(clean_graph, "twr", "YTD")
    assert ytd["value"] is None and ytd["reason"] == "NO_VALUATION_AT_START"

    with pytest.raises(Exception, match="RANGE_UNSUPPORTED"):
        _ask(clean_graph, "twr", "2W")
    with pytest.raises(Exception, match="BENCHMARK_UNKNOWN"):
        _ask(clean_graph, "twr", "1M", "NOPE")
    with pytest.raises(Exception, match="ACCOUNT_BINDING_UNVERIFIED"):
        _ask(clean_graph, "twr", "1M", account="loose")


# spec: MEDULLA-FINANCE-PRIMITIVES-R005.3.4
def test_another_tenants_records_never_enter_the_card(clean_graph) -> None:
    """A second verified tenant never writes into the served graph: the single-tenant
    deployment door refuses its context before dispatch (AUTH_TENANT_MISMATCH), so the
    valuations and benchmark levels it records for the same account and benchmark names
    change neither figure (R005.3.4; cross-tenant access refuses, R004.3.2.x). A level
    recorded after `known_at` is invisible to the benchmark."""
    _seed(clean_graph)
    before = _ask(clean_graph, "twr", "1M", "SPX")
    other = "tenant:performance-other"
    stranger = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=tenant_request_context(other),
    )
    try:
        usd = {"activityCurrency": '"USD"'}
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            _activity(
                stranger,
                "x-v1",
                "valuation",
                "account-value",
                "2026-03-01T00:00:00Z",
                tenant=other,
                activityMarketValue=_dec("9999"),
                **usd,
            )
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            _activity(
                stranger,
                "x-b1",
                "benchmark_level",
                "SPX",
                "2026-03-01T00:00:00Z",
                account="account-benchmark",
                tenant=other,
                activityPrice=_dec("9999"),
            )
    finally:
        stranger.close()
    after = _ask(clean_graph, "twr", "1M", "SPX")
    assert after["value"] == before["value"] == "0.11000000"
    assert after["benchmark"]["value"] == before["benchmark"]["value"] == "0.10000000"
    late = "2026-06-01T00:00:00Z"
    _activity(
        clean_graph,
        "b3",
        "benchmark_level",
        "SPX",
        "2026-03-01T00:00:00Z",
        account="account-benchmark",
        activityPrice=_dec("9000"),
        recordKnownAt=_dt(late),
    )
    assert _ask(clean_graph, "twr", "1M", "SPX")["benchmark"]["value"] == "0.10000000"
