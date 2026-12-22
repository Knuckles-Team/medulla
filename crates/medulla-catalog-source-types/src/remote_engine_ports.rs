//! The ports on which another engine may be reached (MEDULLA-FEDERATED-QUERY-R043.3).
//!
//! The rule for the host lets a remote engine lie on this host only, where other services listen
//! too. The operator therefore names the ports of the engines; every other port is refused before
//! a connection is opened. The list is empty by default, so no remote engine is reached.

use std::collections::BTreeSet;
use std::sync::RwLock;

/// The setting that holds the list.
pub const FOREIGN_ENGINE_ALLOWED_PORTS: &str = "foreign.engine.allowed_ports";

/// The most ports one list may hold.
pub const MAX_ALLOWED_PORTS: usize = 64;

/// The refusal of an address whose port the list does not hold.
pub const PORT_REFUSAL: &str = "OUTBOUND_TARGET_DENIED: the port of the remote engine is not \
     one the operator named; add it to foreign.engine.allowed_ports";

const POISONED: &str = "the list of remote engine ports is poisoned";

static ALLOWED: RwLock<BTreeSet<u16>> = RwLock::new(BTreeSet::new());

/// Read a list of ports with `,` between them. An empty text is an empty list.
pub fn parse(text: &str) -> Result<BTreeSet<u16>, String> {
    let mut ports = BTreeSet::new();
    for entry in text.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        match entry.parse::<u16>() {
            Ok(port) if port != 0 => ports.insert(port),
            _ => return Err(format!("{entry:?} is not a port from 1 to 65535")),
        };
    }
    if ports.len() > MAX_ALLOWED_PORTS {
        return Err(format!("holds more than {MAX_ALLOWED_PORTS} ports"));
    }
    Ok(ports)
}

/// Add `ports` to the list. The start of the engine calls this once.
pub fn allow(ports: impl IntoIterator<Item = u16>) {
    ALLOWED.write().expect(POISONED).extend(ports);
}

/// Whether the port of `endpoint` (`host:port`) is in the list. An address without a port is
/// refused like one with a port that is not named.
pub fn check(endpoint: &str) -> Result<(), String> {
    endpoint
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<u16>().ok())
        .filter(|port| ALLOWED.read().expect(POISONED).contains(port))
        .map(|_| ())
        .ok_or_else(|| PORT_REFUSAL.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R043.3
    #[test]
    fn a_list_holds_ports_only_and_has_a_longest_length() {
        assert!(parse("").unwrap().is_empty());
        assert_eq!(parse(" 7001, 7002,").unwrap(), BTreeSet::from([7001, 7002]));
        for wrong in ["0", "65536", "-1", "7001-7003", "http", "7001:7002"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
        let longest: Vec<String> = (1..=MAX_ALLOWED_PORTS).map(|p| p.to_string()).collect();
        assert_eq!(parse(&longest.join(",")).unwrap().len(), MAX_ALLOWED_PORTS);
        assert!(parse(&format!("{},65000", longest.join(","))).is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043.3
    #[test]
    fn only_a_named_port_passes() {
        assert_eq!(check("127.0.0.1:61234"), Err(PORT_REFUSAL.to_string()));
        allow([61234]);
        assert_eq!(check("127.0.0.1:61234"), Ok(()));
        assert_eq!(check("[::1]:61234"), Ok(()));
        for other in ["127.0.0.1:61235", "127.0.0.1", "", "127.0.0.1:61234x"] {
            assert_eq!(check(other), Err(PORT_REFUSAL.to_string()), "{other}");
        }
    }
}
