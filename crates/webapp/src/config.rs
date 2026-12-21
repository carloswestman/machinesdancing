//! The configuration file: the listening address, the host names the app
//! answers to, and the three viewer sockets. Ansible writes it; the app
//! reads no instance (docs/design/web-app.md, Running it).

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The one address it listens on: the tailnet's, on the host.
    pub listen: SocketAddr,
    /// Host names the app answers to besides the listening address.
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    pub regisseur_socket: PathBuf,
    pub mime_socket: PathBuf,
    pub barre_socket: PathBuf,
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let config: Config =
            toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        config.check()?;
        Ok(config)
    }

    /// Refuses an address the app must never listen on, and names that
    /// couldn't be a host name.
    pub fn check(&self) -> Result<(), String> {
        check_listen(self.listen.ip())?;
        for name in &self.allowed_hosts {
            let ok = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
            if !ok {
                return Err(format!(
                    "allowed_hosts: {name:?} isn't a host name (letters, digits, dots and dashes, no port)"
                ));
            }
        }
        Ok(())
    }
}

/// Whether `ip` is in jete's µVM range, 10.200.0.0/16.
pub fn in_vm_network(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    matches!(ip, IpAddr::V4(v4) if v4.octets()[..2] == [10, 200])
}

/// Never unspecified or jete's µVM range (10.200.0.0/16), and loopback only
/// as exactly 127.0.0.1, for reaching the app through an SSH tunnel (no µVM
/// can reach the host's loopback: barre refuses it). That the address
/// belongs to the host is checked by binding it.
fn check_listen(ip: IpAddr) -> Result<(), String> {
    if ip == IpAddr::V4(std::net::Ipv4Addr::LOCALHOST) {
        return Ok(());
    }
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    if ip.is_loopback() {
        return Err(format!("listen: {ip} is a loopback address"));
    }
    if ip.is_unspecified() {
        return Err(format!("listen: {ip} is every address; give the one"));
    }
    if in_vm_network(ip) {
        return Err(format!(
            "listen: {ip} is in the µVM network (10.200.0.0/16)"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(listen: &str, hosts: &[&str]) -> Config {
        Config {
            listen: listen.parse().unwrap(),
            allowed_hosts: hosts.iter().map(|h| h.to_string()).collect(),
            regisseur_socket: "r".into(),
            mime_socket: "m".into(),
            barre_socket: "b".into(),
        }
    }

    #[test]
    fn refuses_addresses_it_must_not_listen_on() {
        for bad in [
            "127.0.0.2:8443",
            "[::ffff:127.0.0.1]:8443",
            "0.0.0.0:8443",
            "[::1]:8443",
            "[::]:8443",
            "10.200.3.1:8443",
            "[::ffff:10.200.0.1]:8443",
        ] {
            assert!(config(bad, &[]).check().is_err(), "{bad}");
        }
        assert!(config("127.0.0.1:8443", &[]).check().is_ok());
        assert!(
            config("100.64.1.2:8443", &["host.example.ts.net"])
                .check()
                .is_ok()
        );
        assert!(config("10.201.0.1:8443", &[]).check().is_ok());
    }

    #[test]
    fn knows_the_vm_network() {
        for (ip, vm) in [
            ("10.200.0.1", true),
            ("10.200.255.9", true),
            ("::ffff:10.200.1.1", true),
            ("10.201.0.1", false),
            ("100.64.1.2", false),
        ] {
            assert_eq!(in_vm_network(ip.parse().unwrap()), vm, "{ip}");
        }
    }

    #[test]
    fn refuses_names_with_ports_or_paths() {
        assert!(config("100.64.1.2:8443", &["a.b:8443"]).check().is_err());
        assert!(config("100.64.1.2:8443", &["a/b"]).check().is_err());
        assert!(config("100.64.1.2:8443", &[""]).check().is_err());
    }

    #[test]
    fn reads_toml_and_refuses_unknown_keys() {
        let ok = r#"listen = "100.64.1.2:8443"
regisseur_socket = "/r"
mime_socket = "/m"
barre_socket = "/b""#;
        assert!(toml::from_str::<Config>(ok).is_ok());
        assert!(toml::from_str::<Config>(&format!("{ok}\nextra = 1")).is_err());
    }
}
