//! The identity store's cryptography, all at the request boundary:
//! argon2id for passwords, domain-separated SHA-256 for high-entropy tokens,
//! sealing of TOTP secrets, and RFC 6238 TOTP verification under its hash
//! variants (SHA-1 default, SHA-256 and SHA-512).
//!
//! Nothing here keeps a secret: every function takes the plaintext by
//! reference and returns a hash, a verdict or a sealed blob.

use std::sync::OnceLock;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256, Sha512};

/// argon2id parameters (§3.3): 64 MiB, 3 passes, 1 lane. Tests use a small
/// cost so the suite stays fast; the verdicts are identical.
#[cfg(not(any(test, feature = "test-support")))]
const COST: (u32, u32, u32) = (64 * 1024, 3, 1);
#[cfg(any(test, feature = "test-support"))]
const COST: (u32, u32, u32) = (1024, 1, 1);

fn hasher() -> Result<Argon2<'static>, String> {
    let (memory_kib, passes, lanes) = COST;
    let params = Params::new(memory_kib, passes, lanes, None).map_err(|error| error.to_string())?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

/// The argon2id PHC string of `password` under a fresh random salt.
pub fn hash_password(password: &str) -> Result<String, String> {
    let mut salt = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut salt);
    let salt = SaltString::encode_b64(&salt).map_err(|error| error.to_string())?;
    hasher()?
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| error.to_string())
}

/// A fixed hash verified against when the username is unknown, so a sign-in
/// costs the same whether or not the account exists.
fn dummy_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| hash_password("medulla-identity-dummy-password").unwrap_or_default())
}

/// Whether `candidate` matches `stored` (or the dummy hash when `None`, which
/// never matches). An unparseable stored hash never matches.
pub fn verify_password(candidate: &str, stored: Option<&str>) -> bool {
    let Ok(hasher) = hasher() else {
        return false;
    };
    let target = stored.unwrap_or_else(|| dummy_hash());
    let verified = PasswordHash::new(target)
        .map(|parsed| {
            hasher
                .verify_password(candidate.as_bytes(), &parsed)
                .is_ok()
        })
        .unwrap_or(false);
    verified && stored.is_some()
}

/// Whether a stored hash uses other parameters than the current cost (and
/// should be replaced on the next successful sign-in).
pub fn is_stale(stored: &str) -> bool {
    let (memory_kib, passes, lanes) = COST;
    let current = PasswordHash::new(stored)
        .ok()
        .and_then(|parsed| Params::try_from(&parsed).ok())
        .map(|params| (params.m_cost(), params.t_cost(), params.p_cost()));
    current != Some((memory_kib, passes, lanes))
}

/// The stored hash of a high-entropy token (a session id, a one-time token,
/// an API-key secret, a recovery code).
pub fn token_hash(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"eg/identity-token/v1\0");
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

/// Where a sealed TOTP secret's key came from.
const SEALED_AT_REST: &str = "k1:";
const SEALED_SERVICE: &str = "s1:";

type KeySource = (medulla_kernel::crypto::ValueCipher, &'static str);

/// The configured data key, else a key derived from the service secret
/// (MFA is optional for everyone, so it must not depend on at-rest
/// encryption being configured).
fn key_source(
    at_rest: Option<medulla_kernel::crypto::ValueCipher>,
    service_secret: &str,
) -> KeySource {
    if let Some(cipher) = at_rest {
        return (cipher, SEALED_AT_REST);
    }
    let mut material = b"eg/identity/mfa-seal/v1\0".to_vec();
    material.extend_from_slice(service_secret.as_bytes());
    (
        medulla_kernel::crypto::ValueCipher::from_key_material(&material),
        SEALED_SERVICE,
    )
}

fn configured_key_source(service_secret: &str) -> Result<KeySource, String> {
    Ok(key_source(
        medulla_kernel::crypto::ValueCipher::from_env_checked()?,
        service_secret,
    ))
}

fn seal_with((cipher, tag): &KeySource, secret: &[u8]) -> String {
    format!("{tag}{}", hex::encode(cipher.seal(secret)))
}

fn unseal_with((cipher, tag): &KeySource, sealed: &str) -> Result<Vec<u8>, String> {
    let body = sealed
        .strip_prefix(*tag)
        .ok_or("the sealed secret was sealed under another key source")?;
    let bytes = hex::decode(body).map_err(|error| error.to_string())?;
    cipher.unseal(&bytes)
}

pub fn seal(secret: &[u8], service_secret: &str) -> Result<String, String> {
    Ok(seal_with(&configured_key_source(service_secret)?, secret))
}

pub fn unseal(sealed: &str, service_secret: &str) -> Result<Vec<u8>, String> {
    unseal_with(&configured_key_source(service_secret)?, sealed)
}

/// Decode an RFC 4648 base32 secret (no padding, case-insensitive).
pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut bits: u64 = 0;
    let mut width = 0u32;
    let mut out = Vec::new();
    for character in text.trim_end_matches('=').bytes() {
        let value = ALPHABET
            .iter()
            .position(|symbol| *symbol == character.to_ascii_uppercase())?;
        bits = (bits << 5) | value as u64;
        width += 5;
        if width >= 8 {
            width -= 8;
            out.push((bits >> width) as u8);
            bits &= (1 << width) - 1;
        }
    }
    Some(out)
}

