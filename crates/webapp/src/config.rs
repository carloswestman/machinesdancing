//! The configuration file: the listening address, the host names the app
//! answers to, each instance's regisseur and mime viewer sockets, and
//! barre's. Ansible writes it; the app reads no instance
//! (docs/design/web-app.md, Running it).

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// One instance's sockets, under its name.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceConfig {
    pub name: String,
    pub regisseur_socket: PathBuf,
    pub mime_socket: PathBuf,
}

/// What an instance's name may be, as the instances role checks it
/// (ansible/roles/instances): it names sockets, units and paths.
pub fn valid_instance_name(name: &str) -> bool {
    const RESERVED: &[&str] = &[
        "vms",
        "agents",
        "events",
        "instance",
        "work",
        "system-after",
        "tickets",
        "record",
        "inbox",
        "claude",
    ];
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !RESERVED.contains(&name)
}

/// The name the one instance of an old configuration (`regisseur_socket`
/// and `mime_socket` at the top) is given, from the directory its sockets
/// are in (`/run/regisseur/<name>/viewer.sock`); `default` if that isn't a name.
fn name_from_socket(path: &Path) -> String {
    path.parent()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .filter(|n| valid_instance_name(n))
        .unwrap_or("default")
        .to_string()
}

/// Another host's barre, read over SSH as the `webapp` user there.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarreHostConfig {
    /// The host's name, as regisseur's `[[hosts]]` names it: what its lines are tagged with.
    pub name: String,
    /// `user@host`, or `ssh://user@host:port`.
    pub ssh: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    listen: SocketAddr,
    #[serde(default)]
    allowed_hosts: Vec<String>,
    #[serde(default)]
    instances: Vec<InstanceConfig>,
    /// The keys from before instances: one regisseur and one mime.
    regisseur_socket: Option<PathBuf>,
    mime_socket: Option<PathBuf>,
    barre_socket: PathBuf,
    /// The home host's name, for tagging its lines when there are other hosts.
    home: Option<String>,
    ssh_key: Option<PathBuf>,
    ssh_known_hosts: Option<PathBuf>,
    /// Where the multiplexed SSH connections' sockets go (the service's run directory).
    ssh_run_dir: Option<PathBuf>,
    #[serde(default)]
    barre_hosts: Vec<BarreHostConfig>,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// The one address it listens on: the tailnet's, on the host.
    pub listen: SocketAddr,
    /// Host names the app answers to besides the listening address.
    pub allowed_hosts: Vec<String>,
    /// At least one, in the order the page lists them.
    pub instances: Vec<InstanceConfig>,
    pub barre_socket: PathBuf,
    /// The home host's name; the machine's hostname unless the file says.
    pub home: String,
    /// The key the other hosts' barre is read with, and the pinned host keys.
    pub ssh_key: Option<PathBuf>,
    pub ssh_known_hosts: Option<PathBuf>,
    pub ssh_run_dir: Option<PathBuf>,
    /// The hosts other than the home host, whose barre is read over SSH.
    pub barre_hosts: Vec<BarreHostConfig>,
}

