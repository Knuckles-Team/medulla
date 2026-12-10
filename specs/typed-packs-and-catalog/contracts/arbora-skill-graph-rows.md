# Seam: skill rows with domain and tags

Provider: medulla MEDULLA-TYPED-PACKS-R821
Consumer: arbora ARBORA-FLEET-R098

## Wire shape

Arbora's `skill_graphs` catalog kind lists skills through the served `FleetCatalog` list operation and keeps the rows whose `skill_type` is `graph`. Each `FleetSkillRow` carries `domain` (a string or null) and `tags` (a list of strings, possibly empty) taken from the skill's validated SKILL.md front matter. The fields are additive: a consumer that ignores them is unaffected. Medulla owns skill storage, ingest and the values; Arbora only pages and shows them.

## Refusal codes

None new. The list operation keeps its existing refusals.

## Authoritative types

`FleetSkillRow` in `crates/medulla-catalog-types/src/fleet_catalog/row.rs`; the skill row projection in `crates/medulla-server-consensus/src/dispatch/consensus/fleet_catalog/project.rs`.

## Test vectors

The served vector is named by the test cell of `MEDULLA-TYPED-PACKS-R821` in `test-spec.md`.
