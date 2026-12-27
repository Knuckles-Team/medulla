"""Who the identity store admits (MEDULLA-IDENTITY-R765.12).

Every operation of the generated contract is sent by each kind of caller, all with every
identity scope in the token. The scope is never enough alone: without a standing in the
identity store or in the engine a caller reads the redacted directory and nothing else.
"""

import contextlib
import enum
import json
import secrets
import types
import typing
import uuid
from pathlib import Path

import pydantic
import pytest

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated import models

try:
    from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, TEST_TENANT

    from identity.test_access_after_restart_served import (
        BROKER,
        TENANT_ROLE,
        _bootstrap,
        _client,
        _engine,
        _identity,
        _install,
    )
except ModuleNotFoundError:  # package-root import
    from tests.conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, TEST_TENANT
    from tests.identity.test_access_after_restart_served import (
        BROKER,
        TENANT_ROLE,
        _bootstrap,
        _client,
        _engine,
        _identity,
        _install,
    )

pytestmark = pytest.mark.no_engine

NOT_AUTHORIZED = "IDENTITY_NOT_AUTHORIZED"
SCOPES = [
    "identity:admin",
    "identity:authenticate",
    "identity:provision",
    "identity:read",
    "identity:self",
]
# What `identity:read` opens: the redacted directory, never a secret.
READS = {
    ("config", "audit"),
    ("config", "export_sql"),
    ("user", "get"),
    ("user", "list"),
    ("session", "list"),
    ("token", "list_api_keys"),
    ("token", "list_scim_clients"),
    ("token", "get_scim_client"),
    ("access", "list_roles"),
    ("access", "list_groups"),
    ("idp", "resolve_link"),
}
# The sign-in page and every verifier of a token need these.
DIRECTORY = {("idp", "list"), ("token", "read_issuer_keys")}
# What the broker does for the people who sign in.
BROKERED = {
    ("config", "initialize"),
    ("config", "get"),
    ("credential", "register_approval_key"),
    ("credential", "inspect_approval_key"),
    ("credential", "revoke_approval_key"),
    ("credential", "authenticate"),
    ("credential", "external_login"),
    ("credential", "bootstrap_session"),
    ("session", "resolve"),
    ("session", "revoke"),
    ("session", "liveness"),
    ("token", "issue_one_time"),
    ("token", "redeem_one_time"),
    ("token", "issue_api_key"),
    ("token", "verify_api_key"),
    ("token", "issue_password_reset"),
    ("token", "verify_scim_client"),
    ("token", "register_login_state"),
    ("token", "consume_login_state"),
    ("token", "register_assertion"),
    ("mfa", "enroll"),
    ("mfa", "confirm"),
    ("mfa", "verify"),
    ("mfa", "disable"),
    ("mfa", "set_recovery_codes"),
    ("mfa", "consume_recovery_code"),
    ("mfa", "register_webauthn"),
    ("mfa", "webauthn_credentials"),
    ("mfa", "verify_webauthn"),
    ("mfa", "issue_challenge"),
    ("mfa", "consume_challenge"),
}
# Of these, the ones that also need the live session of the person they act for. The
# sample names none, so the engine refuses them to the broker too.
FOR_A_SESSION = {
    ("credential", "revoke_approval_key"),
    ("mfa", "enroll"),
    ("mfa", "confirm"),
    ("mfa", "verify"),
    ("mfa", "disable"),
    ("mfa", "register_webauthn"),
    ("mfa", "webauthn_credentials"),
    ("mfa", "issue_challenge"),
    ("mfa", "consume_challenge"),
}
# Bound to one provider: refused for a provider that does not exist, whoever asks.
PROVISIONED = {
    ("idp", "provision"),
    ("idp", "list_provisioned"),
    ("idp", "provision_group"),
    ("idp", "remove_directory_group"),
    ("idp", "list_directory_groups"),
}
# Each acts on the caller's own records, or needs the live session of a person.
OWN = {
    ("credential", "change_password"),
    ("session", "inspect_reference"),
    ("session", "renew_reference"),
    ("user", "resolve"),
}
# The run that acts under a delegation moves its end; everybody else is refused by name.
OF_ITS_RUN = {("delegation", "extend")}
RUNNING = [*SCOPES, "work:write"]
A_MOVED_END = {
    "tenant": "none",
    "delegation_id": "none",
    "work_item_id": "none",
    "remaining_work_ms": 1,
}


