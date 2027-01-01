//! What regisseur keeps that isn't in git or on GitHub: one file per agent,
//! and what it last saw of each ticket.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ticket::State;

fn other() -> String {
    "other".into()
}

/// An ask the agent waits on the human for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wait {
    /// The ask's message id.
    pub message: String,
    /// `question` or `ready-for-review`.
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Active,
    /// Its VM is stopped, disk kept, and it holds no slot; a message wakes
    /// it. `parked_since` and `parked_reason` say when and why.
    Parked,
    /// Stopped, VM kept for the human to look at.
    Blocked {
        reason: String,
        /// Why, in a word: `budget-turns`, `budget-tokens`, `turn-timeout`,
        /// `turn-failed`, `no-progress`, `vm-gone`, `spawn-failed`,
        /// `wake-failed`, `other`.
        #[serde(default = "other")]
        kind: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ready {
    /// The message's id.
    pub id: String,
    pub pull_request: String,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub vm: String,
    pub ticket: String,
    pub role: String,
    pub repo: String,
    pub branch: String,
    pub workspace: String,
    pub harness: String,
    pub status: Status,
    /// The host its VM is on, by name. None for an agent saved before hosts
    /// were listed: it belongs to the home host. An agent never moves.
    #[serde(default)]
    pub host: Option<String>,
    /// The program's session, once it has one.
    #[serde(default)]
    pub session: Option<String>,
    /// The last message id it was given, so questions from before aren't
    /// waited on.
    #[serde(default)]
    pub seen: Option<String>,
    /// Messages taken from its inbox and not yet given to it.
    #[serde(default)]
    pub pending: Vec<Value>,
    #[serde(default)]
    pub turns: u32,
    #[serde(default)]
    pub tokens: u64,
    /// Whether a turn was running: if regisseur stopped meanwhile, the next
    /// one says it was cut short.
    #[serde(default)]
    pub in_turn: bool,
    /// The messages the running turn was started with, until it ends: a turn
    /// cut short is redone with them. `pending` is what no turn has yet.
    #[serde(default)]
    pub turn_messages: Vec<Value>,
    /// Turns in a row that failed.
    #[serde(default)]
    pub failures: u32,
    /// Times it ended a turn without asking or sending ready-for-review.
    #[serde(default)]
    pub nudges: u32,
    /// Its question waiting for the human, by message id.
    #[serde(default)]
    pub asked: Option<String>,
    /// Its open questions posted to a room, oldest first, by message id. The
    /// first is `asked` while there are any; an answer in the room closes one.
    #[serde(default)]
    pub asks: Vec<String>,
    /// What it waits on the human for: its question, or its accepted
    /// ready-for-review. Separate from `status`, and from `asked`, which the
    /// runner's nudges read.
    #[serde(default)]
    pub waiting: Option<Wait>,
    /// What its last ready-for-review said, until it's checked.
    #[serde(default)]
    pub ready: Option<Ready>,
    /// The last ready-for-review checked, by id: each is checked once.
    #[serde(default)]
    pub checked: Option<String>,
    /// The last review sent to it, by message id: a ready-for-review older
    /// than this was overtaken. None for an agent saved before, or none sent.
    #[serde(default)]
    pub review_sent: Option<String>,
    /// The newest review of its pull request passed to it, by GitHub's id.
    #[serde(default)]
    pub reviews_seen: u64,
    /// The commit of main its branch was last brought up to, or found
    /// conflicting with.
    #[serde(default)]
    pub main: Option<String>,
    /// The turn that's running, or the last one, was for notes only: the
    /// runner's.
    #[serde(default)]
    pub note_turn: bool,
    /// The types of the messages that turn was started on, in order, without
    /// repeats: the runner's.
    #[serde(default)]
    pub turn_for: Vec<String>,
    /// A note took the ticket out of review for a turn, and it hasn't come
    /// back, or been judged to stay out, yet: regisseur's.
    #[serde(default)]
    pub woken: bool,
    /// When it was parked, and why: the policy key that did it, `making-room`
    /// or `host-restart`. Only while it's parked.
    #[serde(default)]
    pub parked_since: Option<String>,
    #[serde(default)]
    pub parked_reason: Option<String>,
    /// When it was parked, in epoch seconds: compared with the host's boot.
    #[serde(default)]
    pub parked_at: Option<u64>,
    /// When its last turn ended, or it was woken, in epoch seconds: what
    /// parking counts idle from. None until a first turn has ended.
    #[serde(default)]
    pub idle_since: Option<u64>,
    /// When it was last woken, in epoch seconds.
    #[serde(default)]
    pub woken_at: Option<u64>,
    pub started: String,
}

impl Agent {
    /// Whether it delivers messages (a lead), not a pull request: it has
    /// no branch.
    /// Whether its VM runs, so it holds a slot: not parked, and not left
    /// stopped by a failed wake.
    pub fn holds_slot(&self) -> bool {
        match &self.status {
            Status::Parked => false,
            Status::Blocked { kind, .. } => kind != "wake-failed",
            Status::Active => true,
        }
    }

    pub fn delivers_messages(&self) -> bool {
        self.branch.is_empty()
    }
}

pub struct Store {
    dir: PathBuf,
}

/// Writes `value` to `path` whole, or not at all.
fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path)
}

