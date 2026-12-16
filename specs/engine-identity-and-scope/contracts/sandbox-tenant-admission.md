# Seam: sandbox principal admission into a named tenant

Provider: medulla MEDULLA-IDENTITY-R003.9
Consumer: arbora ARBORA-IDENTITY-R004.10.1

## Wire shape

The engine must run with `--auth-mode none`. The arbora sandbox mints one or two principals, each in its own tenant. Tenants are `sandbox-a` and `sandbox-b`. Each principal connects through `MedullaClient.connect(auth_mode="none", sandbox={"principal": ..., "tenant": ...})`. The client sends the pair inside the `anon1.{...}` correlation envelope as `"sandbox": {"principal", "tenant"}`. The envelope holds no credential. Medulla admits the principal into the named tenant as an ordinary `Agent`, never `System`. Its scopes are the user-class engine scopes only. A request resolves to that tenant alone, so a foreign object reads as absent. A name is 1 to 128 bytes, without controls or edge spaces.

## Refusal codes

Medulla refuses a malformed admission with `ACCESS_DENIED: anonymous sandbox admission refused`. The same text covers a reserved name, an unknown field and a name held by another role. Reserved names are `anonymous`, `local` and `__commons__`. The text names no tenant and no principal. Under any other auth mode, Medulla refuses `AUTH_MODE_NOT_NONE` before it reads either name. The Python client raises `ValueError` for a sandbox with another auth mode. Arbora refuses before any request with `SANDBOX_PRINCIPAL_OUTSIDE_PROFILE`, `SANDBOX_PRINCIPAL_NOT_LOOPBACK` or `SANDBOX_PRINCIPAL_DUPLICATE`. A client without the `sandbox` parameter makes arbora refuse `UNAVAILABLE`.

## Authoritative types

`SandboxAdmission`, `SANDBOX_REFUSAL` and `AUTH_MODE_NOT_NONE_REFUSAL` in `crates/medulla-server-api/src/anonymous.rs`. `VerifiedRequestContext::sandbox_tenant` in `crates/medulla-server-api-knob-config/src/authority_context.rs`. `admit_sandbox_agent` in `crates/medulla-server-router-arms-request-boundary/src/dispatch/request_boundary.rs`. `_validate_sandbox_admission` in `medulla/client.py`. Arbora mints through `mint_sandbox_principals` and `connect_kwargs` in `arbora/identity/sandbox_principal.py`.

## Test vectors

Medulla: `tests/test_native_no_auth_served.py::test_sandbox_principal_is_admitted_into_its_named_tenant_in_none_mode`. Medulla: `tests/test_native_no_auth_served.py::test_sandbox_admission_is_refused_when_the_auth_mode_is_not_none`. Arbora: `tests/identity/test_sandbox_principal.py::test_second_tenant_principal_cannot_read_the_first_tenants_object`.
