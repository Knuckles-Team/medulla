"""The name of a tenant's graph, built from the tenant id.

The engine keeps every name that starts with ``tenant__`` for the graphs of the tenant
it stands for, and builds such names in the same way. A host that creates such a graph
builds its name here and sends the graph type ``Tenant``. The name is a key and proves
nothing: the engine records the tenant of the caller that created the graph.
"""

from __future__ import annotations

__all__ = ["TENANT_GRAPH_NAME_MAX_BYTES", "tenant_graph_name"]

#: The longest name of a tenant's graph, in bytes.
TENANT_GRAPH_NAME_MAX_BYTES = 512


def tenant_graph_name(tenant: str, base: str | None = None) -> str:
    """The name of the graph ``base`` of ``tenant``; without a base, of its own graph.

    A letter or digit of ASCII stays, every other byte of the id is written as ``-`` and
    two hexadecimal digits, so no two tenants have the same name. A name is never cut:
    an empty id, an empty base or a name that is too long raises ``ValueError``.
    """
    part = "".join(
        chr(byte) if chr(byte).isascii() and chr(byte).isalnum() else f"-{byte:02x}"
        for byte in tenant.encode()
    )
    if not part or base == "":
        raise ValueError("a tenant graph name needs a tenant id and a base")
    name = f"tenant__{part}" if base is None else f"tenant__{part}__{base}"
    if len(name.encode()) > TENANT_GRAPH_NAME_MAX_BYTES:
        raise ValueError(
            f"the graph name of the tenant {tenant!r} is longer than "
            f"{TENANT_GRAPH_NAME_MAX_BYTES} bytes"
        )
    return name
