//! What the free settings of an identity provider may hold (MEDULLA-IDENTITY-R765.14).
//!
//! `config_json` is shown to everybody who reads the directory: in the list of providers, in the
//! SQL relations and in the SQL dump. A secret belongs in the secrets backend and is named by
//! `secret_ref`, so a setting that holds one is refused by the name of its field. The value is
//! never repeated.

use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};

/// Words that name a secret, compared without case, `_`, `-`, `.` and spaces.
const SECRET_WORDS: [&str; 8] = [
    "secret",
    "password",
    "passwd",
    "passphrase",
    "privatekey",
    "apikey",
    "accesskey",
    "credential",
];
/// Words that name a secret at the end of a name: `access_token`, not `token_endpoint`.
const SECRET_ENDINGS: [&str; 3] = ["token", "pwd", "bindpw"];
/// The name shown for a value that stands under no field.
const NO_FIELD: &str = "config_json";

/// The first field of the JSON object `settings` that holds a secret: one whose name says so,
/// or a text with a user in a URL or a private key. Nested objects, lists and a name that is
/// given twice are read too. `Err` when `settings` is not one JSON object.
pub fn secret_field(settings: &str) -> Result<Option<String>, serde_json::Error> {
    let mut reader = serde_json::Deserializer::from_str(settings);
    let found = reader.deserialize_map(Settings)?;
    reader.end()?;
    Ok(found)
}

/// Whether `name` names a secret and not a reference to one.
fn names_a_secret(name: &str) -> bool {
    let plain: String = name
        .chars()
        .filter(|c| !matches!(c, '_' | '-' | '.' | ' '))
        .flat_map(char::to_lowercase)
        .collect();
    !plain.ends_with("ref")
        && (SECRET_WORDS.iter().any(|word| plain.contains(word))
            || SECRET_ENDINGS.iter().any(|word| plain.ends_with(word)))
}

/// Whether `text` carries a secret under any name: a URL with a user, or a private key.
fn holds_a_secret(text: &str) -> bool {
    let user_in_url = text.split("://").skip(1).any(|rest| {
        rest.split(['/', '?', '#', '\\'])
            .next()
            .is_some_and(|authority| authority.contains('@'))
    });
    user_in_url || (text.contains("-----BEGIN") && text.contains("PRIVATE KEY"))
}

/// The settings object itself.
struct Settings;

impl<'de> Visitor<'de> for Settings {
    type Value = Option<String>;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("one JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        fields(map, false)
    }
}

/// The value of the field `name`; `secret` when that name, or one above it, names a secret.
struct Field<'a> {
    name: &'a str,
    secret: bool,
}

impl Field<'_> {
    fn found(&self, secret: bool) -> Option<String> {
        (self.secret || secret).then(|| self.name.to_string())
    }
}

/// The first field with a secret among the fields of one object. Every field is read, so the
/// text is known to be JSON.
fn fields<'de, A: MapAccess<'de>>(mut map: A, secret: bool) -> Result<Option<String>, A::Error> {
    let mut found = None;
    while let Some(name) = map.next_key::<String>()? {
        let field = Field {
            name: &name,
            secret: secret || names_a_secret(&name),
        };
        let here = map.next_value_seed(field)?;
        found = found.or(here);
    }
    Ok(found)
}

impl<'de> DeserializeSeed<'de> for Field<'_> {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, value: D) -> Result<Self::Value, D::Error> {
        value.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Field<'_> {
    type Value = Option<String>;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a JSON value")
    }

    fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_bool<E: Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_i64<E: Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(self.found(false))
    }

    fn visit_u64<E: Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(self.found(false))
    }

    fn visit_f64<E: Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(self.found(false))
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<Self::Value, E> {
        Ok(self
            .found(holds_a_secret(text))
            .filter(|_| !text.is_empty()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Self::Value, A::Error> {
        let mut found = None;
        while let Some(here) = list.next_element_seed(Field { ..self })? {
            found = found.or(here);
        }
        Ok(found)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        fields(map, self.secret)
    }
}

/// The refusal of settings whose field `name` holds a secret; it says what to do instead.
pub fn secret_field_refusal(name: &str) -> String {
    let shown: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    let field = if shown.is_empty() { NO_FIELD } else { &shown };
    format!(
        "{}: the provider setting `{field}` holds a secret; keep it in the secrets backend and \
         name it in secret_ref",
        super::IdentityRefusal::InvalidRequest.as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R765.14
    #[test]
    fn a_setting_that_holds_a_secret_is_named() {
        for (settings, field) in [
            (r#"{"client_secret": "a"}"#, "client_secret"),
            (r#"{"Client-Secret": "a"}"#, "Client-Secret"),
            (r#"{"bind": {"passWord": "a"}}"#, "passWord"),
            (r#"{"keys": [{"private.key": "a"}]}"#, "private.key"),
            (r#"{"credentials": {"value": "a"}}"#, "value"),
            (r#"{"access_token": ["a"]}"#, "access_token"),
            (r#"{"password": 123456}"#, "password"),
            (r#"{"secret": "a", "secret": null}"#, "secret"),
            (
                concat!(r#"{"issuer": "https://me:"#, r#"pw@host/x"}"#),
                "issuer",
            ),
            (r#"{"urls": ["ldaps://cn@host"]}"#, "urls"),
            (r#"{"x": "-----BEGIN RSA PRIVATE KEY-----"}"#, "x"), // sanitizer:ignore - synthetic PEM header without a key, the input under test
        ] {
            let found = secret_field(settings).expect(settings);
            assert_eq!(found.as_deref(), Some(field), "{settings}");
        }
    }

    // spec: MEDULLA-IDENTITY-R765.14
    #[test]
    fn a_setting_without_a_secret_is_taken() {
        for settings in [
            "{}",
            r#"{"issuer": "https://people.example/realms/a", "client_id": "x"}"#,
            r#"{"provisioner": "svc:robot"}"#,
            r#"{"token_endpoint": "https://a/token", "token_endpoint_auth_method": "post"}"#,
            r#"{"client_secret_ref": "vault://a/b", "password": null, "password_login": false}"#,
            r#"{"contact": "help@people.example", "jwks": "https://a/keys?for=b@c"}"#,
        ] {
            assert_eq!(secret_field(settings).expect(settings), None, "{settings}");
        }
        for broken in ["", "[]", "\"a\"", "{", r#"{"a": 1} {}"#] {
            assert!(secret_field(broken).is_err(), "{broken}");
        }
    }

    // spec: MEDULLA-IDENTITY-R765.14
    #[test]
    fn the_refusal_names_the_field_and_no_value() {
        let settings = r#"{"client_secret": "hunter2"}"#;
        let field = secret_field(settings).unwrap().unwrap();
        let refusal = secret_field_refusal(&field);
        assert!(refusal.starts_with("IDENTITY_INVALID: "));
        assert!(refusal.contains("`client_secret`") && !refusal.contains("hunter2"));
    }
}
