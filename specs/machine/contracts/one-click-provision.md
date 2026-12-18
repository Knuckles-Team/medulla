# Contract — one-click provisioning from a host inventory

Provider: medulla MEDULLA-MACHINE-R006
Provider: medulla MEDULLA-MACHINE-R006.1
Provider: medulla MEDULLA-MACHINE-R011
Provider: medulla MEDULLA-MACHINE-R011.1
Provider: medulla MEDULLA-MACHINE-R011.2
Provider: medulla MEDULLA-MACHINE-R011.3
Provider: medulla MEDULLA-PLACEMENT-R700.3
Provider: medulla MEDULLA-PLACEMENT-R700.7
Provider: medulla MEDULLA-PLACEMENT-R700.8
Provider: repository-manager RM-GOVERNANCE-R038
Provider: repository-manager RM-GOVERNANCE-R039
Provider: container-manager-mcp CONN-CONTAINER-MANAGER-MCP-R028
Provider: systems-manager CONN-SYSTEMS-MANAGER-CONNECTOR-CONTENT-R010
Consumer: arbora ARBORA-DEPLOY-R605
Consumer: arbora ARBORA-DEPLOY-R605.1
Consumer: arbora ARBORA-DEPLOY-R605.2
Consumer: arbora ARBORA-DEPLOY-R605.4
Consumer: arbora ARBORA-DEPLOY-R605.5
Consumer: arbora ARBORA-DEPLOY-R605.6
Consumer: arbora ARBORA-DEPLOY-R605.7

## Wire shape

- The inventory is a hosts file of schema `hosts/v1` or the machines already in the tenant graph. Each host adds an optional `substrate` (`bare-metal`, `docker`, `k8s`) and an optional `environments` list (`dev`, `prod`); the graph holds them as `:substrate` and `:allowsEnvironment` on the machine.
- Arbora asks the engine one `placement_plan` question. Each service of the question carries its `environment`; the request carries the partition constraint (one engine per environment, a reserve per host). The engine answers with the plan, the certificate and a `why_not` per host, or it abstains with a reason.
- Arbora applies the confirmed step graph with governed fleet calls. A step to repository-manager carries the workspace manifest reference, the environment root and the repository selector, and returns a receipt with the root, the repositories and the worktree root; it carries no credential. A step to container-manager asks `partition_report` for two stacks and returns the shared ports, networks, volumes and names. A step to systems-manager asks `provision_preflight` for one host and returns cores, memory, free space per mount, the runtimes present and the unit manager.

## Refusal codes

`HOSTS_FILE_INVALID` with reason `bad_substrate` or `bad_environment`; `PARTITION_INFEASIBLE` and `PLACEMENT_INFEASIBLE` (engine); `DEV_ROOT_OUTSIDE_PARTITION` and `WORKSPACE_REMOVAL_UNPROVEN` (repository-manager); `PARTITION_REPORT_TARGET_UNKNOWN` (container-manager); `PREFLIGHT_UNREACHABLE` (systems-manager); `PARTITION_VIOLATION`, `PROVISION_PLAN_STALE`, `PROVISION_PROBE_FAILED` (arbora).

## Authoritative types

`HostsFile` and `HostEntry` (`MEDULLA-MACHINE-R006.1`); `PlacementPlanQuestion` (`MEDULLA-PLACEMENT-R700.3`); `ProvisionPlan` and `ProvisionRun` in `arbora/deployment/provision/`; the workspace provisioning receipt of `RM-GOVERNANCE-R038`.

## Test vectors

The hosts-file fixtures of `MEDULLA-MACHINE-R011.1`; the one-machine and three-host fixtures of `MEDULLA-PLACEMENT-R700.8`; the fixture connectors of `tests/api/test_provision_served.py`.
