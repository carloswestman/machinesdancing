//! regisseur, the control plane: turns queued tickets into agents, runs the
//! work through its states, and removes the agents when it's merged or
//! stopped (docs/design/regisseur.md).
//!
//! It works through the other tools' commands (`barre-vm`, `mime`,
//! `jete exec`, `github-token`), run with sudo, as `claude-vm` does, and
//! keeps what should be (the tickets, in the work repo) and what is (VMs,
//! pull requests, messages) in step with a reconcile loop.

pub mod author;
pub mod control;
pub mod events;
pub mod github;
pub mod harness;
pub mod host;
pub mod instance;
pub mod instructions;
pub mod lifecycle;
pub mod parking;
pub mod runner;
pub mod serve;
pub mod skills;
pub mod state;
pub mod ticket;
pub mod work;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Where regisseur keeps its state: clones and agents.
pub const STATE_DIR: &str = "/var/lib/regisseur";
/// Where its control socket is.
pub const RUN_DIR: &str = "/run/regisseur";
pub const CONTROL: &str = "control.sock";
/// The viewer socket, beside it, for `regisseur serve --viewer-group`.
pub const VIEWER: &str = "viewer.sock";
/// Its own configuration, from Ansible: which instance, which App.
pub const CONFIG: &str = "/etc/regisseur/config.toml";

/// The time now, as regisseur writes it.
pub fn now() -> String {
    OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .unwrap()
        .format(&Rfc3339)
        .unwrap()
}

/// Seconds since the epoch.
pub fn epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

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
