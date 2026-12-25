//! `barre credential-serve`: the forced command of the `agent-credentials`
//! user on a host that isn't the home host. The home host's
//! `agent-credentials` mints a VM's credentials and delivers each one here,
//! over SSH, as `ssh -T agent-credentials@HOST VM NAME`, the value on
//! standard input (docs/design/pool.md#credentials-stay-on-the-home-host).
//!
//! sshd puts what the caller asked for in `SSH_ORIGINAL_COMMAND`, so the
//! caller chooses nothing but the VM and the name. Both are checked here,
//! and the value is written where `barre credential` writes it, under
//! `/run/barre/credentials`: never in `/etc`.

use std::io::{self, Read};
use std::path::Path;

use crate::{credentials, policy};

/// A VM's id, as jete makes it: eight lowercase hex digits.
fn is_vm_id(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn refuse(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

/// What the caller asked for: `VM NAME`, exactly.
pub fn parse(original: Option<&str>) -> io::Result<(&str, &str)> {
    let original =
        original.ok_or_else(|| refuse("usage: ssh agent-credentials@HOST VM NAME".into()))?;
    let mut words = original.split(' ');
    match (words.next(), words.next(), words.next()) {
        (Some(vm), Some(name), None) if !vm.is_empty() && !name.is_empty() => {
            if !is_vm_id(vm) {
                return Err(refuse(format!("{vm:?} isn't a VM's id")));
            }
            Ok((vm, name))
        }
        _ => Err(refuse("usage: ssh agent-credentials@HOST VM NAME".into())),
    }
}

/// Sets the credential the caller asked for (`original`) from `input`: only
/// for a VM whose policy barre holds and whose interface is up (a VM jete has
/// running), and only a name one of that policy's rules gives a credential.
pub fn serve(
    policies: &Path,
    creds: &Path,
    original: Option<&str>,
    input: impl Read,
) -> io::Result<()> {
    let (vm, name) = parse(original)?;
    if !crate::rules::is_credential_name(name) {
        return Err(refuse(format!("bad credential name {name:?}")));
    }
    policy::prune(policies)?;
    credentials::prune(
        creds,
        &policy::read_all(policies)?
            .into_iter()
            .filter(|(_, p)| p.is_ok())
            .map(|(a, _)| a)
            .collect::<Vec<_>>(),
    )?;
    let (addr, policy) = policy::read_all(policies)?
        .into_iter()
        .find_map(|(a, p)| p.ok().filter(|p| p.vm == vm).map(|p| (a, p)))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{vm} isn't a VM running here"),
            )
        })?;
    if !policy
        .rules
        .iter()
        .any(|r| r.credential_name() == Some(name))
    {
        return Err(refuse(format!(
            "no rule of {vm}'s gives a credential {name}"
        )));
    }
    let mut value = Vec::new();
    input
        .take(credentials::LIMIT as u64 + 1)
        .read_to_end(&mut value)?;
    credentials::write(creds, addr, name, &value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Policy;
    use std::fs;
    use std::net::Ipv4Addr;

    struct Dirs(std::path::PathBuf);
    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A policy for VM `vm` on the loopback interface (always up), allowing
    /// `rules`, in fresh directories.
    fn setup(
        tag: &str,
        vm: &str,
        rules: &[&str],
        live: bool,
    ) -> (Dirs, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("barre-cs-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (p, c) = (root.join("policies"), root.join("credentials"));
        fs::create_dir_all(&p).unwrap();
        fs::create_dir_all(&c).unwrap();
        let policy = Policy {
            vm: vm.into(),
            interface: if live { "lo" } else { "no-such-if" }.into(),
            ifindex: 1,
            rules: rules.iter().map(|r| r.parse().unwrap()).collect(),
        };
        policy::write(&p, Ipv4Addr::new(127, 0, 0, 2), &policy).unwrap();
        (Dirs(root), p, c)
    }

    fn put(p: &Path, c: &Path, original: Option<&str>, value: &[u8]) -> io::Result<()> {
        serve(p, c, original, value)
    }

    #[test]
    fn a_running_vm_gets_a_credential_its_rules_name() {
        let (_d, p, c) = setup("ok", "ab12cd34", &["api.example.com@token"], true);
        put(&p, &c, Some("ab12cd34 token"), b"Authorization: Bearer x\n").unwrap();
        let got = credentials::read(&c, Ipv4Addr::new(127, 0, 0, 2), "token").unwrap();
        assert_eq!(got.1, "Bearer x");
    }

    #[test]
    fn a_bad_vm_is_refused() {
        let (_d, p, c) = setup("vm", "ab12cd34", &["api.example.com@token"], true);
        for bad in [
            "ffffffff token",  // not running here
            "127.0.0.2 token", // an address, not an id
            "AB12CD34 token",  // not lowercase
            "ab12cd3 token",   // too short
            "../../x token",
        ] {
            assert!(put(&p, &c, Some(bad), b"A: b").is_err(), "{bad}");
        }
        // A VM whose interface is gone isn't running.
        let (_d2, p2, c2) = setup("gone", "ab12cd34", &["api.example.com@token"], false);
        let e = put(&p2, &c2, Some("ab12cd34 token"), b"A: b").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
    }

    #[test]
    fn a_bad_name_is_refused() {
        let (_d, p, c) = setup("name", "ab12cd34", &["api.example.com@token"], true);
        for bad in [
            "ab12cd34 ../x",
            "ab12cd34 other",
            "ab12cd34 to/ken",
            "ab12cd34 token extra",
        ] {
            assert!(put(&p, &c, Some(bad), b"A: b").is_err(), "{bad}");
        }
        assert!(!c.join("127.0.0.2/token").exists());
    }

    #[test]
    fn a_too_long_value_is_refused() {
        let (_d, p, c) = setup("long", "ab12cd34", &["api.example.com@token"], true);
        let mut v = b"Authorization: ".to_vec();
        v.resize(credentials::LIMIT + 100, b'a');
        let e = put(&p, &c, Some("ab12cd34 token"), &v).unwrap_err();
        assert!(e.to_string().contains("too long"), "{e}");
        assert!(!c.join("127.0.0.2/token").exists());
    }

    #[test]
    fn no_args_is_refused() {
        let (_d, p, c) = setup("none", "ab12cd34", &["api.example.com@token"], true);
        for bad in [None, Some(""), Some("ab12cd34"), Some(" token")] {
            assert!(put(&p, &c, bad, b"A: b").is_err(), "{bad:?}");
        }
    }
}
