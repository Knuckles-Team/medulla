//! CONCEPT:EH-280 — the class of inline material an envelope carries, and the
//! host-identity rule its text values are screened with.
//!
//! The persistence privacy policy exists to keep HOST identity (a real home or
//! mount path, a local file URI, an e-mail address) out of durable rows. Both
//! classes screen material VALUES by what a value IS, never by which single
//! characters it contains: ordinary document text legitimately carries `@`
//! (a decorator, a handle, `a @ b`) and `\` (a LaTeX macro, an escape, a
//! regex), so refusing those characters refused normal documents
//! (spec: MEDULLA-DURABLE-KERNEL-R043.7).
//!
//! Caller-attested material is screened for a host path ANYWHERE in the text
//! (a document can mention one mid-sentence), a local file URI, a Windows
//! profile path, or an e-mail address. Repository snapshot material is
//! code: `app/home/views.py` or a string literal is the repository's own
//! content, so only a value that IS an absolute host path is refused there.
//! Property keys and envelope identifiers are engine-chosen names and keep
//! the strict character rule in every class. Every refusal carries the
//! declared `INVALID_ARGUMENT` code and names the shape it found without
//! echoing the value (spec: MEDULLA-DURABLE-KERNEL-R043.8).

use serde::{Deserialize, Serialize};

/// How an envelope's inline material values are screened for host identity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum MaterialClass {
    /// Caller-attested material: every text value is screened strictly.
    #[default]
    Attested,
    /// Content of a repository snapshot, lowered by the engine's own
    /// repository indexer. A caller cannot claim this class: the request
    /// boundary refuses it on the public envelope methods.
    RepositorySnapshot,
}

/// A text-value screening rule.
pub(super) type TextRule = fn(&str) -> Result<(), String>;

impl MaterialClass {
    /// The default class is omitted on the wire, so existing envelopes keep
    /// their exact serialized form and digest.
    pub fn is_attested(&self) -> bool {
        matches!(self, Self::Attested)
    }

    pub(super) fn value_rule(self) -> TextRule {
        match self {
            Self::Attested => validate_attested_text,
            Self::RepositorySnapshot => validate_repository_text,
        }
    }
}

const HOST_PATH_PREFIXES: &[&str] = &["/home/", USERS_PREFIX, "/mnt/", "/root/"];

/// The one host-path prefix that is also a common collection name of a web interface.
const USERS_PREFIX: &str = "/users/";

const HTTP_METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// Separators around an e-mail-shaped token in code text.
fn is_token_boundary(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '"' | '\'' | '`' | '<' | '>' | '(' | ')' | ',' | ';')
}

/// `local@domain.tld` with a non-empty local part and an alphabetic top-level
/// label. A decorator (`@dataclass`, `@app.route`) has no local part and a
/// version pin (`pkg@1.2.3`) has a numeric last label: neither is an address.
/// Sentence punctuation after the domain (`dev@example.com.`) is ignored.
fn is_email_token(token: &str) -> bool {
    token.split_once('@').is_some_and(|(local, domain)| {
        let domain = domain.trim_end_matches(['.', ',', ':', ';', '!', '?']);
        let dotted = domain.contains('.') && !domain.starts_with('.');
        let tld = domain.rsplit('.').next().unwrap_or_default();
        let alphabetic_tld = tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic());
        !local.is_empty() && dotted && alphabetic_tld
    })
}

fn has_email(value: &str) -> bool {
    value.split(is_token_boundary).any(is_email_token)
}

/// A host-path prefix that starts a path rather than continuing a relative one:
/// `/home/` at the start or after a separator is a host path; `app/home/` is not.
fn has_host_path_anywhere(value: &str, lower: &str) -> bool {
    HOST_PATH_PREFIXES.iter().any(|prefix| {
        lower.match_indices(prefix).any(|(at, _)| {
            let starts_path = lower[..at].chars().next_back().is_none_or(|ch| {
                !(ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '/'))
            });
            starts_path && !(*prefix == USERS_PREFIX && is_users_route(value, at))
        })
    })
}

