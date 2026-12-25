//! The credentials that a registered source may use (MEDULLA-FEDERATED-QUERY-R043.4).
//!
//! A source names its credential by reference, and the engine sends the value to the address of
//! the source. The operator therefore names each credential with the one destination it is for and
//! the one tenant that may use it; every other pair is refused before the value is read. The list
//! is empty by default. The question is asked when a source is registered and again at each read.

use std::collections::BTreeSet;
use std::sync::RwLock;

use crate::outbound_host;

/// The setting that holds the list.
pub const FOREIGN_CLICKHOUSE_CREDENTIALS: &str = "foreign.clickhouse.credentials";

/// The most entries one list may hold.
pub const MAX_CREDENTIALS: usize = 64;

/// The refusal of a credential that the operator did not name for this tenant and destination.
/// It is the same whether the reference names something or not.
pub const CREDENTIAL_REFUSAL: &str = "OUTBOUND_TARGET_DENIED: the credential of the source is not \
     one the operator named for its tenant and address; add it to foreign.clickhouse.credentials";

const POISONED: &str = "the list of source credentials is poisoned";

/// One credential: the environment variable `name`, for `host:port`, used by `tenant_scope`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceCredential {
    tenant_scope: String,
    name: String,
    host: String,
    port: u16,
}

static NAMED: RwLock<BTreeSet<SourceCredential>> = RwLock::new(BTreeSet::new());

/// Read a list of `TENANT/VARIABLE@host:port` with `,` between the entries. An empty text is an
/// empty list.
pub fn parse(text: &str) -> Result<BTreeSet<SourceCredential>, String> {
    let mut entries = BTreeSet::new();
    for entry in text.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        entries.insert(
            parse_entry(entry)
                .ok_or_else(|| format!("{entry:?} is not TENANT/VARIABLE@host:port"))?,
        );
    }
    if entries.len() > MAX_CREDENTIALS {
        return Err(format!("holds more than {MAX_CREDENTIALS} credentials"));
    }
    Ok(entries)
}

fn parse_entry(entry: &str) -> Option<SourceCredential> {
    let (who, address) = entry.rsplit_once('@')?;
    let (tenant, name) = who.rsplit_once('/')?;
    let (host, port) = address.rsplit_once(':')?;
    let port = port.parse::<u16>().ok().filter(|port| *port != 0)?;
    let named = name
        .bytes()
        .enumerate()
        .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()));
    if tenant.is_empty() || name.is_empty() || !named {
        return None;
    }
    Some(SourceCredential {
        tenant_scope: medulla_types::tenant_identity::tenant_scope_of(tenant),
        name: name.to_string(),
        host: outbound_host::of_address(host)?,
        port,
    })
}

/// Add `credentials` to the list. The start of the engine calls this once.
pub fn allow(credentials: impl IntoIterator<Item = SourceCredential>) {
    NAMED.write().expect(POISONED).extend(credentials);
}

/// The environment variable that `reference` names, when the operator gave it to `tenant_scope`
/// for `host:port`. A caller without a verified tenant uses no credential.
pub fn admit(
    reference: &str,
    tenant_scope: Option<&str>,
    host: &str,
    port: u16,
) -> Result<String, String> {
    let asked = tenant_scope
        .zip(reference.strip_prefix("env://"))
        .zip(outbound_host::of_address(host))
        .map(|((tenant_scope, name), host)| SourceCredential {
            tenant_scope: tenant_scope.to_string(),
            name: name.to_string(),
            host,
            port,
        });
    asked
        .filter(|asked| NAMED.read().expect(POISONED).contains(asked))
        .map(|asked| asked.name)
        .ok_or_else(|| CREDENTIAL_REFUSAL.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_types::tenant_identity::tenant_scope_of;

    // spec: MEDULLA-FEDERATED-QUERY-R043.4
    #[test]
    fn a_credential_is_used_only_by_its_tenant_and_for_its_address() {
        let reference = "env://SALES_LOGIN";
        let acme = tenant_scope_of("acme");
        let refused = Err(CREDENTIAL_REFUSAL.to_string());
        let host = "sales.example.test";
        assert_eq!(admit(reference, Some(&acme), host, 8443), refused);
        allow(
            parse(
                "acme/SALES_LOGIN@Sales.example.test.:8443, acme/SALES_LOGIN@[2001:DB8:0::1]:8443",
            )
            .unwrap(),
        );
        // One address, however it is written.
        for host in [
            host,
            "SALES.example.test",
            "sales.example.test.",
            "[2001:db8::1]",
            "[2001:0db8:0:0::0001]",
        ] {
            assert_eq!(
                admit(reference, Some(&acme), host, 8443),
                Ok("SALES_LOGIN".to_string()),
                "{host}"
            );
        }
        let other = tenant_scope_of("other");
        for (reference, tenant, host, port) in [
            (reference, Some(acme.as_str()), "other.example.test", 8443),
            (reference, Some(acme.as_str()), host, 443),
            (reference, Some(acme.as_str()), "[2001:db8::2]", 8443),
            (reference, Some(acme.as_str()), "sales.example.test/x", 8443),
            (reference, Some(acme.as_str()), "sales.example.test@h", 8443),
            (reference, Some(other.as_str()), host, 8443),
            (reference, None, host, 8443),
            ("env://OTHER_LOGIN", Some(acme.as_str()), host, 8443),
            ("env://", Some(acme.as_str()), host, 8443),
            ("openbao://SALES_LOGIN", Some(acme.as_str()), host, 8443),
            ("SALES_LOGIN", Some(acme.as_str()), host, 8443),
        ] {
            assert_eq!(admit(reference, tenant, host, port), refused, "{reference}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043.4
    #[test]
    fn a_list_names_tenant_variable_and_address_in_full() {
        assert!(parse("").unwrap().is_empty());
        assert_eq!(parse(" a/X@h:1, a/b/Y_2@h:2,").unwrap().len(), 2);
        for wrong in [
            "X@h:1",
            "/X@h:1",
            "a/@h:1",
            "a/X",
            "a/X@h",
            "a/X@:1",
            "a/X@h:0",
            "a/X@h:p",
            "a/2X@h:1",
            "a/X Y@h:1",
            "a/X@*:1",
            "a/*@h:1",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
        let many: Vec<String> = (0..=MAX_CREDENTIALS)
            .map(|i| format!("a/X{i}@h:1"))
            .collect();
        assert!(parse(&many.join(",")).is_err());
    }
}
