# MEDULLA-WORLD-VIEW — Quickstart

How to run the proof of the layout read (MEDULLA-WORLD-VIEW-R003), per [test-spec.md](test-spec.md):

```bash
pytest tests/test_world_view_layout.py::test_world_envelope_is_derived_overridden_and_read_only
```

Scenario: build a small connector catalog, store one manual override with a
stated reason, read the world envelope, and assert the districts, the building
order, the overridden building and its reason, the stale override and that the
read sent no write. The engine has no spatial method, so the test uses an
in-memory fake client.
