# Seam: the typed credential reuse answer

Provider: medulla MEDULLA-DECISION-ENGINE-R832.1
Consumer: arbora ARBORA-IDENTITY-R023.3

## Wire shape

The served `Decide` response for kind `credential_reuse` seals `answer = {type: credential_reuse, value: {verdict, reason?, decision_ref}}` with `verdict` one of `admit`, `deny`, `abstain`. The wire change is additive: the advisory option and premises of R832 stay as they are.

## Refusal codes

The refusals of R832 are unchanged. The consumer treats an answer without the typed value as `UNAVAILABLE`.

## Authoritative types

The engine type is `CredentialReuseAnswer` in `crates/medulla-decision-statistical-types/src/decision/statistical/` (planned); the generated Python model is `FamilyAnswerCredentialReuse`.

## Test vectors

`crates/medulla-handler-decide-family-tests/src/decide/stat_tests/credential_reuse_tests.rs::the_sealed_answer_is_the_typed_verdict` (planned) seals one admitted, one breaching and one unbound request; the consumer parses the same three JSON answers.
