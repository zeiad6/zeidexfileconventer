//! Destination policy for user-initiated URL downloads (browser-drag handoff).
//!
//! A dropped link is ultimately chosen by the user, but a hostile page can put a
//! draggable link in front of them, so the downloader must never become a confused
//! deputy into the local network. The policy enforced here:
//!
//! - only `http`/`https` URLs, with no embedded credentials;
//! - `localhost` names and every non-public IP literal (loopback, private, link-local,
//!   CGNAT, documentation, benchmarking, multicast, reserved) are refused;
//! - a domain name is resolved and *every* answer must be public — one private answer
//!   poisons the name — and the caller pins the validated addresses for the connection
//!   (`curl --resolve`), so a second, attacker-controlled DNS answer cannot swap in a
//!   private destination between the check and the connect (DNS rebinding);
//! - redirects are followed manually by the caller, hop by hop through the same checks,
//!   and an `https` → `http` downgrade is refused.
//!
//! Everything here is std-only and testable without touching the network: DNS is only
//! consulted by [`ensure_public_host`], and literal-host tests never reach it.

use std::net::{IpAddr, ToSocketAddrs};

/// A parsed and structurally validated download URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadUrl {
    /// The URL as given (scheme/host validation has already passed).
    pub url: String,
    pub scheme: String,
    pub authority: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub is_ip_literal: bool,
}

fn default_port(scheme: &str) -> u16 {
    if scheme == "https" {
        443
    } else {
        80
    }
}

fn parse_port(text: &str) -> Result<u16, String> {
    let port: u16 = text.parse().map_err(|_| "the URL has an invalid port".to_string())?;
    if port == 0 {
        return Err("the URL has an invalid port".into());
    }
    Ok(port)
}

/// True for an all-numeric dotted host (`127.1`, `2130706433`, `0x7f000001`). `IpAddr`
/// parsing rejects these, but resolver libraries (`inet_aton` and friends, which curl
/// falls back to) happily read them as addresses — classic SSRF spelling of loopback.
/// A registrable name can never be all-numeric, so refusing the shape costs nothing.
fn is_numeric_host(host: &str) -> bool {
    !host.is_empty()
        && host.split('.').all(|label| {
            (!label.is_empty() && label.bytes().all(|b| b.is_ascii_digit()))
                || label
                    .strip_prefix("0x")
                    .or_else(|| label.strip_prefix("0X"))
                    .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        })
}

fn validate_domain(host: &str) -> Result<(), String> {
    if host == "localhost" || host.ends_with(".localhost") {
        return Err("downloads to localhost are not allowed".into());
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.chars().all(|c| c.is_alphanumeric() || c == '-')
        {
            return Err("the URL has an invalid host name".into());
        }
    }
    Ok(())
}

/// Parses `url` and applies the structural policy: http/https only, no credentials, no
/// backslashes or controls, a well-formed host, and — for IP literals — a public
/// address. Domain names are *not* resolved here; see [`ensure_public_host`].
pub fn parse_download_url(url: &str) -> Result<DownloadUrl, String> {
    let url = url.trim();
    if url.is_empty() || url.len() > 8 * 1024 {
        return Err("invalid URL".into());
    }
    if url.bytes().any(|b| b <= 0x20 || b == 0x7F) || url.contains('\\') {
        return Err("invalid URL".into());
    }
    let (scheme_raw, rest) = url.split_once("://").ok_or("invalid URL")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err("only http and https links can be downloaded".into());
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let after = &rest[authority_end..];
    if authority.is_empty() {
        return Err("the URL has no host".into());
    }
    if authority.contains('@') {
        return Err("links with embedded credentials are not downloaded".into());
    }
    let path = after.split(['?', '#']).next().unwrap_or("").to_string();

    let (host, port, is_ip_literal) = if let Some(bracketed) = authority.strip_prefix('[') {
        let close = bracketed.find(']').ok_or("the URL has an invalid host")?;
        let host = &bracketed[..close];
        if host.contains('%') {
            return Err("the URL has an invalid host".into());
        }
        let ip: IpAddr = host.parse().map_err(|_| "the URL has an invalid host")?;
        if !is_public_ip(&ip) {
            return Err("downloads to private or local addresses are not allowed".into());
        }
        let tail = &bracketed[close + 1..];
        let port = if tail.is_empty() {
            default_port(&scheme)
        } else if let Some(p) = tail.strip_prefix(':') {
            parse_port(p)?
        } else {
            return Err("the URL has an invalid host".into());
        };
        (ip.to_string(), port, true)
    } else {
        if authority.matches(':').count() > 1 {
            return Err("the URL has an invalid host".into());
        }
        let (host_raw, port) = match authority.split_once(':') {
            Some((h, p)) => (h, parse_port(p)?),
            None => (authority, default_port(&scheme)),
        };
        let host = host_raw.trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() || host.contains('%') {
            return Err("the URL has an invalid host".into());
        }
        match host.parse::<IpAddr>() {
            Ok(ip) => {
                if !is_public_ip(&ip) {
                    return Err("downloads to private or local addresses are not allowed".into());
                }
                (ip.to_string(), port, true)
            }
            Err(_) => {
                if is_numeric_host(&host) {
                    return Err("downloads to private or local addresses are not allowed".into());
                }
                validate_domain(&host)?;
                (host, port, false)
            }
        }
    };

    Ok(DownloadUrl { url: url.to_string(), scheme, authority: authority.to_string(), host, port, path, is_ip_literal })
}

