//! barre's viewers, one per host of the pool: the home host's is a socket,
//! another host's is `ssh` to the `webapp` user there, whose forced command
//! is `barre viewer-proxy` (docs/design/web-app.md, "Every host's barre").
//! With more than one host each line is tagged with the host it came from;
//! with one, nothing is added.

use std::sync::Arc;

use serde_json::Value;

use crate::config::Config;
use crate::upstream::{Ssh, Upstream};

#[derive(Clone)]
pub struct BarreHost {
    pub name: String,
    pub upstream: Upstream,
}

impl BarreHost {
    /// When the host went unreachable (ms) and why, if it is.
    pub fn unreachable(&self) -> Option<(i64, String)> {
        self.upstream.health.unreachable()
    }
}

#[derive(Clone)]
pub struct Barres {
    /// The home host first, then the others in the configuration's order.
    pub hosts: Vec<Arc<BarreHost>>,
}

impl Barres {
    /// `hosts`, the home host first. Their lines are tagged when there is
    /// more than one.
    pub fn new(hosts: Vec<(String, Upstream)>) -> Barres {
        let many = hosts.len() > 1;
        Barres {
            hosts: hosts
                .into_iter()
                .map(|(name, upstream)| {
                    Arc::new(BarreHost {
                        upstream: if many {
                            upstream.tagged(&name)
                        } else {
                            upstream
                        },
                        name,
                    })
                })
                .collect(),
        }
    }

    /// Only the home host, over its socket.
    pub fn home_only(home: Upstream) -> Barres {
        Barres::new(vec![("home".into(), home)])
    }

    pub fn from_config(config: &Config) -> Barres {
        let mut hosts = vec![(
            config.home.clone(),
            Upstream::new("barre", &config.barre_socket),
        )];
        for h in &config.barre_hosts {
            hosts.push((
                h.name.clone(),
                Upstream::over_ssh(
                    "barre",
                    Ssh {
                        program: "ssh".into(),
                        dest: h.ssh.clone(),
                        key: config.ssh_key.clone(),
                        known_hosts: config.ssh_known_hosts.clone(),
                        control_dir: config.ssh_run_dir.clone(),
                    },
                ),
            ));
        }
        Barres::new(hosts)
    }

    pub fn home(&self) -> &Arc<BarreHost> {
        &self.hosts[0]
    }

    pub fn many(&self) -> bool {
        self.hosts.len() > 1
    }

    /// The host `name` names.
    pub fn host(&self, name: &str) -> Option<&Arc<BarreHost>> {
        self.hosts.iter().find(|h| h.name == name)
    }

    /// Each host's state, for the page: `{name, reachable, since, error}`.
    pub fn states(&self) -> Vec<Value> {
        self.hosts
            .iter()
            .map(|h| {
                let down = h.unreachable();
                serde_json::json!({
                    "name": h.name,
                    "reachable": down.is_none(),
                    "since": down.as_ref().map(|(at, _)| crate::metrics::iso(*at)),
                    "error": down.map(|(_, e)| e),
                })
            })
            .collect()
    }
}