/// Whether the `/users/` at byte `at` belongs to an interface route, where `users` is a
/// collection and the text names no home directory. Three shapes are decisive:
/// the path continues a route template (`/orgs/{orgId}/users/…`), the next segment is a
/// template or is empty (`/users/{id}`, `/users/:id`, `/users/<id>`, `/users/`, or `-`),
/// or an upper-case HTTP method stands directly before it (`GET /users/person`).
fn is_users_route(value: &str, at: usize) -> bool {
    let (before, rest) = (&value[..at], &value[at + USERS_PREFIX.len()..]);
    let segment = rest
        .split(|ch: char| ch == '/' || is_token_boundary_in_path(ch))
        .next()
        .unwrap_or_default();
    ends_with_template(before)
        || segment == "-"
        || segment.is_empty() && !names_a_quoted_segment(rest)
        || is_template_segment(rest)
        || before.strip_suffix(' ').is_some_and(|line| {
            HTTP_METHODS.contains(
                &line
                    .rsplit(|ch: char| !ch.is_alphanumeric())
                    .next()
                    .unwrap_or_default(),
            )
        })
}

/// `/users/"name"/…`: a boundary character with a name right behind it.
fn names_a_quoted_segment(rest: &str) -> bool {
    let mut chars = rest.chars();
    chars.next().is_some_and(|ch| !ch.is_whitespace())
        && chars.next().is_some_and(char::is_alphanumeric)
}

/// A character that ends a path segment in running text.
fn is_token_boundary_in_path(ch: char) -> bool {
    is_token_boundary(ch) || matches!(ch, '|' | '\\')
}

/// `…/{name}`: a closed template right before the prefix. `${NAME}` is a shell variable, so what
/// follows it is a real path.
fn ends_with_template(before: &str) -> bool {
    before.strip_suffix('}').is_some_and(|open| {
        open.rsplit_once('{')
            .is_some_and(|(head, name)| is_template_name(name) && head.ends_with('/'))
    })
}

/// `{name}`, `<name>` or `:name` at the start of `rest`.
fn is_template_segment(rest: &str) -> bool {
    let closed = |open: char, close: char| {
        rest.strip_prefix(open)
            .and_then(|tail| tail.split_once(close))
            .is_some_and(|(name, _)| is_template_name(name))
    };
    closed('{', '}')
        || closed('<', '>')
        || rest
            .strip_prefix(':')
            .is_some_and(|tail| tail.starts_with(|ch: char| ch.is_ascii_alphabetic()))
}

fn is_template_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// `C:\Users\…` / `C:\Documents and Settings\…` — a Windows profile path.
fn has_windows_profile_path(lower: &str) -> bool {
    lower.contains(":\\users\\") || lower.contains(":\\documents and settings\\")
}

/// The declared-code refusal for a host-identity finding. Names the shape found
/// and the material class; never echoes the refused value.
fn host_identity_refusal(shape: &str, class: &str) -> String {
    format!("INVALID_ARGUMENT: persistence privacy policy rejected {shape} in {class}")
}

/// Caller-attested material values: refuse host identity, admit `@` and `\`.
pub(super) fn validate_attested_text(value: &str) -> Result<(), String> {
    let lower = value.to_ascii_lowercase();
    let shape = if lower.contains("file://") {
        "a local file URI"
    } else if has_host_path_anywhere(value, &lower) || has_windows_profile_path(&lower) {
        "a host path"
    } else if has_email(value) {
        "an e-mail address"
    } else {
        return Ok(());
    };
    Err(host_identity_refusal(shape, "attested material"))
}

