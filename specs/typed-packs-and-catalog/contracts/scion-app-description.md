# Seam: The stored description of an app

Seam between the stored app of the engine and the app schema of the connector tool kit. Owner row: `SCION-CONNECTOR-BUILDER-R065.3`.

Provider: scion-sdk SCION-CONNECTOR-BUILDER-R065.3
Consumer: medulla MEDULLA-TYPED-PACKS-R109.13

## Wire shape

The engine stores the description of an app in the one schema of the connector tool kit.

## Refusal codes

- `APP_DESCRIPTION_INVALID` for a description that the schema does not accept.

## Authoritative types

- The app schema of the connector tool kit.

## Test vectors

- `crates/medulla-core-lifecycle/tests/app_asset.rs::stored_dashboards_are_carried_over_with_owner_revisions_and_grants` (planned).
