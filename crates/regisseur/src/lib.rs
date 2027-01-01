//! regisseur, the control plane: turns queued tickets into agents, runs the
//! work through its states, and removes the agents when it's merged or
//! stopped (docs/design/regisseur.md).
//!
//! It works through the other tools' commands (`barre-vm`, `mime`,
//! `jete exec`, `github-token`), run with sudo, as `claude-vm` does, and
//! keeps what should be (the tickets, in the work repo) and what is (VMs,
//! pull requests, messages) in step with a reconcile loop.

pub mod author;
pub mod clock;
pub mod control;
pub mod events;
pub mod github;
pub mod harness;
pub mod host;
pub mod inbox;
pub mod instance;
pub mod instructions;
pub mod lifecycle;
pub mod message_types;
pub mod parking;
pub mod rooms;
pub mod runner;
pub mod schedule;
pub mod serve;
pub mod skills;
pub mod state;
pub mod ticket;
pub mod work;

/// Where the instances' state is, one directory each (`regisseur@NAME`):
/// clones and agents.
pub const STATE_DIR: &str = "/var/lib/regisseur";
/// Where the instances' runtime directories are, one each: the sockets.
pub const RUN_DIR: &str = "/run/regisseur";
pub const CONTROL: &str = "control.sock";
/// The viewer socket, beside it, for `regisseur serve --viewer-group`.
pub const VIEWER: &str = "viewer.sock";
/// Where the instances' configurations are, `NAME.toml` each, from Ansible:
/// which instance, which App.
pub const CONFIG_DIR: &str = "/etc/regisseur";

/// Whether `s` is a ticket id or a role name: lowercase letters, digits and
/// dashes, starting with a letter or digit.
pub fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
}

/// Whether `s` is OWNER/REPO, as GitHub allows them.
pub fn is_repo(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && !p.starts_with('.')
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    matches!(s.split_once('/'), Some((o, r)) if ok(o) && ok(r))
}

/// The instances with a regisseur under `root` (`/run/regisseur`): one
/// directory each, by name.
pub fn instances(root: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// The control socket a client command goes to: the named instance's under
/// `root`, or the host's only one's. With none running, or several and no
/// name, why not, naming the choices.
pub fn control_socket(
    root: &std::path::Path,
    instance: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    let all = instances(root);
    let name = match instance {
        Some(n) => {
            if !is_name(n) {
                return Err(format!("{n:?} isn't an instance's name"));
            }
            if !all.iter().any(|a| a == n) {
                return Err(if all.is_empty() {
                    format!(
                        "no regisseur is running for {n:?} ({} is empty)",
                        root.display()
                    )
                } else {
                    format!(
                        "no regisseur for the instance {n:?} on this host; its instances: {}",
                        all.join(", ")
                    )
                });
            }
            n.to_string()
        }
        None => match all.as_slice() {
            [one] => one.clone(),
            [] => {
                return Err(format!(
                    "no regisseur is running on this host ({} is empty)",
                    root.display()
                ));
            }
            _ => {
                return Err(format!(
                    "this host has several instances: say which with --instance NAME ({})",
                    all.join(", ")
                ));
            }
        },
    };
    Ok(root.join(name).join(CONTROL))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(names: &[&str]) -> std::path::PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "regisseur-instances-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in names {
            std::fs::create_dir_all(dir.join(n)).unwrap();
        }
        dir
    }

    #[test]
    fn the_flag_picks_the_instances_socket() {
        let r = root(&["a", "b"]);
        assert_eq!(
            control_socket(&r, Some("b")).unwrap(),
            r.join("b").join("control.sock")
        );
        let e = control_socket(&r, Some("c")).unwrap_err();
        assert!(e.contains("a, b"), "{e}");
        assert!(control_socket(&r, Some("../x")).is_err());
    }

    #[test]
    fn one_instance_may_be_left_out() {
        let r = root(&["only"]);
        assert_eq!(
            control_socket(&r, None).unwrap(),
            r.join("only").join("control.sock")
        );
    }

    #[test]
    fn several_instances_without_the_flag_are_refused_and_named() {
        let r = root(&["a", "b"]);
        let e = control_socket(&r, None).unwrap_err();
        assert!(e.contains("--instance") && e.contains("a, b"), "{e}");
        assert!(control_socket(&root(&[]), None).is_err());
    }
}
