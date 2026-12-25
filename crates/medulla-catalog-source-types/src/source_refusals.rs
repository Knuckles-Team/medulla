//! The refusals of a source whose connection the operator has to set up
//! (MEDULLA-FEDERATED-QUERY-R043.1, R043.3).
//!
//! The place that opens a connection knows the reason and the setting; a caller further up
//! knows the name of the source and adds it with [`with_source`]. A text here never holds an
//! address, a credential or the words of the remote server.

use crate::remote_engine_ports::PORT_REFUSAL;
use crate::source_credentials::CREDENTIAL_REFUSAL;
pub use medulla_types_contract::readiness_report::{
    note_source_refused, refused_source_count, source_registered, source_removed,
};

/// Typed refusal: a SQL source gave no connection with a checked certificate.
pub const SOURCE_TLS_REQUIRED: &str = "SOURCE_TLS_REQUIRED";

/// Typed refusal: the operator did not name the destination of a source.
pub const OUTBOUND_TARGET_DENIED: &str = "OUTBOUND_TARGET_DENIED";

/// The refusal of a server without TLS or without a valid certificate for its name.
pub const TLS_REFUSAL: &str = "SOURCE_TLS_REQUIRED: the server offers no TLS or no valid \
     certificate for its name; name the file of its certificate authority in the address \
     (sslrootcert for PostgreSQL, ssl-ca for MySQL and MariaDB), or name a weaker sslmode there";

/// The refusals a read answers in place of the error `error`, by their code.
const READ_REFUSALS: [(&str, &str); 2] = [
    (SOURCE_TLS_REQUIRED, TLS_REFUSAL),
    (OUTBOUND_TARGET_DENIED, PORT_REFUSAL),
];

/// Whether `error` is one of these refusals.
pub fn is_source_refusal(error: &str) -> bool {
    refusal_of_read(error).is_some()
}

/// The fixed text of the refusal `error` carries, or `None` for any other error. Text that
/// follows the code is not repeated, so a source cannot send its own words through.
pub fn refusal_of_read(error: &str) -> Option<&'static str> {
    // The code is shared with the port, so this refusal is known by its own words.
    let credential = CREDENTIAL_REFUSAL
        .split_once(": ")
        .map(|(_, reason)| reason);
    if error.starts_with(OUTBOUND_TARGET_DENIED)
        && credential.is_some_and(|reason| error.ends_with(reason))
    {
        return Some(CREDENTIAL_REFUSAL);
    }
    READ_REFUSALS
        .iter()
        .find(|(code, _)| {
            error
                .strip_prefix(*code)
                .is_some_and(|rest| rest.starts_with(':'))
        })
        .map(|(_, text)| *text)
}

/// Name the source in one of these refusals; any other error stays as it is.
pub fn with_source(name: &str, error: String) -> String {
    if !is_source_refusal(&error) || error.contains(": source '") {
        return error;
    }
    match error.split_once(": ") {
        Some((code, reason)) => format!("{code}: source '{name}': {reason}"),
        None => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R043.1
    #[test]
    fn a_refusal_names_the_source_once_and_repeats_no_foreign_text() {
        let named = with_source("sales", TLS_REFUSAL.to_string());
        assert!(named.starts_with("SOURCE_TLS_REQUIRED: source 'sales': the server"));
        assert_eq!(with_source("other", named.clone()), named);
        let foreign = "SOURCE_UNAVAILABLE: x".to_string();
        assert_eq!(with_source("sales", foreign.clone()), foreign);
        assert_eq!(
            refusal_of_read("SOURCE_TLS_REQUIRED: words of a server"),
            Some(TLS_REFUSAL)
        );
        assert_eq!(refusal_of_read("SOURCE_TLS_REQUIRED_NOT: x"), None);
        assert!(with_source("peer", PORT_REFUSAL.to_string())
            .starts_with("OUTBOUND_TARGET_DENIED: source 'peer': the port"));
    }
}
