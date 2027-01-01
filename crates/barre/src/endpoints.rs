//! Endpoints: private services the host's owner declares, which a VM may
//! reach through barre, and only for the requests the declaration allows.
//!
//! `/etc/barre/endpoints.toml`, written by root (Ansible):
//!
//! ```toml
//! [endpoints.local-llm]
//! url = "http://10.0.0.7:8080"
//! allow = ["POST /v1/chat/completions", "GET /v1/models", "GET /v1/files/*"]
//! max_request_kib = 1024
//! ca = "/etc/barre/local-llm-ca.pem"   # optional: for an https url
//! ```
//!
//! A VM reaches endpoint `local-llm` as `local-llm.endpoint.internal` on
//! 443. barre answers that name itself and never looks it up: the address it
//! connects to comes from the declaration alone. A rule naming it must carry
//! a credential (`local-llm.endpoint.internal@local-llm`).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use rustls::{ClientConfig, RootCertStore};
use serde::Deserialize;

use crate::rules::Rule;

/// Where the declarations live.
pub const FILE: &str = "/etc/barre/endpoints.toml";

/// The reserved domain: `<name>.endpoint.internal` is endpoint `<name>`.
pub const SUFFIX: &str = ".endpoint.internal";

/// Whether `name` (normalized) is in the reserved domain.
pub fn is_reserved(name: &str) -> bool {
    name == &SUFFIX[1..] || name.ends_with(SUFFIX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AllowPath {
    Exact(String),
    Prefix(String),
}

/// One declared endpoint.
pub struct Endpoint {
    pub name: String,
    pub scheme: Scheme,
    pub host: String,
    pub port: u16,
    allow: Vec<(String, AllowPath)>,
    pub max_request_bytes: u64,
    /// The private authority's certificates, as read; None for the public
    /// roots.
    ca_pem: Option<Vec<u8>>,
    /// TLS to an https endpoint.
    pub tls: Option<Arc<ClientConfig>>,
}

impl Endpoint {
    /// The URL's authority, for the Host header sent upstream.
    pub fn authority(&self) -> String {
        let default = match self.scheme {
            Scheme::Http => 80,
            Scheme::Https => 443,
        };
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Whether a connection made to `other` can carry requests for this
    /// one: same place, same authority.
    pub fn same_upstream(&self, other: &Endpoint) -> bool {
        (self.scheme, &self.host, self.port, &self.ca_pem)
            == (other.scheme, &other.host, other.port, &other.ca_pem)
    }

    /// Whether `method` and `path` (the query already taken off) are on the
    /// list. Err is the reason, short.
    pub fn permits(&self, method: &str, path: &str) -> Result<(), String> {
        if !path.starts_with('/') || path.contains('\\') {
            return Err(format!("path {path:?} isn't allowed"));
        }
        let lower = path.to_ascii_lowercase();
        if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
            return Err("encoded dots and slashes in the path aren't allowed".into());
        }
        if path.split('/').any(|s| s == "." || s == "..") {
            return Err("dot segments in the path aren't allowed".into());
        }
        let allowed = self.allow.iter().any(|(m, p)| {
            m == method
                && match p {
                    AllowPath::Exact(e) => e == path,
                    AllowPath::Prefix(pre) => path.starts_with(pre.as_str()),
                }
        });
        if allowed {
            Ok(())
        } else {
            Err(format!("{method} {path} isn't allowed for {}", self.name))
        }
    }
}

impl PartialEq for Endpoint {
    fn eq(&self, other: &Endpoint) -> bool {
        self.name == other.name
            && self.same_upstream(other)
            && self.allow == other.allow
            && self.max_request_bytes == other.max_request_bytes
    }
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Endpoint({} -> {})", self.name, self.authority())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    endpoints: BTreeMap<String, Raw>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    url: String,
    allow: Vec<String>,
    max_request_kib: u64,
    ca: Option<PathBuf>,
}

/// The declared endpoints.
#[derive(Debug, Default, PartialEq)]
pub struct Endpoints(BTreeMap<String, Arc<Endpoint>>);

impl Endpoints {
    /// Reads the file; a missing file declares nothing.
    pub fn load(path: &Path) -> Result<Endpoints, String> {
        match fs::read_to_string(path) {
            Ok(text) => Endpoints::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Endpoints::default()),
            Err(e) => Err(format!("can't read {}: {e}", path.display())),
        }
    }

    pub fn parse(text: &str) -> Result<Endpoints, String> {
        let file: File = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let mut all = BTreeMap::new();
        for (name, raw) in file.endpoints {
            let e = build(&name, raw).map_err(|e| format!("endpoint {name}: {e}"))?;
            all.insert(name, Arc::new(e));
        }
        Ok(Endpoints(all))
    }

    pub fn names(&self) -> Vec<&str> {
        self.0.keys().map(String::as_str).collect()
    }

    /// The endpoint a reserved host name (`x.endpoint.internal`) is for.
    pub fn by_host(&self, host: &str) -> Option<Arc<Endpoint>> {
        self.0.get(host.strip_suffix(SUFFIX)?).cloned()
    }

    /// Refuses a rule that names an endpoint this doesn't declare.
    pub fn check_rules(&self, rules: &[Rule]) -> Result<(), String> {
        for r in rules {
            if let Some(name) = r.exact_name()
                && is_reserved(name)
                && self.by_host(name).is_none()
            {
                return Err(format!("rule {r}: no endpoint {name:?} is declared"));
            }
        }
        Ok(())
    }
}

fn build(name: &str, raw: Raw) -> Result<Endpoint, String> {
    let label_ok = (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    if !label_ok {
        return Err("names are lowercase letters, digits and -".into());
    }
    let (scheme, rest) = if let Some(r) = raw.url.strip_prefix("http://") {
        (Scheme::Http, r)
    } else if let Some(r) = raw.url.strip_prefix("https://") {
        (Scheme::Https, r)
    } else {
        return Err("url must start with http:// or https://".into());
    };
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (
            h,
            p.parse::<u16>()
                .ok()
                .filter(|p| *p != 0)
                .ok_or("url has a bad port")?,
        ),
        None => (
            authority,
            match scheme {
                Scheme::Http => 80,
                Scheme::Https => 443,
            },
        ),
    };
    let host_ok = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_');
    if !host_ok {
        return Err("url is http(s)://HOST[:PORT], with no path, user or query".into());
    }

    if raw.allow.is_empty() {
        return Err("allow lists nothing".into());
    }
    let allow = raw
        .allow
        .iter()
        .map(|a| parse_allow(a))
        .collect::<Result<Vec<_>, _>>()?;
    if raw.max_request_kib == 0 || raw.max_request_kib > 1 << 30 {
        return Err("max_request_kib must be between 1 and 1073741824".into());
    }

    let (ca_pem, tls) = match (scheme, &raw.ca) {
        (Scheme::Http, None) => (None, None),
        (Scheme::Http, Some(_)) => return Err("ca is for an https url".into()),
        (Scheme::Https, ca) => {
            let (pem, roots) = match ca {
                Some(path) => {
                    let pem = fs::read(path)
                        .map_err(|e| format!("can't read ca {}: {e}", path.display()))?;
                    let mut roots = RootCertStore::empty();
                    let mut n = 0;
                    for cert in CertificateDer::pem_slice_iter(&pem) {
                        let cert = cert.map_err(|e| format!("ca {}: {e}", path.display()))?;
                        roots
                            .add(cert)
                            .map_err(|e| format!("ca {}: {e}", path.display()))?;
                        n += 1;
                    }
                    if n == 0 {
                        return Err(format!("ca {} holds no certificate", path.display()));
                    }
                    (Some(pem), roots)
                }
                None => (
                    None,
                    RootCertStore {
                        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                    },
                ),
            };
            let mut config = ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            (pem, Some(Arc::new(config)))
        }
    };
    Ok(Endpoint {
        name: name.to_string(),
        scheme,
        host: host.to_ascii_lowercase(),
        port,
        allow,
        max_request_bytes: raw.max_request_kib * 1024,
        ca_pem,
        tls,
    })
}

/// `"METHOD /path"`, the path optionally ending in `*`.
fn parse_allow(s: &str) -> Result<(String, AllowPath), String> {
    let err = |why: &str| format!("allow {s:?}: {why}");
    let (method, path) = s.split_once(' ').ok_or_else(|| err("METHOD /path"))?;
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(err("the method is in capitals"));
    }
    if !path.starts_with('/') || path.contains(['?', '#', ' ']) {
        return Err(err("a path starts with / and has no query"));
    }
    match path.strip_suffix('*') {
        Some(prefix) if prefix.contains('*') => Err(err("* is only allowed at the end")),
        Some(prefix) => Ok((method.to_string(), AllowPath::Prefix(prefix.to_string()))),
        None if path.contains('*') => Err(err("* is only allowed at the end")),
        None => Ok((method.to_string(), AllowPath::Exact(path.to_string()))),
    }
}

