//! The one form in which the host of an outbound destination is compared and looked up.

/// `host` without its closing dots and in lower case, or a refusal of a text that is neither an
/// address nor a name. An IPv6 address stands without brackets.
pub fn normalize(host: &str) -> Result<String, String> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || !host.is_ascii() {
        return Err("federation: invalid HTTP JSON URL host".to_string());
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Ok(host);
    }
    let valid = host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    });
    if !valid {
        return Err("federation: invalid HTTP JSON URL host".to_string());
    }
    Ok(host)
}

/// [`normalize`] of a host as it stands in an address: IPv6 in brackets, and in its one short form.
pub fn of_address(host: &str) -> Option<String> {
    match host.strip_prefix('[') {
        Some(rest) => {
            let address = rest.strip_suffix(']')?;
            Some(address.parse::<std::net::Ipv6Addr>().ok()?.to_string())
        }
        // A name service has no part in this: a bare IPv6 text is no host of an address.
        None => normalize(host).ok().filter(|host| !host.contains(':')),
    }
}
