# Quantum hardware backends: credential configuration

This page documents the environment variables the served engine reads to
register hardware quantum backends, and how registration behaves. The
behavior itself is specified by `MEDULLA-QUANTUM-WISDOM-R004` (credential-gated
registration), `MEDULLA-QUANTUM-WISDOM-R010` (the release carries quantum) and
`MEDULLA-QUANTUM-WISDOM-R011` (the served `list_backends` read).

The released engine ships the quantum surface on every target: the root
`full` feature set carries `quantum-sim`, `quantum-jobs`, `quantum-agent-api`
and `quantum-hardware`, so the released server binary and the wheel's folded
server include the local simulators, the served quantum agent API and the
hardware adapters.

## The two local backends are always there

`sv-cpu` (statevector) and `stabilizer` are registered unconditionally —
no configuration, no credentials, no budget. Hardware backends are additive:
a run targets one only through its registered backend id (see
[Listing and selecting backends](#listing-and-selecting-backends)).

## Credential-gated hardware registration

At the first quantum call served by a process, the engine probes each compiled
hardware provider exactly once and caches the result (a cached refusal is
cached like a success):

- **None of a provider's required variables set** — the provider stays
  unregistered and absent. A default deployment with no quantum credentials
  registers no hardware backend; every quantum run uses the local simulators.
- **The complete required set set** — the provider registers as a backend
  (`hardware-ibm`, `hardware-braket` or `hardware-azure`) with its identity,
  capabilities and quota snapshot.
- **A partial set** (some required variables set, at least one missing) — the
  registration is REFUSED, fail-closed: the first partial provider in the
  fixed order ibm → braket → azure fails the whole probe, and every quantum
  call surfaces `INVALID_ARGUMENT` naming the MISSING VARIABLE NAMES — never
  their values. A half-configured deployment is a loud misconfiguration,
  never a silent fallback to simulator-only that a caller could mistake for
  hardware capacity.

Registration performs no network I/O: credentials are read from the process
environment, and each registering provider's idle transport is constructed
once with it. Any HTTP happens later, at submit time, and a hardware run is
quota-guarded BEFORE submit by the adapter's own rolling-window budget.

### Secrets at deploy time

Credentials follow the workspace's secret convention (the charter in
`crates/medulla-quantum-hardware/src/credentials.rs`): **credentials go to
OpenBao. Never a ConfigMap, never committed, never a plaintext env default.**
At deploy time the k8s layer gets the real secret from OpenBao into the
container's environment via the External Secrets Operator — write to OpenBao,
never `kubectl patch` the derived Secret (the operator silently reverts it).
The engine reads a named environment variable with no default and refuses to
run with a missing or empty credential rather than falling back.

Local/dev use: export the variables below from your secret tooling
(`openbao-mcp`/`secret-vault-manager`) before enabling a provider. Never pass
a credential as a call argument, never commit one, never log one — the
partial-set refusal names variable names only, by design.

### IBM Quantum (Open Plan)

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `IBM_QUANTUM_API_KEY` | **yes** | — | IBM Cloud IAM API key (exchanged for a bearer token at auth time) |
| `IBM_QUANTUM_INSTANCE_CRN` | **yes** | — | CRN of the target Quantum service instance (`Service-CRN` header) |
| `IBM_QUANTUM_IAM_URL` | no | `https://iam.cloud.ibm.com/identity/token` | IAM token endpoint |
| `IBM_QUANTUM_API_BASE` | no | `https://quantum.cloud.ibm.com/api/v1` | Qiskit Runtime REST base URL |

Backend id: `hardware-ibm`. Free-plan quota (Open Plan): **~600 seconds (10
minutes) of QPU runtime per rolling 28-day window** — the adapter's budget
tracker (`ibm-quantum-open-plan`, unit `qpu-seconds`) reserves before submit
and refuses with the exhausted budget's numbers rather than discovering
exhaustion after a network round trip. Cloud simulators through IBM are
unlimited; the engine's own budget guard covers the QPU-runtime surface only.
The ~10-minute/28-day window is a SHARED resource: the control-plane budget
gate on the agent side fail-closes before a request with a non-local
`backend_id` override is even sent.

### Amazon Braket (Free Tier)

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `AWS_BRAKET_ACCESS_KEY_ID` | **yes** | — | AWS access key id (SigV4-signed control-plane calls) |
| `AWS_BRAKET_SECRET_ACCESS_KEY` | **yes** | — | AWS secret access key |
| `AWS_BRAKET_SESSION_TOKEN` | no | — | Session token for temporary (STS) credentials |
| `AWS_BRAKET_REGION` | no | `us-east-1` | AWS region |

Backend id: `hardware-braket`. Free-tier quota: **3,600 simulator-seconds per
rolling 30-day window** (tracker `aws-braket-free-tier`, unit
`simulator-seconds`), reserved before submit like every hardware budget.

### Azure Quantum

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `AZURE_QUANTUM_TENANT_ID` | **yes** | — | Azure AD tenant (OAuth2 client-credentials grant) |
| `AZURE_QUANTUM_CLIENT_ID` | **yes** | — | App registration client id |
| `AZURE_QUANTUM_CLIENT_SECRET` | **yes** | — | App registration client secret |
| `AZURE_QUANTUM_SUBSCRIPTION_ID` | **yes** | — | Azure subscription |
| `AZURE_QUANTUM_RESOURCE_GROUP` | **yes** | — | Resource group of the quantum workspace |
| `AZURE_QUANTUM_WORKSPACE` | **yes** | — | Quantum workspace name |
| `AZURE_QUANTUM_LOCATION` | **yes** | — | Workspace region |

Backend id: `hardware-azure`. Azure's free surface ("occasional new-workspace
credits") has NO fixed, predictable recurring quota, so the adapter requires
an EXPLICIT operator-declared budget instead of defaulting to unlimited:

| Variable | Required | Meaning |
|---|---|---|
| `AZURE_QUANTUM_BUDGET_UNITS` | no (but see note) | Operator-declared budget in quota units |
| `AZURE_QUANTUM_BUDGET_WINDOW_DAYS` | no (but see note) | Rolling window length in days |

The budget variables are QUOTA CONFIGURATION enforced at submit time, not
registration gates: Azure registers with all seven credential variables set
and reports a null quota until the operator declares a budget; a submit
against an undeclared budget is refused by the adapter.

## Listing and selecting backends

The served `Method::Quantum` operation `list_backends` reports every
registered backend — id, family, provider (`local` for the simulators, the
provider name for hardware), exactness verdict and remaining rolling-window
quota (null when no budget is declared) — and never a credential value or
any other secret. When the registration cache holds a partial-credential
refusal, the listing surfaces that refusal unchanged.

A run accepts an optional `backend_id`:

- `None` (default) — the planner chooses among the backends by its rules;
  hardware stays OUT of automatic routing, so the default path never spends
  hardware budget.
- A registered backend id — always honoured (planner R5 override) and always
  audited. A run may target a hardware backend ONLY through its registered
  id; naming an unregistered id is refused with `INVALID_ARGUMENT` naming the
  id.

The Python client's `QuantumClient.list_backends()` facade sends this
operation; `rank`/`optimize_qaoa`/`expectation` accept `backend_id` the same
way.