/// The declarations in force: re-read when they change, the last good ones
/// kept when the file is bad.
pub struct Store {
    path: PathBuf,
    current: RwLock<Arc<Endpoints>>,
    last_error: Mutex<Option<String>>,
}

impl Store {
    pub fn new(path: PathBuf) -> Store {
        Store {
            path,
            current: RwLock::new(Arc::new(Endpoints::default())),
            last_error: Mutex::new(None),
        }
    }

    pub fn get(&self) -> Arc<Endpoints> {
        self.current.read().unwrap().clone()
    }

    pub fn by_host(&self, host: &str) -> Option<Arc<Endpoint>> {
        self.get().by_host(host)
    }

    /// Reads the file again. Calls `log` with a line when the declarations
    /// change or the file can't be used (once per distinct problem).
    pub fn refresh(&self, log: &dyn Fn(serde_json::Value)) {
        use serde_json::json;
        match Endpoints::load(&self.path) {
            Ok(new) => {
                *self.last_error.lock().unwrap() = None;
                let changed = *self.get() != new;
                if changed {
                    log(json!({"event": "endpoints", "decision": "update",
                               "names": new.names()}));
                    *self.current.write().unwrap() = Arc::new(new);
                }
            }
            Err(e) => {
                let mut last = self.last_error.lock().unwrap();
                if last.as_deref() != Some(e.as_str()) {
                    log(json!({"event": "endpoints", "decision": "ignore",
                               "reason": format!("{}: {e}; keeping the last good file", self.path.display())}));
                    *last = Some(e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
[endpoints.local-llm]
url = "http://llm.example:8080"
allow = ["POST /v1/chat/completions", "GET /v1/models", "GET /v1/files/*"]
max_request_kib = 1
"#;

    #[test]
    fn a_declaration_allows_only_what_it_lists() {
        let all = Endpoints::parse(GOOD).unwrap();
        let e = all.by_host("local-llm.endpoint.internal").unwrap();
        assert_eq!((e.host.as_str(), e.port), ("llm.example", 8080));
        assert_eq!(e.authority(), "llm.example:8080");
        assert_eq!(e.max_request_bytes, 1024);
        assert!(e.permits("POST", "/v1/chat/completions").is_ok());
        assert!(e.permits("GET", "/v1/files/abc").is_ok());
        assert!(e.permits("GET", "/v1/files/").is_ok());
        assert!(e.permits("GET", "/v1/files").is_err());
        assert!(e.permits("GET", "/v1/chat/completions").is_err());
        assert!(e.permits("POST", "/v1/chat/completions/x").is_err());
        assert!(e.permits("POST", "/models/load").is_err());
        assert!(e.permits("GET", "/v1/files/../../props").is_err());
        assert!(e.permits("GET", "/v1/files/%2e%2e/props").is_err());
        assert_eq!(all.by_host("other.endpoint.internal"), None);
        assert_eq!(all.by_host("local-llm.example.com"), None);
    }

    #[test]
    fn bad_declarations_are_refused() {
        let with = |body: &str| format!("[endpoints.x]\n{body}\n");
        let ok = "url = \"http://h:1\"\nallow = [\"GET /a\"]\nmax_request_kib = 1";
        assert!(Endpoints::parse(&with(ok)).is_ok());
        for bad in [
            ok.replace("http://h:1", "ftp://h:1"),
            ok.replace("http://h:1", "http://h:1/path"),
            ok.replace("http://h:1", "http://u@h:1"),
            ok.replace("http://h:1", "http://h:0"),
            ok.replace("GET /a", "GET /a*b"),
            ok.replace("GET /a", "get /a"),
            ok.replace("GET /a", "GET /a?x=1"),
            ok.replace("GET /a", "/a"),
            ok.replace("\"GET /a\"", ""),
            ok.replace("max_request_kib = 1", "max_request_kib = 0"),
            ok.replace("max_request_kib = 1", "max_request_kib = 1\nextra = 1"),
            format!("{ok}\nca = \"/nonexistent.pem\""),
            ok.replace("allow", "alow"),
        ] {
            assert!(Endpoints::parse(&with(&bad)).is_err(), "{bad}");
        }
        assert!(Endpoints::parse("[endpoints.Bad_Name]\n").is_err());
        assert_eq!(Endpoints::parse("").unwrap(), Endpoints::default());
    }

    #[test]
    fn rules_may_name_only_declared_endpoints() {
        let all = Endpoints::parse(GOOD).unwrap();
        let rules = |s: &[&str]| -> Vec<Rule> { s.iter().map(|r| r.parse().unwrap()).collect() };
        assert!(
            all.check_rules(&rules(&["local-llm.endpoint.internal@k", "github.com"]))
                .is_ok()
        );
        assert!(
            all.check_rules(&rules(&["nope.endpoint.internal@k"]))
                .is_err()
        );
    }

    #[test]
    fn the_store_follows_the_file_and_keeps_the_last_good_one() {
        let dir = std::env::temp_dir().join(format!("barre-endpoints-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("endpoints.toml");
        let lines = Mutex::new(Vec::new());
        let log = |l: serde_json::Value| lines.lock().unwrap().push(l);
        let store = Store::new(path.clone());
        store.refresh(&log);
        assert!(store.by_host("local-llm.endpoint.internal").is_none());
        fs::write(&path, GOOD).unwrap();
        store.refresh(&log);
        assert!(store.by_host("local-llm.endpoint.internal").is_some());
        fs::write(&path, "this is not toml [").unwrap();
        store.refresh(&log);
        store.refresh(&log);
        assert!(store.by_host("local-llm.endpoint.internal").is_some());
        fs::write(&path, GOOD.replace("GET /v1/models", "GET /v1/other")).unwrap();
        store.refresh(&log);
        let e = store.by_host("local-llm.endpoint.internal").unwrap();
        assert!(e.permits("GET", "/v1/other").is_ok() && e.permits("GET", "/v1/models").is_err());
        let lines = lines.lock().unwrap();
        let ignored = lines.iter().filter(|l| l["decision"] == "ignore").count();
        assert_eq!(ignored, 1, "a bad file is logged once: {lines:?}");
        assert_eq!(lines.len(), 3);
        fs::remove_dir_all(dir).unwrap();
    }
}
