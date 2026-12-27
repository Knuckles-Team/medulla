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

use medulla_types_contract::contract::Digest256;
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
/// Sentence punctuation after the domain (`dev@vendor.net.`) is ignored. A domain that is
/// reserved for documentation belongs to nobody, and `icon@2x.png` is a file name.
fn is_email_token(token: &str) -> bool {
    token.split_once('@').is_some_and(|(local, domain)| {
        let domain = domain.trim_end_matches(['.', ',', ':', ';', '!', '?']);
        let dotted = domain.contains('.') && !domain.starts_with('.');
        let tld = domain.rsplit('.').next().unwrap_or_default();
        let alphabetic_tld = tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic());
        !local.is_empty()
            && dotted
            && alphabetic_tld
            && !is_reserved_domain(domain)
            && !is_image_scale(domain)
    })
}

/// The domains the standards set aside for documentation and tests.
const RESERVED_DOMAINS: &[&str] = &["example.com", "example.net", "example.org"];

/// The top-level labels the standards set aside for documentation and tests.
const RESERVED_ENDINGS: &[&str] = &["example", "invalid", "localhost", "test"];

/// The endings of an image file that has variants for denser screens.
const IMAGE_ENDINGS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "svg", "bmp", "tiff",
];

/// Whether the whole of `domain` is one of the reserved domains, or its last label is one of the
/// reserved ones. Anything that is no plain host name is not.
fn is_reserved_domain(domain: &str) -> bool {
    let is = |known: &&str, found: &str| found.eq_ignore_ascii_case(known);
    let mut labels = domain.split('.');
    let host = labels.all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    });
    let last = domain.rsplit('.').next().unwrap_or_default();
    host && (RESERVED_DOMAINS.iter().any(|known| is(known, domain))
        || RESERVED_ENDINGS.iter().any(|known| is(known, last)))
}