def _sample(annotation: object) -> object:
    """The smallest value the contract takes for `annotation`."""
    if isinstance(annotation, typing.TypeAliasType):
        return _sample(annotation.__value__)
    origin = typing.get_origin(annotation)
    arguments = typing.get_args(annotation)
    if origin is typing.Annotated:
        return _sample(arguments[0])
    if origin is typing.Literal:
        return arguments[0]
    if origin in (typing.Union, types.UnionType):
        return _sample(arguments[0])
    if origin in (list, set, tuple, frozenset):
        return []
    if origin is dict:
        return {}
    if isinstance(annotation, type):
        if issubclass(annotation, pydantic.RootModel):
            return _sample(annotation.model_fields["root"].annotation)
        if issubclass(annotation, pydantic.BaseModel):
            annotation.model_rebuild()
            return {
                field.alias or name: _sample(field.annotation)
                for name, field in annotation.model_fields.items()
                if field.is_required()
            }
        if issubclass(annotation, enum.Enum):
            return next(iter(annotation)).value
        return {bool: False, int: 1, float: 1.0, str: "none"}[annotation]
    raise AssertionError(f"no sample for {annotation!r}")


def _operations() -> dict[tuple[str, str], dict]:
    """One request for every operation the generated contract names."""
    samples = [
        _sample(model)
        for name, model in vars(models).items()
        if name.startswith("IdentityOp")
        and isinstance(model, type)
        and {"family", "op"} <= set(getattr(model, "model_fields", {}))
    ]
    return {(sample["family"], sample["op"]): sample for sample in samples}


OPERATIONS = _operations()
ADMINISTERED = (
    set(OPERATIONS)
    - READS
    - DIRECTORY
    - BROKERED
    - PROVISIONED
    - OWN
    - OF_ITS_RUN
    - {("delegation", "record"), ("mfa", "remove_webauthn")}
)


def _admits(client: SyncMedullaClient, operation: tuple[str, str]) -> bool:
    """Whether the engine judged the request itself and not only its caller."""
    try:
        client._send(
            "Identity",
            {"op": OPERATIONS[operation]},
            None,
            idempotency_key=uuid.uuid4().hex,
        )
    except EngineResponseError as error:
        assert "does not decode" not in str(error), (operation, error)
        return NOT_AUTHORIZED not in str(error)
    return True


def _admitted(socket_path: str, principal: str, among: set[tuple[str, str]]) -> set:
    with _client(socket_path, principal, scopes=SCOPES) as client:
        return {operation for operation in sorted(among) if _admits(client, operation)}


def _person(system: SyncMedullaClient, name: str, role: str | None) -> str:
    principal = f"usr:{name}"
    _identity(
        system,
        "user",
        "create",
        {"principal_id": principal, "username": name, "kind": "human"},
    )
    if role is not None:
        _identity(
            system,
            "access",
            "change_user_role",
            {"principal_id": principal, "role_id": role, "change": "add"},
        )
    return principal


def _by_a_rule(system: SyncMedullaClient) -> str:
    """A person whose only right to administer comes from a rule of its provider."""
    provider = {
        "idp_id": "partners",
        "kind": "oidc",
        "display_name": "partners",
        "enabled": True,
        "config_json": "{}",
        "jit_policy": "create",
        "rules": [
            {
                "rule_id": "chiefs",
                "claim_path": "groups",
                "match_kind": "equals",
                "value": "chiefs",
                "target": "role:admin",
                "privileged": True,
            }
        ],
    }
    _identity(system, "idp", "upsert", provider)
    login = {
        "idp_id": "partners",
        "subject": "cleo",
        "claims": {"groups": ["chiefs"]},
        "username_hint": "cleo",
        "session_token": secrets.token_hex(32),
    }
    _identity(system, "credential", "external_login", login)
    users = _identity(system, "user", "list", {"limit": 100})["value"]
    cleo = next(user for user in users if user["username"] == "cleo")
    assert cleo["roles"] == ["user"]
    return cleo["principal_id"]


def _audit(system: SyncMedullaClient) -> list[dict]:
    reply = _identity(system, "config", "audit", {"limit": 500})
    return reply["value"]


