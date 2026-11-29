//! The check every request passes first, and the headers every response
//! carries (docs/design/web-app.md, "What a browser can do").
//!
//! The Host must be a name the app answers to, which ends DNS rebinding; an
//! Origin, when there is one, must be the app's own, and a request that
//! isn't a read must have one, which ends cross-site requests. No CORS
//! header is ever sent, so another origin can't read a response either.

use std::net::SocketAddr;

use hyper::Method;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Host,
    Origin,
}

impl Refusal {
    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::Host => "this isn't a host name the app answers to",
            Refusal::Origin => "this isn't the app's own origin",
        }
    }
}

pub struct Guard {
    /// Lower case, without brackets or a trailing dot.
    names: Vec<String>,
    port: u16,
}

impl Guard {
    pub fn new(listen: SocketAddr, allowed: &[String]) -> Guard {
        let mut names = vec![listen.ip().to_string()];
        names.extend(allowed.iter().map(|n| normalise(n)));
        Guard {
            names,
            port: listen.port(),
        }
    }

    pub fn check(&self, method: &Method, headers: &HeaderMap) -> Result<(), Refusal> {
        let mut hosts = headers.get_all(header::HOST).iter();
        let host = match (hosts.next(), hosts.next()) {
            (Some(h), None) => h.to_str().map_err(|_| Refusal::Host)?,
            _ => return Err(Refusal::Host),
        };
        if !self.authority_ok(host) {
            return Err(Refusal::Host);
        }
        let mut origins = headers.get_all(header::ORIGIN).iter();
        match (origins.next(), origins.next()) {
            (None, _) if matches!(*method, Method::GET | Method::HEAD) => Ok(()),
            (None, _) => Err(Refusal::Origin),
            (Some(o), None) => {
                // Scheme and authority only, and the scheme is the app's.
                let o = o.to_str().map_err(|_| Refusal::Origin)?;
                let (scheme, authority) = o.split_once("://").ok_or(Refusal::Origin)?;
                if scheme.eq_ignore_ascii_case("http") && self.authority_ok(authority) {
                    Ok(())
                } else {
                    Err(Refusal::Origin)
                }
            }
            _ => Err(Refusal::Origin),
        }
    }

    /// `name` or `name:port`, the name one of ours and the port the one it
    /// listens on (80 when there's none, as a browser means it).
    fn authority_ok(&self, authority: &str) -> bool {
        let (name, port) = if let Some(rest) = authority.strip_prefix('[') {
            let Some((name, rest)) = rest.split_once(']') else {
                return false;
            };
            (name, rest.strip_prefix(':'))
        } else {
            match authority.split_once(':') {
                Some((name, port)) => (name, Some(port)),
                None => (authority, None),
            }
        };
        let port = match port {
            None => 80,
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => match p.parse() {
                Ok(p) => p,
                Err(_) => return false,
            },
            Some(_) => return false,
        };
        port == self.port && self.names.contains(&normalise(name))
    }
}

fn normalise(name: &str) -> String {
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// What every response carries, refusals included.
pub fn add_security_headers(headers: &mut HeaderMap) {
    const HEADERS: &[(&str, &str)] = &[
        (
            "content-security-policy",
            "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("x-frame-options", "DENY"),
        ("cross-origin-resource-policy", "same-origin"),
        ("cross-origin-opener-policy", "same-origin"),
    ];
    for (name, value) in HEADERS {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> Guard {
        Guard::new(
            "100.64.1.2:8443".parse().unwrap(),
            &["Hemlock.tail.ts.net".to_string()],
        )
    }

    fn headers(host: Option<&str>, origin: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(v) = host {
            h.insert(header::HOST, v.parse().unwrap());
        }
        if let Some(v) = origin {
            h.insert(header::ORIGIN, v.parse().unwrap());
        }
        h
    }

    #[test]
    fn host_must_be_ours() {
        let g = guard();
        for ok in [
            "100.64.1.2:8443",
            "hemlock.tail.ts.net:8443",
            "HEMLOCK.tail.ts.net.:8443",
        ] {
            assert_eq!(
                g.check(&Method::GET, &headers(Some(ok), None)),
                Ok(()),
                "{ok}"
            );
        }
        for bad in [
            "evil.example:8443",
            "evil.example",
            "100.64.1.2",
            "100.64.1.2:80",
            "100.64.1.2:8444",
            "hemlock.tail.ts.net.evil.example:8443",
            "100.64.1.2:8443@evil.example",
            "100.64.1.2:+8443",
            "127.0.0.1:8443",
            "",
        ] {
            assert_eq!(
                g.check(&Method::GET, &headers(Some(bad), None)),
                Err(Refusal::Host),
                "{bad:?}"
            );
        }
        assert_eq!(
            g.check(&Method::GET, &headers(None, None)),
            Err(Refusal::Host)
        );
    }

    #[test]
    fn two_hosts_are_refused() {
        let mut h = headers(Some("100.64.1.2:8443"), None);
        h.append(header::HOST, "evil.example".parse().unwrap());
        assert_eq!(guard().check(&Method::GET, &h), Err(Refusal::Host));
    }

    #[test]
    fn origin_must_be_the_apps_own() {
        let g = guard();
        let host = Some("100.64.1.2:8443");
        assert_eq!(
            g.check(&Method::GET, &headers(host, Some("http://100.64.1.2:8443"))),
            Ok(())
        );
        assert_eq!(
            g.check(
                &Method::GET,
                &headers(host, Some("http://hemlock.tail.ts.net:8443"))
            ),
            Ok(())
        );
        for bad in [
            "http://evil.example",
            "http://evil.example:8443",
            "https://100.64.1.2:8443",
            "null",
            "http://100.64.1.2:8443/x",
            "http://100.64.1.2",
            "100.64.1.2:8443",
        ] {
            assert_eq!(
                g.check(&Method::GET, &headers(host, Some(bad))),
                Err(Refusal::Origin),
                "{bad}"
            );
        }
    }

    #[test]
    fn writes_need_an_origin() {
        let g = guard();
        let host = Some("100.64.1.2:8443");
        assert_eq!(
            g.check(&Method::POST, &headers(host, None)),
            Err(Refusal::Origin)
        );
        assert_eq!(
            g.check(
                &Method::POST,
                &headers(host, Some("http://100.64.1.2:8443"))
            ),
            Ok(())
        );
    }

    #[test]
    fn ipv6_listening_address() {
        let g = Guard::new("[fd7a::1]:8443".parse().unwrap(), &[]);
        assert_eq!(
            g.check(&Method::GET, &headers(Some("[fd7a::1]:8443"), None)),
            Ok(())
        );
        assert_eq!(
            g.check(&Method::GET, &headers(Some("fd7a::1"), None)),
            Err(Refusal::Host)
        );
    }
}