/// True when `ip` is a globally routable unicast address. Loopback, private,
/// link-local, CGNAT, documentation, benchmarking and reserved ranges are not public
/// destinations for a downloaded file, whatever the host name claims.
pub fn is_public_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(a == 0
                || a == 10
                || a == 127
                || (a == 100 && (64..128).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..32).contains(&b))
                || (a == 192 && b == 168)
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224)
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            // An IPv4-mapped address is judged by the IPv4 it embeds.
            if seg[..5] == [0, 0, 0, 0, 0] && seg[5] == 0xFFFF {
                let b = v6.octets();
                return is_public_ip(&IpAddr::V4(std::net::Ipv4Addr::new(b[12], b[13], b[14], b[15])));
            }
            // Global unicast is 2000::/3; everything outside it (ULA, link-local,
            // multicast, discard, ...) is not a public download destination.
            if seg[0] & 0xE000 != 0x2000 {
                return false;
            }
            // Documentation (2001:db8::/32) and benchmarking (2001:2::/48) inside 2000::/3.
            !(seg[0] == 0x2001 && (seg[1] == 0xDB8 || seg[1] == 0x0002))
        }
    }
}

/// Resolves `host` and requires *every* answer to be public. Returns the validated
/// addresses so the caller can pin them (`curl --resolve`) instead of letting the
/// downloader resolve the name a second time.
pub fn ensure_public_host(host: &str, port: u16) -> Result<Vec<IpAddr>, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if is_public_ip(&ip) {
            Ok(vec![ip])
        } else {
            Err("downloads to private or local addresses are not allowed".into())
        };
    }
    let host = host.trim_end_matches('.');
    if is_numeric_host(host) {
        return Err("downloads to private or local addresses are not allowed".into());
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Err("downloads to localhost are not allowed".into());
    }
    let mut ips: Vec<IpAddr> = Vec::new();
    let addrs = (host, port).to_socket_addrs().map_err(|e| format!("could not resolve {host}: {e}"))?;
    for addr in addrs {
        let ip = addr.ip();
        if !is_public_ip(&ip) {
            return Err(format!("{host} resolves to a private or local address; download refused"));
        }
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    if ips.is_empty() {
        return Err(format!("could not resolve {host}"));
    }
    Ok(ips)
}

fn has_scheme(text: &str) -> bool {
    let Some(colon) = text.find(':') else { return false };
    let first_sep = text.find(['/', '?', '#']).unwrap_or(usize::MAX);
    if colon > first_sep || colon == 0 {
        return false;
    }
    let mut chars = text[..colon].chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')),
        _ => false,
    }
}

/// Lexically resolves `.`/`..` segments of an absolute path (RFC 3986 remove_dot_segments,
/// specialized to paths that start with `/`).
fn normalize_absolute_path(path: &str) -> String {
    let trailing = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut stack: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    let mut out = String::from("/");
    out.push_str(&stack.join("/"));
    if trailing && !out.ends_with('/') {
        out.push('/');
    }
    out
}

