use super::*;

#[test]
fn a_password_verifies_against_its_own_hash_and_nothing_else() {
    let hash = hash_password("correct horse battery staple").unwrap();
    assert!(hash.starts_with("$argon2id$"));
    assert!(verify_password("correct horse battery staple", Some(&hash)));
    assert!(!verify_password(
        "correct horse battery stapler",
        Some(&hash)
    ));
    assert!(
        !verify_password("correct horse battery staple", None),
        "the dummy never matches"
    );
    assert!(!verify_password("x", Some("not-a-phc-string")));
    assert_ne!(
        hash,
        hash_password("correct horse battery staple").unwrap(),
        "fresh salt"
    );
}

#[test]
fn a_hash_under_other_parameters_is_stale() {
    let hash = hash_password("pw-under-current-cost").unwrap();
    assert!(!is_stale(&hash));
    let old = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$RdescudvJCsgt3ub+b+dWRWJTmaaJObG";
    assert!(is_stale(old));
}

#[test]
fn rfc_6238_vector_and_the_one_step_window() {
    let secret = base32_decode("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap();
    assert_eq!(secret, b"12345678901234567890");
    assert_eq!(
        hotp(&secret, 1, TotpVariant::Sha1),
        Some(287_082),
        "RFC 6238 T=59 (8-digit 94287082)"
    );
    assert_eq!(totp_step(&secret, "287082", 59, TotpVariant::Sha1), Some(1));
    assert_eq!(
        totp_step(&secret, "287082", 59 + 30, TotpVariant::Sha1),
        Some(1),
        "one step late is accepted"
    );
    assert_eq!(
        totp_step(&secret, "287082", 59 + 90, TotpVariant::Sha1),
        None,
        "three steps late is not"
    );
    assert_eq!(totp_step(&secret, "28708", 59, TotpVariant::Sha1), None);
    assert_eq!(totp_step(&secret, "abcdef", 59, TotpVariant::Sha1), None);
}

// spec: MEDULLA-IDENTITY-R707.1
#[test]
fn totp_verifies_the_sha1_sha256_and_sha512_variants() {
    // The RFC 6238 Appendix B vectors at T=59 (step 1), each under the key
    // length of its hash. The 6-digit code is the RFC's 8-digit value modulo
    // 10^6, because 10^6 divides 10^8.
    let sha1 = base32_decode("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap();
    assert_eq!(sha1, b"12345678901234567890");
    assert_eq!(hotp(&sha1, 1, TotpVariant::Sha1), Some(287_082));
    let sha256 = b"12345678901234567890123456789012";
    assert_eq!(hotp(sha256, 1, TotpVariant::Sha256), Some(119_246));
    let sha512 = b"1234567890123456789012345678901234567890123456789012345678901234";
    assert_eq!(hotp(sha512, 1, TotpVariant::Sha512), Some(693_936));

    // Every variant verifies its own code in the ±1 step window and never
    // the code of another variant.
    for (secret, variant) in [
        (sha1.as_slice(), TotpVariant::Sha1),
        (sha256.as_slice(), TotpVariant::Sha256),
        (sha512.as_slice(), TotpVariant::Sha512),
    ] {
        let code = totp_code_for_test(secret, 59, variant);
        assert_eq!(totp_step(secret, &code, 59, variant), Some(1));
        assert_eq!(
            totp_step(secret, &code, 59 + 30, variant),
            Some(1),
            "one step late is accepted"
        );
        assert_eq!(
            totp_step(secret, &code, 59 + 90, variant),
            None,
            "three steps late is not"
        );
        for other in [TotpVariant::Sha1, TotpVariant::Sha256, TotpVariant::Sha512] {
            if other != variant {
                let foreign = totp_code_for_test(secret, 59, other);
                assert_eq!(
                    totp_step(secret, &foreign, 59, variant),
                    None,
                    "the variants do not cross"
                );
            }
        }
    }

    // The provisioning URI carries the algorithm label of the variant.
    let uri = provisioning_uri("GEZDGNBVGY3TQOJQ", "medulla", "alice", TotpVariant::Sha512);
    assert!(uri.contains("algorithm=SHA512"), "{uri}");
}

// spec: MEDULLA-IDENTITY-R707.1
#[test]
fn an_unknown_hash_variant_is_refused_and_never_verifies() {
    // The known set is closed: another hash, a case variant, a padded name
    // and an empty name resolve to no variant.
    assert!(TotpVariant::from_stored("sha384").is_none());
    assert!(TotpVariant::from_stored("SHA256").is_none());
    assert!(TotpVariant::from_stored("sha256 ").is_none());
    assert!(TotpVariant::from_stored("").is_none());
    assert!(TotpVariant::from_stored("md5").is_none());
    // The absent name is the RFC 6238 default, not a refusal.
    assert_eq!(TotpVariant::from_stored_name(None), Some(TotpVariant::Sha1));
    assert_eq!(
        TotpVariant::from_stored_name(Some("sha256")),
        Some(TotpVariant::Sha256)
    );
    assert!(TotpVariant::from_stored_name(Some("sha384")).is_none());
    // The known names cover the store's known set, so verification and the
    // enrolment refusal agree on every name the store accepts.
    for name in medulla_identity_core_types::identity::model::TOTP_HASH_VARIANTS {
        assert!(TotpVariant::from_stored(name).is_some(), "{name}");
    }
}

#[test]
fn a_sealed_secret_round_trips_and_never_contains_the_plaintext() {
    let source = key_source(None, "service-secret");
    let sealed = seal_with(&source, b"GEZDGNBVGY3TQOJQ");
    assert!(sealed.starts_with(SEALED_SERVICE));
    assert!(!sealed.contains("GEZDGNBV"));
    assert_eq!(unseal_with(&source, &sealed).unwrap(), b"GEZDGNBVGY3TQOJQ");
    assert!(unseal_with(&key_source(None, "another-secret"), &sealed).is_err());
    let at_rest = key_source(
        Some(medulla_kernel::crypto::ValueCipher::from_key_material(b"k")),
        "x",
    );
    assert!(
        unseal_with(&at_rest, &sealed).is_err(),
        "a key-source change never mixes"
    );
}

#[test]
fn token_hashes_are_domain_separated_and_stable() {
    assert_eq!(token_hash("abc"), token_hash("abc"));
    assert_ne!(token_hash("abc"), token_hash("abd"));
    assert_ne!(token_hash("abc"), hex::encode(sha2::Sha256::digest(b"abc")));
}