@pytest.mark.spec("MEDULLA-IDENTITY-R765.12")
def test_a_scope_admits_nobody_without_a_standing(tmp_path: Path):
    assert len(ADMINISTERED) == 34
    with _engine(tmp_path) as socket_path:
        _bootstrap(socket_path)
        # The System identity ended the first setup; the store holds nobody yet.
        early = _admitted(socket_path, "nobody", set(OPERATIONS))
        assert early <= READS | DIRECTORY | OF_ITS_RUN

        with _client(socket_path, TEST_AGENT_ID, scopes=SCOPES) as system:
            _install(system)
            plain = _person(system, "plain", None)
            boss = _person(system, "boss", "admin")
            chief = _by_a_rule(system)
        with _client(socket_path) as system:
            system.consensus.register_identity(
                "agent-x",
                "Agent",
                [],
                [TENANT_ROLE],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )

        # No scope of the token counts for a person whose roles do not give it.
        assert (
            _admitted(socket_path, plain, set(OPERATIONS) - OWN)
            <= {
                ("delegation", "record"),
                ("mfa", "remove_webauthn"),
            }
            | OF_ITS_RUN
        )
        for stranger in ("nobody", "agent-x"):
            assert (
                _admitted(socket_path, stranger, set(OPERATIONS) - OF_ITS_RUN)
                == READS | DIRECTORY
            )
        for other in (plain, "nobody", "agent-x", boss, TEST_AGENT_ID):
            with _client(socket_path, other, scopes=RUNNING) as client:
                with pytest.raises(EngineResponseError, match="DELEGATION_INVALID"):
                    _identity(client, "delegation", "extend", A_MOVED_END)
        # The registered broker does the broker's work and administers nothing.
        assert _admitted(socket_path, BROKER, ADMINISTERED) == set()
        assert _admitted(socket_path, BROKER, BROKERED) == BROKERED - FOR_A_SESSION
        # An administrator by an own role or by a rule of the provider, and System.
        for administrator in (boss, chief, TEST_AGENT_ID):
            admitted = _admitted(socket_path, administrator, ADMINISTERED)
            assert admitted == ADMINISTERED, administrator


@pytest.mark.spec("MEDULLA-IDENTITY-R765.12")
def test_the_audit_says_by_what_a_caller_was_admitted(tmp_path: Path):
    with _engine(tmp_path) as socket_path:
        _bootstrap(socket_path)
        with _client(socket_path, TEST_AGENT_ID, scopes=SCOPES) as system:
            _install(system)
            boss = _person(system, "boss", "admin")
        with _client(socket_path, boss, scopes=SCOPES) as administrator:
            _person(administrator, "first", None)
        with _client(socket_path, TEST_AGENT_ID, scopes=SCOPES) as system:
            _person(system, "second", None)
            said = {
                entry["target"]: (entry["actor"], entry.get("detail"))
                for entry in _audit(system)
                if entry["event"] == "user_created"
            }
    assert said["usr:first"] == (boss, "admitted_by=store_role")
    assert said["usr:second"] == (TEST_AGENT_ID, "admitted_by=system_identity")


ROBOT = "svc:directory-robot"


def _directory(name: str, provisioner: str, *rules: dict) -> dict:
    return {
        "idp_id": name,
        "kind": "scim",
        "display_name": name,
        "enabled": True,
        "config_json": json.dumps({"provisioner": provisioner}),
        "jit_policy": "deny",
        "rules": list(rules),
    }


def _entry(name: str, idp: str = "staff", *, active: bool = True) -> dict:
    return {
        "idp_id": idp,
        "subject": name,
        "username": name,
        "active": active,
        "claims": {"groups": ["administrators"], "tenant": [TEST_TENANT]},
    }


@contextlib.contextmanager
def _directory_engine(root: Path):
    """An engine with its System identity and the robot of a directory."""
    with _engine(root) as socket_path:
        _bootstrap(socket_path)
        with (
            _client(socket_path, TEST_AGENT_ID, scopes=SCOPES) as system,
            _client(socket_path, ROBOT, scopes=["identity:provision"]) as robot,
        ):
            _install(system)
            yield system, robot


def _users(system: SyncMedullaClient) -> dict[str, dict]:
    reply = _identity(system, "user", "list", {"limit": 100})
    return {user["username"]: user for user in reply["value"]}