/// Resolves a redirect `Location` against the current URL and validates the result with
/// the same structural policy (including refusing an https → http downgrade). The caller
/// must still run [`ensure_public_host`] on the destination before connecting.
pub fn resolve_redirect(current: &str, location: &str) -> Result<String, String> {
    let base = parse_download_url(current)?;
    let loc = location.trim();
    if loc.is_empty() || loc.contains('\\') || loc.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err("the server sent an invalid redirect".into());
    }
    if loc.starts_with('#') {
        return Err("the server sent a redirect with no new destination".into());
    }
    // A fragment is never sent to a server; drop it before resolving the rest.
    let loc = loc.split('#').next().unwrap_or("");
    let candidate = if has_scheme(loc) {
        loc.to_string()
    } else if let Some(rest) = loc.strip_prefix("//") {
        format!("{}://{rest}", base.scheme)
    } else if loc.starts_with('/') {
        format!("{}://{}{loc}", base.scheme, base.authority)
    } else if loc.starts_with('?') {
        let path = if base.path.is_empty() { "/" } else { base.path.as_str() };
        format!("{}://{}{path}{loc}", base.scheme, base.authority)
    } else {
        let (rel, query) = match loc.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (loc, None),
        };
        let dir = match base.path.rfind('/') {
            Some(i) => &base.path[..=i],
            None => "/",
        };
        let merged = normalize_absolute_path(&format!("{dir}{rel}"));
        match query {
            Some(q) => format!("{}://{}{merged}?{q}", base.scheme, base.authority),
            None => format!("{}://{}{merged}", base.scheme, base.authority),
        }
    };
    let next = parse_download_url(&candidate)?;
    if base.scheme == "https" && next.scheme == "http" {
        return Err("the server tried to redirect this download from https to http".into());
    }
    Ok(next.url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public(text: &str) -> bool {
        is_public_ip(&text.parse::<IpAddr>().unwrap())
    }

    #[test]
    fn public_and_local_addresses_are_classified() {
        for ip in ["8.8.8.8", "1.1.1.1", "93.184.216.34", "140.82.121.4"] {
            assert!(public(ip), "{ip} is public");
        }
        for ip in [
            "127.0.0.1",
            "127.1.2.3",
            "10.0.0.5",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.10",
            "169.254.169.254", // cloud metadata
            "100.64.0.1",
            "100.127.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "198.18.0.1",
            "192.0.2.1",
            "203.0.113.1",
        ] {
            assert!(!public(ip), "{ip} is not public");
        }
        assert!(public("2606:4700:4700::1111"));
        for ip in ["::1", "::", "fe80::1", "fd00::1", "ff02::1", "2001:db8::1", "64:ff9b::127.0.0.1"] {
            // 64:ff9b::/96 is NAT64 well-known space inside 2000::/3 by prefix only in
            // the sense that its first hextet is 0x0064, i.e. outside 2000::/3.
            assert!(!public(ip), "{ip} is not public");
        }
        assert!(!public("::ffff:127.0.0.1"), "v4-mapped loopback follows the v4");
        assert!(public("::ffff:8.8.8.8"), "v4-mapped public follows the v4");
    }

    #[test]
    fn urls_are_validated_before_any_connection() {
        let ok = parse_download_url("https://Example.COM:8443/files/a.pdf?x=1").unwrap();
        assert_eq!(ok.host, "example.com");
        assert_eq!(ok.port, 8443);
        assert!(!ok.is_ip_literal);
        assert_eq!(parse_download_url("http://93.184.216.34/a.zip").unwrap().port, 80);
        let v6 = parse_download_url("https://[2606:4700:4700::1111]/a.zip").unwrap();
        assert_eq!(v6.port, 443);
        assert!(v6.is_ip_literal);

        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/a.zip",
            "https://user:pass@example.com/a.zip",
            "https://user@example.com/a.zip",
            "http://localhost/a.zip",
            "http://printer.localhost/a.zip",
            "http://127.0.0.1/a.zip",
            "http://127.1/a.zip",
            "http://[::1]/a.zip",
            "http://10.0.0.1/a.zip",
            "http://192.168.1.1/a.zip",
            "http://169.254.169.254/latest/meta-data",
            "https://example.com\\a.zip",
            "https://exa mple.com/a.zip",
            "https://example.com:0/a.zip",
            "https://-bad-.com/a.zip",
            "https:///a.zip",
            "example.com/a.zip",
        ] {
            assert!(parse_download_url(bad).is_err(), "{bad} must be refused");
        }
        // A single-label documentation host is a domain, not an IP: it passes structure
        // here and is decided by resolution in ensure_public_host.
        assert!(parse_download_url("https://intranet/a.zip").is_ok());
        assert!(ensure_public_host("localhost", 80).is_err());
        assert!(ensure_public_host("127.0.0.1", 80).is_err());
        assert_eq!(ensure_public_host("8.8.8.8", 443).unwrap(), vec!["8.8.8.8".parse::<IpAddr>().unwrap()]);
    }

    #[test]
    fn redirects_resolve_against_the_current_url() {
        let base = "https://cdn.example.com/releases/v2/app.zip?token=1";
        assert_eq!(
            resolve_redirect(base, "https://files.example.com/a.zip").unwrap(),
            "https://files.example.com/a.zip"
        );
        assert_eq!(resolve_redirect(base, "//mirror.example.com/a.zip").unwrap(), "https://mirror.example.com/a.zip");
        assert_eq!(resolve_redirect(base, "/download/a.zip").unwrap(), "https://cdn.example.com/download/a.zip");
        assert_eq!(resolve_redirect(base, "a.zip").unwrap(), "https://cdn.example.com/releases/v2/a.zip");
        assert_eq!(resolve_redirect(base, "../a.zip").unwrap(), "https://cdn.example.com/releases/a.zip");
        assert_eq!(resolve_redirect(base, "?token=2").unwrap(), "https://cdn.example.com/releases/v2/app.zip?token=2");
        assert_eq!(resolve_redirect(base, "b.zip#frag").unwrap(), "https://cdn.example.com/releases/v2/b.zip");
        // Downgrades and local destinations are refused at resolve time.
        assert!(resolve_redirect(base, "http://cdn.example.com/a.zip").is_err());
        assert!(resolve_redirect(base, "http://127.0.0.1/a.zip").is_err());
        assert!(resolve_redirect(base, "https://user@cdn.example.com/a.zip").is_err());
        assert!(resolve_redirect(base, "file:///etc/passwd").is_err());
        assert!(resolve_redirect("http://93.184.216.34/x/a.zip", "b.zip").is_ok());
    }
}