/// RFC 4648 base32 (no padding, upper case) of `bytes`.
pub fn base32_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::with_capacity(bytes.len() * 8 / 5 + 1);
    let mut bits: u32 = 0;
    let mut width = 0u32;
    for byte in bytes {
        bits = (bits << 8) | u32::from(*byte);
        width += 8;
        while width >= 5 {
            width -= 5;
            out.push(char::from(ALPHABET[((bits >> width) & 0x1f) as usize]));
        }
        bits &= (1 << width) - 1;
    }
    if width > 0 {
        out.push(char::from(
            ALPHABET[((bits << (5 - width)) & 0x1f) as usize],
        ));
    }
    out
}

/// A fresh 160-bit TOTP secret (RFC 4226 section 4).
pub fn new_totp_secret() -> Vec<u8> {
    let mut secret = vec![0u8; 20];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut secret);
    secret
}

/// Percent-encode `text` for one `otpauth://` URI component.
fn uri_component(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// The `otpauth://totp` provisioning URI of `secret_base32` for `account` under `issuer`,
/// carrying the `algorithm=` label of `variant` (MEDULLA-IDENTITY-R707.1).
pub fn provisioning_uri(
    secret_base32: &str,
    issuer: &str,
    account: &str,
    variant: TotpVariant,
) -> String {
    let (issuer, account) = (uri_component(issuer), uri_component(account));
    format!(
        "otpauth://totp/{issuer}:{account}?secret={secret_base32}&issuer={issuer}\
         &algorithm={algorithm}&digits=6&period={STEP_SECS}",
        algorithm = variant.algorithm_label()
    )
}

/// The RFC 6238 hash a TOTP secret is verified with
/// (MEDULLA-IDENTITY-R707.1). `Sha1` is the RFC 6238 default; SHA-256 and
/// SHA-512 exist for seed interoperability with authenticator apps that
/// provision a SHA-2 hash. The stored record names the variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpVariant {
    Sha1,
    Sha256,
    Sha512,
}

impl TotpVariant {
    /// The `algorithm=` label of `variant` in an `otpauth://` URI.
    pub fn algorithm_label(self) -> &'static str {
        match self {
            TotpVariant::Sha1 => "SHA1",
            TotpVariant::Sha256 => "SHA256",
            TotpVariant::Sha512 => "SHA512",
        }
    }

    /// The variant a stored record name resolves to. A name outside the known
    /// set is `None`: verification matches no code with it, so an unknown
    /// record answers like a wrong code and is no oracle.
    pub fn from_stored(name: &str) -> Option<Self> {
        match name {
            "sha1" => Some(TotpVariant::Sha1),
            "sha256" => Some(TotpVariant::Sha256),
            "sha512" => Some(TotpVariant::Sha512),
            _ => None,
        }
    }

    /// The variant of a stored record name: the absent name (a record written
    /// before MEDULLA-IDENTITY-R707.1, or an enrolment that named none) is
    /// the RFC 6238 default SHA-1; an unknown name is `None`.
    pub fn from_stored_name(name: Option<&str>) -> Option<Self> {
        match name {
            None => Some(TotpVariant::Sha1),
            Some(name) => TotpVariant::from_stored(name),
        }
    }
}

/// RFC 6238 step length.
const STEP_SECS: u64 = 30;

/// The 6-digit RFC 4226 code of `secret` at `step` under `variant`. The
/// comparison stays the integer compare of the truncated value; no
/// early-exit byte compare of the candidate exists (MEDULLA-IDENTITY-R707.1).
fn hotp(secret: &[u8], step: u64, variant: TotpVariant) -> Option<u32> {
    let digest = match variant {
        TotpVariant::Sha1 => {
            let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret).ok()?;
            mac.update(&step.to_be_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        TotpVariant::Sha256 => {
            let mut mac = Hmac::<Sha256>::new_from_slice(secret).ok()?;
            mac.update(&step.to_be_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        TotpVariant::Sha512 => {
            let mut mac = Hmac::<Sha512>::new_from_slice(secret).ok()?;
            mac.update(&step.to_be_bytes());
            mac.finalize().into_bytes().to_vec()
        }
    };
    let offset = usize::from(digest[digest.len() - 1] & 0x0f);
    let window: [u8; 4] = digest.get(offset..offset + 4)?.try_into().ok()?;
    Some((u32::from_be_bytes(window) & 0x7fff_ffff) % 1_000_000)
}

/// The step (±1 around `now_secs`) whose code is `code` under `variant`, if any.
pub fn totp_step(secret: &[u8], code: &str, now_secs: u64, variant: TotpVariant) -> Option<u64> {
    let valid = code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit());
    let wanted: u32 = code.parse().ok().filter(|_| valid)?;
    let now_step = now_secs / STEP_SECS;
    [now_step.saturating_sub(1), now_step, now_step + 1]
        .into_iter()
        .find(|step| hotp(secret, *step, variant) == Some(wanted))
}

/// Generate a code for boundary regression fixtures using the RFC-tested primitive.
#[cfg(any(test, feature = "test-support"))]
pub fn totp_code_for_test(secret: &[u8], now_secs: u64, variant: TotpVariant) -> String {
    format!(
        "{:06}",
        hotp(secret, now_secs / STEP_SECS, variant).expect("valid test HMAC key")
    )
}

#[cfg(test)]
mod tests;