@pytest.mark.spec("MEDULLA-IDENTITY-R765.12")
def test_a_provisioner_is_admitted_while_the_setting_names_it(tmp_path: Path):
    """Its provider only, and never into a role no rule of the provider gives."""
    with _directory_engine(tmp_path) as (system, robot):
        _identity(system, "idp", "upsert", _directory("staff", ROBOT))
        _identity(system, "idp", "upsert", _directory("guests", "svc:other"))
        _identity(robot, "idp", "provision", _entry("ida"))
        assert _users(system)["ida"]["roles"] == ["user"]
        with pytest.raises(EngineResponseError, match=NOT_AUTHORIZED):
            _identity(robot, "idp", "provision", _entry("gus", "guests"))
        _identity(system, "idp", "upsert", _directory("staff", "svc:other"))
        with pytest.raises(EngineResponseError, match=NOT_AUTHORIZED):
            _identity(robot, "idp", "provision", _entry("ira"))
        names = set(_users(system))
        assert "ida" in names
        assert not names & {"gus", "ira"}


@pytest.mark.spec("MEDULLA-IDENTITY-R765.12")
def test_a_provisioner_never_takes_the_last_administrator_away(tmp_path: Path):
    """Not by disabling, not by a group, and not by several people in one request."""
    rule = {
        "rule_id": "chiefs",
        "claim_path": "groups",
        "match_kind": "equals",
        "value": "chiefs",
        "target": "group:administrators",
        "privileged": True,
    }
    group = {"idp_id": "staff", "group_id": "chiefs", "display_name": "chiefs"}
    with _directory_engine(tmp_path) as (system, robot):
        _identity(system, "idp", "upsert", _directory("staff", ROBOT, rule))
        for name in ("ida", "ira"):
            _identity(robot, "idp", "provision", _entry(name))
        ids = {name: _users(system)[name]["principal_id"] for name in ("ida", "ira")}
        both = {**group, "members": sorted(ids.values())}
        _identity(robot, "idp", "provision_group", both)
        # The two people of the directory are the only administrators from here on.
        _identity(
            system,
            "user",
            "set_status",
            {"principal_id": "usr:bootstrap", "status": "disabled"},
        )

        def refused(op: str, request: dict) -> None:
            with pytest.raises(EngineResponseError, match="PRECONDITION_FAILED"):
                _identity(robot, "idp", op, request)

        refused("provision_group", {**group, "members": []})
        refused("remove_directory_group", {"idp_id": "staff", "group_id": "chiefs"})
        _identity(robot, "idp", "provision_group", {**group, "members": [ids["ida"]]})
        refused("provision_group", {**group, "members": []})
        refused("remove_directory_group", {"idp_id": "staff", "group_id": "chiefs"})
        refused("provision", _entry("ida", active=False))
        assert _users(system)["ida"]["status"] == "active"
        groups = _identity(system, "access", "list_groups")["value"]
        members = next(
            entry["members"]
            for entry in groups
            if entry["group_id"] == "administrators"
        )
        assert ids["ida"] in members


@pytest.mark.spec("MEDULLA-IDENTITY-R765.14")
def test_a_provider_setting_that_holds_a_secret_is_refused_by_its_name(tmp_path: Path):
    """The settings are shown to every reader of the directory; no secret is stored."""
    kept = {"issuer": "https://people.example", "client_id": "gateway", "note": "open"}
    held = "a-value-nobody-may-see"
    with _directory_engine(tmp_path) as (system, _):
        provider = {**_directory("staff", ROBOT), "config_json": json.dumps(kept)}
        _identity(system, "idp", "upsert", provider)
        for setting, field in (
            ({"client_secret": held}, "client_secret"),
            ({"bind": [{"Pass-Word": held}]}, "Pass-Word"),
            (
                {"issuer": f"https://me:{held}@people.example"},  # sanitizer:ignore
                "issuer",
            ),
        ):
            text = json.dumps({**kept, **setting})
            with pytest.raises(EngineResponseError) as refused:
                _identity(system, "idp", "upsert", {**provider, "config_json": text})
            assert "IDENTITY_INVALID" in str(refused.value)
            assert f"`{field}`" in str(refused.value)
            assert held not in str(refused.value)
        listed = json.dumps(_identity(system, "idp", "list"))
        dump = json.dumps(_identity(system, "config", "export_sql"))
        assert "gateway" in listed
        assert "gateway" in dump
        assert held not in listed + dump
