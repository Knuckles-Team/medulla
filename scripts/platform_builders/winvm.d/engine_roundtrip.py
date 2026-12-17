"""In-process engine write and read (README quick start, no server)."""

import msgpack
from medulla.engine import Engine

engine = Engine(persist_dir=":memory:")
engine.create_graph("smoke")
engine.add_node(
    "smoke", "node:hello", msgpack.packb({"kind": "Greeting"}, use_bin_type=True)
)
assert engine.has_node("smoke", "node:hello") is True
assert engine.node_count("smoke") == 1
print("engine write/read OK")