/// `2x.png`: digits, an `x`, a dot and an image ending, and nothing else.
fn is_image_scale(domain: &str) -> bool {
    domain.split_once('.').is_some_and(|(scale, ending)| {
        let digits = scale.strip_suffix('x').unwrap_or_default();
        !digits.is_empty()
            && digits.bytes().all(|byte| byte.is_ascii_digit())
            && IMAGE_ENDINGS
                .iter()
                .any(|known| ending.eq_ignore_ascii_case(known))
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

/// What stands in a stored text where host identity stood.
pub const REDACTED_HOST_IDENTITY: &str = "[redacted: host identity]";

/// `value` as the attested rule admits it, or `None` when it admits it as it is. Each token that
/// names a host path, a file URI or an address is replaced; when a finding spans tokens, the
/// whole text is.
pub fn redacted_attested_text(value: &str) -> Option<String> {
    if validate_attested_text(value).is_ok() {
        return None;
    }
    let mut text = String::with_capacity(value.len());
    for piece in value.split_inclusive(is_token_boundary) {
        let token = piece.trim_end_matches(is_token_boundary);
        let kept = validate_attested_text(token).is_ok();
        text.push_str(if kept { token } else { REDACTED_HOST_IDENTITY });
        text.push_str(&piece[token.len()..]);
    }
    if validate_attested_text(&text).is_err() {
        text = REDACTED_HOST_IDENTITY.to_string();
    }
    Some(text)
}

/// `address` without what can hold a secret: the user of its host, and the values of its query and
/// of its fragment. A value that is a placeholder of a template (`{id}`) stays, and so does a text that is no address. Every place that
/// shows or stores an address a connector published takes it from here.
pub fn shown_address(text: &str) -> String {
    // Each address of a longer text, which stays as it is around them.
    let words = text.split_inclusive(char::is_whitespace);
    words.map(shown_word).collect()
}

fn shown_word(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.to_string();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let mut shown = format!("{scheme}://{host}");
    let from = tail.find(['?', '#']).unwrap_or(tail.len());
    shown.push_str(&tail[..from]);
    for part in tail[from..].split_inclusive(['&', '?', '#', ';']) {
        let end = part.trim_end_matches(['&', '?', '#', ';']);
        match end.split_once('=') {
            Some((key, value)) if !(value.starts_with('{') && value.ends_with('}')) => {
                shown.push_str(key);
                shown.push('=');
            }
            _ => shown.push_str(end),
        }
        shown.push_str(&part[end.len()..]);
    }
    shown
}

/// Whether a node may be called by `name`, the name or address of something a connector
/// published: it holds no host identity and nothing [`shown_address`] leaves out, as it stands and
/// with its percent-encoded characters read. Asked of the raw name, before a node id encodes it.
pub fn names_a_node(name: &str) -> bool {
    let mut read = name.to_string();
    // Each round reads one layer of encoding, and a name without any ends it.
    for _ in 0..4 {
        // An address has no space, so what stands behind one could be a part of a secret.
        let broken = read.contains("://") && read.contains(char::is_whitespace);
        if broken || validate_attested_text(&read).is_err() || shown_address(&read) != read {
            return false;
        }
        // An encoded path of a host stands behind the separator of the address.
        let own = read.find("://").map_or(0, |at| at + 3);
        let mut inner = read[own..].match_indices("//");
        if inner.any(|(at, _)| validate_attested_text(&read[own + at + 1..]).is_err()) {
            return false;
        }
        let next = percent_decoded(&read);
        if next == read {
            return true;
        }
        read = next;
    }
    false
}

/// What the id of a node calls something a connector published as `entry` under the address
/// `name`: the name itself, or, for one no node may be called by, a digest. The digest is made of
/// what is left of both without the user and the query values of an address, so nobody can try
/// secrets against it; `entry` keeps apart two addresses that differ in nothing else.
pub fn asset_name(name: &str, entry: &str) -> String {
    if names_a_node(name) {
        return name.to_string();
    }
    let said = format!("{}\0{}", without_secrets(name), without_secrets(entry));
    format!("sha256-{}", Digest256::sha256(said.as_bytes()).to_hex())
}

/// `text` as it reads decoded, without what [`shown_address`] leaves out. Of an address with a
/// space only the scheme is left: what stands behind the space could be a part of a secret.
fn without_secrets(text: &str) -> String {
    let mut read = text.to_string();
    loop {
        let next = percent_decoded(&read);
        // Decoding only ever shortens a text.
        if next.len() >= read.len() {
            break;
        }
        read = next;
    }
    match read.split_once("://") {
        Some((scheme, _)) if read.contains(char::is_whitespace) => scheme.to_string(),
        _ => shown_address(&read),
    }
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut read = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let digits = text.get(at + 1..at + 3).filter(|_| bytes[at] == b'%');
        match digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            Some(byte) => {
                read.push(byte);
                at += 3;
            }
            None => {
                read.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&read).into_owned()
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

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn an_address_is_shown_without_its_secrets() {
        for (address, shown) in [
            ("data://demo/orders", "data://demo/orders"),
            ("https://user:secret@host.org/a", "https://host.org/a"), // sanitizer:ignore synthetic
            ("https://a@b:pw@host.org", "https://host.org"),
            (
                "https://h/a?token=x&page={page}",
                "https://h/a?token=&page={page}",
            ),
            ("https://h/a{?q,limit}", "https://h/a{?q,limit}"),
            ("https://h/a#access_token=x", "https://h/a#access_token="),
            ("list a@b", "list a@b"),
            ("Why? a=b & c", "Why? a=b & c"),
        ] {
            assert_eq!(shown_address(address), shown);
            assert_eq!(names_a_node(address), address == shown, "{address}");
        }
    }

    /// Whatever the secret is, the digest is the same, so it tells nothing about it.
    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn no_digest_is_made_of_a_secret() {
        for secret in ["a", "b", "p w", "%2541"] {
            for (address, shown) in [
                (
                    format!("https://ann:{secret}@host.example/a"),
                    "https://ann:x@host.example/a",
                ),
                (format!("https://host/a?t={secret}"), "https://host/a?t=x"),
                (
                    format!("https%3A%2F%2Fu%3A{secret}%40host"),
                    "https%3A%2F%2Fu%3Ax%40host",
                ),
            ] {
                let of = |entry: &str| asset_name(&address, entry);
                assert!(of("orders").starts_with("sha256-"), "{address}");
                assert_ne!(of("orders"), of("refunds"));
                if !secret.contains(' ') {
                    assert_eq!(of("orders"), asset_name(shown, "orders"));
                }
            }
        }
        assert_eq!(asset_name("data://demo/a", "orders"), "data://demo/a");
        assert_ne!(
            asset_name("/home/user/a", "a"),
            asset_name("/home/user/b", "a")
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn an_encoded_name_is_judged_by_what_it_says() {
        for name in [
            "file:///srv/a",
            "data://x/%2Fhome%2Fperson%2Fa",
            "%252Fhome%252Fperson",
            "https%3A%2F%2Fuser%3Apw%40host.org",
            "mail%20dev%40vendor.net",
            "https://user:p w@host",
        ] {
            assert!(!names_a_node(name), "{name}");
        }
        for name in [
            "list orders",
            "100% sure",
            "%zz",
            "a%20b",
            "é%C3%A9",
            "ts/get@2",
        ] {
            assert!(names_a_node(name), "{name}");
        }
    }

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
            "mail dev@vendor.net now",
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
            "mail dev@vendor.net now",
            "write to dev@vendor.net.",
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

    // spec: MEDULLA-DURABLE-KERNEL-R043.7
    #[test]
    fn a_reserved_domain_and_an_image_scale_are_no_address() {
        for class in [MaterialClass::Attested, MaterialClass::RepositorySnapshot] {
            for value in [
                "an address (`ada@example.org`) or a domain (`@example.org`)",
                "dev@example.com",
                "DEV@Example.NET.",
                "a@shop.example",
                "a@mail.vendor.invalid",
                "a@host.test, b@host.localhost",
                "layers named \"200% foo@2x.png\", \"icon@10x.JPG\"",
            ] {
                assert!(class.value_rule()(value).is_ok(), "{value} names nobody");
            }
            for value in [
                "dev@vendor.net",
                "a@example.org.attacker.net",
                "a@evil-example.org",
                "a@notexample.com",
                "a@mail.example.org",
                "a@example.de",
                "a@test.vendor.net",
                "a@example.invalid.vendor.net",
                "a@b@example.org",
                "a@x_y.test",
                "a@x..test",
                "foo@2x.png.vendor.net",
                "foo@x.png",
                "foo@2y.png",
                "foo@a2x.png",
                "foo@2x.com",
                "foo@2x.a.png",
                "a@example.org dev@vendor.net",
            ] {
                assert!(class.value_rule()(value).is_err(), "{value} is an address");
            }
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R043.7
    #[test]
    fn a_redacted_text_keeps_everything_but_the_finding() {
        let mark = REDACTED_HOST_IDENTITY;
        assert_eq!(redacted_attested_text("ping @alice, a @ b"), None);
        for (value, stored) in [
            (
                "write to <dev@vendor.net>, or call",
                format!("write to <{mark}>, or call"),
            ),
            ("dev@vendor.net", mark.to_string()),
            (
                "see /home/person/x and\nfile:///etc/hosts",
                format!("see {mark} and\n{mark}"),
            ),
            // The path goes on after a blank, so no single token is the finding.
            ("C:\\Documents and Settings\\person", mark.to_string()),
        ] {
            let redacted = redacted_attested_text(value).unwrap();
            assert_eq!(redacted, stored);
            assert_eq!(redacted_attested_text(&redacted), None, "{redacted}");
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R043.8
    #[test]
    fn host_identity_refusals_are_coded_and_do_not_echo_the_value() {
        let address = "dev@vendor.net";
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