pub(super) fn validate_repository_text(value: &str) -> Result<(), String> {
    let lower = value.to_ascii_lowercase();
    let host_path = HOST_PATH_PREFIXES.iter().any(|prefix| {
        lower.starts_with(prefix) && !(*prefix == USERS_PREFIX && is_users_route(value, 0))
    });
    if host_path || lower.contains("file://") || has_email(value) {
        return Err(host_identity_refusal("host identity", "repository content"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_content_keeps_code_and_relative_paths() {
        let rule = MaterialClass::RepositorySnapshot.value_rule();
        for value in [
            "@dataclass",
            "@app.route",
            "app/home/views.py",
            "src/users/model.py",
            "a\\b",
        ] {
            assert!(rule(value).is_ok(), "{value} is repository content");
        }
    }

    #[test]
    fn repository_content_still_refuses_host_identity() {
        let rule = MaterialClass::RepositorySnapshot.value_rule();
        for value in [
            "/home/alice/src/x.py",
            "/Users/bob",
            "file:///etc/passwd",
            "mail dev@example.com now",
        ] {
            assert!(rule(value).is_err(), "{value} carries host identity");
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R043.7
    #[test]
    fn attested_material_admits_ordinary_document_text() {
        let rule = MaterialClass::Attested.value_rule();
        for value in [
            "@dataclass",
            "ping @alice in the channel",
            "a @ b",
            "pin pkg@1.2.3",
            "\\frac{a}{b} and \\alpha",
            "C:\\Program Files\\Tool",
            "line one\\nline two",
            "app/home/views.py",
            "see src/users/model.py",
        ] {
            assert!(rule(value).is_ok(), "{value} is ordinary document text");
        }
        assert!(MaterialClass::default().is_attested());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R043.7
    #[test]
    fn attested_material_still_refuses_host_identity() {
        let rule = MaterialClass::Attested.value_rule();
        for value in [
            "/home/person/notes.md",
            "notes live at /home/person/x",
            "path=/Users/person",
            "open file:///etc/hosts",
            "C:\\Users\\person\\Desktop",
            "mail dev@example.com now",
            "write to dev@example.com.",
        ] {
            assert!(rule(value).is_err(), "{value} carries host identity");
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R043.7
    #[test]
    fn an_interface_route_is_not_a_home_directory() {
        let attested = MaterialClass::Attested.value_rule();
        for value in [
            "/users/{id}",
            "Path: /users/{account_id}/manage/email\nMethod: PUT",
            "GET /scim/directory/{directoryId}/Users/{userId}",
            "/v1/orgs/{org_id}/users/account",
            "read first (GET /users/:id); then",
            &format!("GET {USERS_PREFIX}-/email/confirm/"),
            "POST /users/",
            "DELETE /users/<user_name>/",
            "| Call GET /users/person |",
        ] {
            assert!(attested(value).is_ok(), "{value} is a route");
        }
        assert!(MaterialClass::RepositorySnapshot.value_rule()("/users/{id}").is_ok());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R043.7
    #[test]
    fn a_home_directory_beside_a_route_shape_is_still_refused() {
        let attested = MaterialClass::Attested.value_rule();
        for value in [
            "/Users/bob",
            "/users/bob/{project}",
            "${PREFIX}/Users/bob/x",
            "{prefix}/Users/bob/x",
            "/users/{id} and /Users/bob/x",
            "/Users/{bob,alice}/x",
            "/Users/\"bob\"/x",
            "copy to /Users/bob",
            "Get /Users/bob/notes",
            "TARGET /Users/bob",
            "GET /home/bob",
            "/home/{user}/x",
            "/orgs/{id}/home/bob",
            "/mnt/{volume}",
            "/root/x",
        ] {
            assert!(attested(value).is_err(), "{value} carries a host path");
        }
        assert!(MaterialClass::RepositorySnapshot.value_rule()("/Users/bob").is_err());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R043.8
    #[test]
    fn host_identity_refusals_are_coded_and_do_not_echo_the_value() {
        let address = "dev@example.com";
        for err in [
            MaterialClass::Attested.value_rule()(address).unwrap_err(),
            MaterialClass::RepositorySnapshot.value_rule()(address).unwrap_err(),
        ] {
            let (code, detail) = err.split_once(": ").unwrap();
            assert!(
                medulla_protocol_types_result_contract::error_registry::declared_error_code(code),
                "{err}"
            );
            assert!(!detail.contains(address), "{err}");
        }
    }
}