/// What regisseur last knew of a ticket: the state it saw or wrote, and when
/// it first saw it, which orders the queue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub state: State,
    pub first_seen: u64,
}

/// What a schedule last did: kept here, not read from the work repo, so a
/// draft the human discarded isn't made again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Last {
    /// The latest scheduled time dealt with, ran or skipped (epoch seconds):
    /// nothing at or before it is looked at again.
    pub handled: i64,
    /// The latest scheduled time that ran, and its ticket.
    #[serde(default)]
    pub ran: Option<i64>,
    #[serde(default)]
    pub ticket: Option<String>,
    /// The cron and zone `handled` was worked out under: another starts the
    /// schedule from now.
    #[serde(default)]
    pub timing: String,
    /// Paused when last looked at: resuming starts it from now.
    #[serde(default)]
    pub paused: bool,
}

impl Store {
    pub fn new(dir: &Path) -> io::Result<Store> {
        std::fs::create_dir_all(dir.join("agents"))?;
        Ok(Store {
            dir: dir.to_path_buf(),
        })
    }

    pub fn agents(&self) -> io::Result<BTreeMap<String, Agent>> {
        let mut out = BTreeMap::new();
        for e in std::fs::read_dir(self.dir.join("agents"))? {
            let p = e?.path();
            if p.extension().is_some_and(|x| x == "json") {
                let a: Agent = serde_json::from_slice(&std::fs::read(&p)?).map_err(|e| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", p.display()))
                })?;
                out.insert(a.vm.clone(), a);
            }
        }
        Ok(out)
    }

    pub fn save(&self, a: &Agent) -> io::Result<()> {
        write(&self.dir.join("agents").join(format!("{}.json", a.vm)), a)
    }

    /// The last message to system that was handled and saved.
    pub fn system_after(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join("system-after"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn save_system_after(&self, id: &str) -> io::Result<()> {
        let path = self.dir.join("system-after");
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, format!("{id}\n"))?;
        std::fs::rename(&tmp, path)
    }

    pub fn forget(&self, vm: &str) -> io::Result<()> {
        match std::fs::remove_file(self.dir.join("agents").join(format!("{vm}.json"))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub fn known(&self) -> BTreeMap<String, Known> {
        std::fs::read(self.dir.join("tickets.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn schedules(&self) -> BTreeMap<String, Last> {
        std::fs::read(self.dir.join("schedules.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save_schedules(&self, k: &BTreeMap<String, Last>) -> io::Result<()> {
        write(&self.dir.join("schedules.json"), k)
    }

    pub fn save_known(&self, k: &BTreeMap<String, Known>) -> io::Result<()> {
        write(&self.dir.join("tickets.json"), k)
    }
}

impl Agent {
    /// Whether its ready-for-review counts: see `lifecycle::ready_counts`.
    pub fn ready_counts(&self) -> bool {
        crate::lifecycle::ready_counts(
            self.ready.as_ref().map(|r| r.id.as_str()),
            self.checked.as_deref(),
            self.review_sent.as_deref(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_block_without_a_kind_is_other() {
        let s: Status = serde_json::from_str(r#"{"blocked":{"reason":"x"}}"#).unwrap();
        assert_eq!(
            s,
            Status::Blocked {
                reason: "x".into(),
                kind: "other".into()
            }
        );
    }

    #[test]
    fn an_agent_saved_before_hosts_loads_with_no_host() {
        let dir = std::env::temp_dir().join(format!("regisseur-oldstate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::new(&dir).unwrap();
        let a = serde_json::json!({"vm": "old", "ticket": "t", "role": "worker", "repo": "o/r",
            "branch": "b", "workspace": "/w", "harness": "claude-code", "status": "active",
            "started": "2026-01-01T00:00:00Z"});
        std::fs::write(dir.join("agents/old.json"), a.to_string()).unwrap();
        let agents = store.agents().unwrap();
        assert_eq!(agents.values().next().unwrap().host, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
