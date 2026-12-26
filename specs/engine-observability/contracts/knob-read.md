# Seam contract: engine knob read

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-OBSERVE-R006.12
Consumer: arbora ARBORA-CAPACITY-R753

## Provider

Repository: medulla. Row `MEDULLA-OBSERVE-R006.12` serves the `knobs` section of `Method::Introspect` (`MEDULLA-OBSERVE-R006.1`). The section is the one read of an engine knob value.

## Consumer

Repository: arbora, row `ARBORA-CAPACITY-R753`. Arbora reads the row of `scheduler.index_max_working_bytes`. It clamps its tenant index grant to the smaller of the host grant and the knob value. Arbora adds no knob of its own for the same bound.

## Wire shape

| Field | Shape | Rule |
|---|---|---|
| Request | `Method::Introspect { section: "knobs", limit, cursor }` | `limit` is 1 to 500, default 100. `cursor` is the last knob name of the previous page |
| `IntrospectPage.rows[]` | `{ key, value, default, min, max, unit, class }` | One row per `KNOB_TABLE` entry, ascending by `key`. `value` is the resolved value of the running engine |
| `IntrospectPage.next_cursor` | text or absent | The last `key` of the page when more rows follow |

A value is an integer, a number or a flag. `class` is `tunable` or `fixed`.

## Refusal codes

| Code | When |
|---|---|
| `INTROSPECT_LIMIT_INVALID` | `limit` is 0 or over 500 |
| `INTROSPECT_CURSOR_INVALID` | `cursor` is empty or over 256 characters |

An engine release without the `knobs` section refuses the section name at decode. The consumer then uses the host grant alone.

## Authoritative types

- `IntrospectSection::Knobs` and `IntrospectPage` in `crates/medulla-method-contract/src/introspect.rs`.
- `KNOB_TABLE`, `KnobSpec` and `KnobConfig::value_of` in `crates/medulla-server-request-context/src/knob_config.rs`.
- `knobs_page` in `crates/medulla-handler-admin-content/src/admin/introspect.rs`.

## Test vectors

| Input | Result |
|---|---|
| `section: "knobs"`, `limit: 500` | A row with `key` `scheduler.index_max_working_bytes`, `value` 1073741824 and `unit` `bytes` at the default configuration |
| `section: "knobs"`, `limit: 2` | Two rows and a `next_cursor` |
| The same request with that `next_cursor` | The first row's `key` sorts after the cursor |

The vectors are the cases of `crates/medulla-handler-admin-content/src/admin/introspect.rs::knob_section_tests::the_knobs_section_reads_the_index_bound_and_pages_by_name`.
