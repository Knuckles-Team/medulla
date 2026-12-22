"""The installed client signs each request body in the form of release 3.3.5 (R081.6).

Run with the Python of the environment the wheel is installed in, from a neutral
directory. The engine signs the body it decodes, with sorted keys. A client whose codec
keeps the order of the caller is refused with `AUTH_BAD_SIGNATURE`, but only for values
that are not sorted. So each value is signed in three key orders, and the digest of the
body must be the one the 3.3.5 client makes. It prints one line per case and exits
non-zero at the first difference.
"""

from __future__ import annotations

import hashlib
import importlib.metadata
import sys
from collections.abc import Callable, Mapping
from typing import Any

from medulla import client

NESTED: dict[str, Any] = {
    "b": 1,
    "a": {
        "z": 1,
        "y": 2.0,
        "\u00e4": None,
        "\u00e9": [{"d": 1, "c": 2}],
        "Z": -0.0,
        "\U0001f600": 1,
        "\uffee": 2,
    },
    "C": True,
    "large": 2**63,
    "negative": -5,
    "float": 1e300,
    "tenth": 0.1,
    "empty": {},
}

LABELS = {
    "b": "2",
    "\u00e4": "3",
    "a": "1",
    "B": "4",
    "\uffee": "5",
    "\U0001f600": "6",
}

#: The SHA-256 of each body, recorded with the 3.3.5 wheel from PyPI.
RECORDED: dict[str, tuple[str, dict[str, Any], str]] = {
    "nested value": (
        "GraphQl",
        {"query": "x", "variables": NESTED},
        "ba1f6074a26371cd0e70cf9aa583f8e2b616d6624afa2fce211d327601a787ce",
    ),
    "no value": (
        "GraphQl",
        {"query": "x", "variables": None},
        "cf2390c075bc4301eb519432d4a4f03f2f25b3dd6755dd32f7ee11c7a5596b05",
    ),
    "stored query arguments": (
        "StoredQueryCall",
        {"name": "x", "args": NESTED},
        "a9e2d2aa58ff45012530e314ca60e145040073ccb72e01a611753a1847e5b99c",
    ),
    "labels": (
        "ListWorkItems",
        {"tenant": "t", "limit": 1, "metadata_match": LABELS},
        "8a4697823149c906bbb1698bf60c02a711b18c483a3883648bf9aa6ed888488a",
    ),
}


def ordered(value: Any, *, reverse: bool) -> Any:
    """`value` with the keys of every mapping in one order."""
    if isinstance(value, Mapping):
        keys = sorted(value, reverse=reverse)
        return {key: ordered(value[key], reverse=reverse) for key in keys}
    if isinstance(value, list):
        return [ordered(item, reverse=reverse) for item in value]
    return value


ORDERS: dict[str, Callable[[Any], Any]] = {
    "as given": lambda value: value,
    "sorted": lambda value: ordered(value, reverse=False),
    "reversed": lambda value: ordered(value, reverse=True),
}


def main() -> int:
    print("client:", importlib.metadata.version("medulla"), client.__file__)
    for name, (method, params, recorded) in RECORDED.items():
        for order, arrange in ORDERS.items():
            body = client._canonical_method_body(method, arrange(params))
            digest = hashlib.sha256(body).hexdigest()
            if digest != recorded:
                print(f"{name}, {order}: {digest}, 3.3.5 signs {recorded}")
                return 1
        print(f"{name}: the same bytes as 3.3.5 in every key order")
    return 0


if __name__ == "__main__":
    sys.exit(main())