/// The machine's name: the home host's, when the configuration doesn't name it.
fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "home".into())
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let config = Config::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        config.check()?;
        Ok(config)
    }

    /// The configuration in `text`. The old keys `regisseur_socket` and
    /// `mime_socket`, with no `[[instances]]`, are one instance, named from
    /// the sockets' directory, so a file written before this deploy keeps working
    /// until the role rewrites it.
    pub fn parse(text: &str) -> Result<Config, String> {
        let raw: Raw = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut instances = raw.instances;
        match (raw.regisseur_socket, raw.mime_socket) {
            (None, None) => {}
            (Some(regisseur_socket), Some(mime_socket)) if instances.is_empty() => {
                instances.push(InstanceConfig {
                    name: name_from_socket(&regisseur_socket),
                    regisseur_socket,
                    mime_socket,
                });
            }
            (Some(_), Some(_)) => {
                return Err(
                    "regisseur_socket and mime_socket are the old keys: use [[instances]] only"
                        .into(),
                );
            }
            _ => return Err("regisseur_socket and mime_socket come together".into()),
        }
        Ok(Config {
            listen: raw.listen,
            allowed_hosts: raw.allowed_hosts,
            instances,
            barre_socket: raw.barre_socket,
            home: raw.home.unwrap_or_else(hostname),
            ssh_key: raw.ssh_key,
            ssh_known_hosts: raw.ssh_known_hosts,
            ssh_run_dir: raw.ssh_run_dir,
            barre_hosts: raw.barre_hosts,
        })
    }

    /// Refuses an address the app must never listen on, and names that
    /// couldn't be a host name.
    pub fn check(&self) -> Result<(), String> {
        check_listen(self.listen.ip())?;
        if self.instances.is_empty() {
            return Err("no instance: give at least one [[instances]]".into());
        }
        for (i, inst) in self.instances.iter().enumerate() {
            if !valid_instance_name(&inst.name) {
                return Err(format!(
                    "instances: {:?} isn't a name (lowercase letters, digits and dashes, not one of the tools' own file names)",
                    inst.name
                ));
            }
            if self.instances[..i].iter().any(|p| p.name == inst.name) {
                return Err(format!("instances: the name {:?} is used twice", inst.name));
            }
        }
        self.check_hosts()?;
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

/// What a host's name may be: it tags lines and cursors, so no `;`, `=` or spaces.
pub fn valid_host_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl Config {
    fn check_hosts(&self) -> Result<(), String> {
        if !self.barre_hosts.is_empty() {
            // Never trust on first use, and never the user's own ssh defaults.
            if self.ssh_key.is_none() || self.ssh_known_hosts.is_none() {
                return Err(
                    "barre_hosts need ssh_key and ssh_known_hosts (the pinned host keys)".into(),
                );
            }
            if !valid_host_name(&self.home) {
                return Err(format!("home: {:?} isn't a host name", self.home));
            }
        }
        for (i, h) in self.barre_hosts.iter().enumerate() {
            if !valid_host_name(&h.name) {
                return Err(format!(
                    "barre_hosts: {:?} isn't a host name (letters, digits, dashes, dots and underscores)",
                    h.name
                ));
            }
            if h.name == self.home || self.barre_hosts[..i].iter().any(|p| p.name == h.name) {
                return Err(format!("barre_hosts: the name {:?} is used twice", h.name));
            }
            if h.ssh.is_empty() || h.ssh.starts_with('-') || h.ssh.contains(char::is_whitespace) {
                return Err(format!("barre_hosts: {:?} isn't an SSH destination", h.ssh));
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
            instances: vec![InstanceConfig {
                name: "a".into(),
                regisseur_socket: "r".into(),
                mime_socket: "m".into(),
            }],
            barre_socket: "b".into(),
            home: "host-a".into(),
            ssh_key: None,
            ssh_known_hosts: None,
            ssh_run_dir: None,
            barre_hosts: vec![],
        }
    }

    #[test]
    fn other_hosts_need_the_key_and_pinned_host_keys() {
        let text = format!(
            "{HEAD}home = \"host-a\"\nssh_key = \"/k\"\nssh_known_hosts = \"/kh\"\n\
             [[barre_hosts]]\nname = \"host-b\"\nssh = \"webapp@host-b\"\n\
             [[instances]]\nname = \"a\"\nregisseur_socket = \"/r\"\nmime_socket = \"/m\"\n"
        );
        let c = Config::parse(&text).unwrap();
        assert!(c.check().is_ok());
        assert_eq!(
            (c.home.as_str(), c.barre_hosts[0].name.as_str()),
            ("host-a", "host-b")
        );
        let mut bad = c.clone();
        bad.ssh_known_hosts = None;
        assert!(bad.check().is_err(), "no trust on first use");
        let mut bad = c.clone();
        bad.barre_hosts[0].ssh = "-oProxyCommand=x".into();
        assert!(bad.check().is_err(), "a destination is not an option");
        let mut bad = c.clone();
        bad.barre_hosts[0].name = "host-a".into();
        assert!(bad.check().is_err(), "the home host's name is taken");
        let mut bad = c;
        bad.barre_hosts[0].name = "a;b".into();
        assert!(bad.check().is_err());
    }

    #[test]
    fn one_host_has_no_other_keys() {
        let text = format!(
            "{HEAD}[[instances]]\nname = \"a\"\nregisseur_socket = \"/r\"\nmime_socket = \"/m\"\n"
        );
        let c = Config::parse(&text).unwrap();
        assert!(c.barre_hosts.is_empty() && c.ssh_key.is_none());
        assert!(!c.home.is_empty(), "the hostname by default");
        assert!(c.check().is_ok());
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

    const HEAD: &str = "listen = \"100.64.1.2:8443\"\nbarre_socket = \"/b\"\n";

    #[test]
    fn reads_toml_and_refuses_unknown_keys() {
        let ok = format!(
            "{HEAD}[[instances]]\nname = \"a\"\nregisseur_socket = \"/r\"\nmime_socket = \"/m\"\n"
        );
        assert!(Config::parse(&ok).is_ok());
        assert!(Config::parse(&format!("extra = 1\n{ok}")).is_err());
        assert!(Config::parse(&format!("{ok}extra = 1")).is_err());
    }

    #[test]
    fn an_old_single_socket_config_is_one_instance() {
        let old = format!(
            "{HEAD}regisseur_socket = \"/run/regisseur/acme/viewer.sock\"\nmime_socket = \"/run/mime/acme/viewer.sock\"\n"
        );
        let c = Config::parse(&old).unwrap();
        c.check().unwrap();
        assert_eq!(c.instances.len(), 1);
        assert_eq!(c.instances[0].name, "acme");
        assert_eq!(
            c.instances[0].mime_socket,
            PathBuf::from("/run/mime/acme/viewer.sock")
        );
        // Sockets that aren't in a named directory: `default`, as the mime role has it.
        let odd =
            format!("{HEAD}regisseur_socket = \"/r/Viewer/viewer.sock\"\nmime_socket = \"/m\"\n");
        assert_eq!(Config::parse(&odd).unwrap().instances[0].name, "default");
        // Old keys beside new ones, or one of them alone, are mistakes.
        let both = format!(
            "{old}[[instances]]\nname = \"b\"\nregisseur_socket = \"/r\"\nmime_socket = \"/m\"\n"
        );
        assert!(Config::parse(&both).is_err());
        assert!(Config::parse(&format!("{HEAD}mime_socket = \"/m\"\n")).is_err());
    }

    #[test]
    fn names_are_checked_and_not_repeated() {
        let two = |a: &str, b: &str| {
            let one = |n: &str| {
                format!(
                    "[[instances]]\nname = \"{n}\"\nregisseur_socket = \"/r\"\nmime_socket = \"/m\"\n"
                )
            };
            Config::parse(&format!("{HEAD}{}{}", one(a), one(b)))
                .unwrap()
                .check()
        };
        assert!(two("a", "b").is_ok());
        assert!(two("a", "a").is_err());
        for bad in [
            "", "A", "-a", "a/b", "a b", "..", "tickets", "claude", "a_b",
        ] {
            assert!(two("a", bad).is_err(), "{bad}");
        }
        let none = Config::parse(HEAD).unwrap();
        assert!(none.check().is_err());
    }
}
