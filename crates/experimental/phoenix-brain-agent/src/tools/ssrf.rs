use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use url::{Host, Url};

const METADATA_HOSTS: &[&str] = &["metadata.google.internal", "metadata", "metadata.goog"];

pub(crate) fn forbidden_ip(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => forbidden_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return forbidden_v4(v4);
            }
            forbidden_v6(v6)
        }
    }
}

fn forbidden_v4(v4: Ipv4Addr) -> Option<&'static str> {
    if v4.is_private() {
        return Some("private (RFC1918)");
    }
    if v4.is_link_local() {
        return Some("link-local (incl. cloud metadata)");
    }
    if v4.is_broadcast() {
        return Some("broadcast");
    }
    if v4.is_multicast() {
        return Some("multicast");
    }
    if v4.is_unspecified() {
        return Some("unspecified (0.0.0.0)");
    }
    let o = v4.octets();
    if o[0] == 100 && (o[1] & 0xc0) == 0x40 {
        return Some("carrier-grade NAT (100.64.0.0/10)");
    }
    None
}

fn forbidden_v6(v6: Ipv6Addr) -> Option<&'static str> {
    if v6.is_multicast() {
        return Some("multicast");
    }
    if v6.is_unspecified() {
        return Some("unspecified (::)");
    }
    let seg = v6.segments();
    if (seg[0] & 0xfe00) == 0xfc00 {
        return Some("unique-local (fc00::/7)");
    }
    if (seg[0] & 0xffc0) == 0xfe80 {
        return Some("link-local (fe80::/10)");
    }
    None
}

pub(crate) fn validate_url(url: &str) -> Result<Url, String> {
    let parsed = Url::parse(url).map_err(|e| format!("invalid URL: {e}"))?;

    match parsed.scheme() {
        "http" | "https" => {}
        "file" => return Err("file:// URLs are not allowed".to_string()),
        other => return Err(format!("unsupported scheme: {other}")),
    }

    match parsed.host() {
        None => return Err("URL has no host".to_string()),
        Some(Host::Domain(host)) => {
            let lower = host.to_ascii_lowercase();
            if METADATA_HOSTS.contains(&lower.as_str()) {
                return Err("requests to the cloud metadata host are not allowed".to_string());
            }
        }
        Some(Host::Ipv4(v4)) => {
            if let Some(reason) = forbidden_v4(v4) {
                return Err(format!("requests to {reason} addresses are not allowed"));
            }
        }
        Some(Host::Ipv6(v6)) => {
            if let Some(reason) = forbidden_ip(IpAddr::V6(v6)) {
                return Err(format!("requests to {reason} addresses are not allowed"));
            }
        }
    }

    Ok(parsed)
}

pub(crate) async fn validate_url_resolved(url: &str) -> Result<Url, String> {
    let parsed = validate_url(url)?;

    if let Some(Host::Domain(host)) = parsed.host() {
        let host = host.to_string();
        let port = parsed.port_or_known_default().unwrap_or(80);
        let addrs = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| format!("could not resolve host {host}: {e}"))?;
        for addr in addrs {
            if let Some(reason) = forbidden_ip(addr.ip()) {
                return Err(format!(
                    "host {host} resolves to a {reason} address, refusing (SSRF guard)"
                ));
            }
        }
    }

    Ok(parsed)
}

pub(crate) fn redirect_policy(max: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max {
            return attempt.error(format!("too many redirects (>{max})"));
        }
        match validate_url(attempt.url().as_str()) {
            Ok(_) => attempt.follow(),
            Err(reason) => attempt.error(format!("redirect blocked by SSRF guard: {reason}")),
        }
    })
}
