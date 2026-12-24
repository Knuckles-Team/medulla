# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared base 2.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import Field


class Direction(str, Enum):
    BULLISH = "bullish"
    BEARISH = "bearish"


class NativeControlSchemaVersion(str, Enum):
    V_1 = "1"


class SemanticStage(str, Enum):
    S1 = "S1"
    S2 = "S2"
    S3 = "S3"
    S4 = "S4"
    S5 = "S5"
    S6 = "S6"


SemanticDigest = Annotated[
    str,
    Field(
        pattern="^sha256:[0-9a-f]{64}$",
        min_length=71,
        max_length=71,
    ),
]
