//! regisseur's reading of the agents' inboxes (docs/design/reconcile.md,
//! step 3). One wait per agent with a runner, run by regisseur: what it
//! returns comes into the loop as `Report::Inbox`, which merges it into the
//! agent's `pending`, saves, and only then has it acknowledged. Unsaved isn't
//! acknowledged, so a crash between the two reads it again, and `merge`'s
//! skipping makes that harmless.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::host::Host;
use crate::runner::Report;
use crate::state::Agent;

/// How long one wait on the inbox lasts before it's started again. Long:
/// each wait is a sudo session in the host's journal, and removing an agent
/// doesn't wait on it (its VM goes, and the wait ends with it).
pub const WAIT: u64 = 300;
/// How long to wait before asking again after the inbox couldn't be read.
pub const WAIT_ERROR: u64 = 300;

static WAIT_IDS: AtomicU64 = AtomicU64::new(1);

/// A running wait.
pub struct Inbox {
    pub wait_id: u64,
    task: JoinHandle<()>,
}

impl Inbox {
    /// Starts reading `vm`'s inbox after `place`. First acknowledges `ack`
    /// (what the last result was, saved) and, after an error, backs off.
    /// Empty waits go round again inside the task: only messages or an error
    /// reach the loop.
    pub fn start(
        host: Host,
        reports: mpsc::UnboundedSender<Report>,
        vm: String,
        place: Option<String>,
        ack: Option<String>,
        delay: u64,
    ) -> Inbox {
        let wait_id = WAIT_IDS.fetch_add(1, Ordering::Relaxed);
        let task = tokio::spawn(async move {
            if delay > 0 {
                tokio::time::sleep(Duration::from_secs(delay)).await;
            }
            if let Some(id) = ack
                && let Err(e) = host.ack(&vm, &id).await
            {
                // Skipped by `after` meanwhile; the next ack removes it.
                eprintln!("regisseur: {vm}: acknowledging {id}: {e}");
            }
            let result = loop {
                match host.wait(&vm, place.as_deref(), WAIT).await {
                    Ok(m) if m.is_empty() => {}
                    r => break r,
                }
            };
            let _ = reports.send(Report::Inbox {
                vm,
                wait_id,
                result,
            });
        });
        Inbox { wait_id, task }
    }

    pub fn stop(self) {
        self.task.abort();
    }
}

/// Where the agent has got to in its inbox: the last message it has saved.
pub fn place(a: &Agent) -> Option<String> {
    a.pending
        .last()
        .and_then(|m| m["id"].as_str())
        .map(String::from)
        .or_else(|| a.seen.clone())
}

/// Adds to `a.pending` what's after its place and not there yet; returns
/// what was added, in order.
pub fn merge(a: &mut Agent, messages: Vec<Value>) -> Vec<Value> {
    let mut added = Vec::new();
    for m in messages {
        let Some(id) = m["id"].as_str() else {
            continue;
        };
        if place(a).is_some_and(|p| id <= p.as_str())
            || a.pending.iter().any(|p| p["id"] == m["id"])
        {
            continue;
        }
        a.pending.push(m.clone());
        added.push(m);
    }
    added
}

/// A turn took the messages `ids` (the front of `pending`): they leave it,
/// and `seen` is the last.
pub fn taken(a: &mut Agent, ids: &[String]) {
    a.pending
        .retain(|m| !m["id"].as_str().is_some_and(|i| ids.iter().any(|t| t == i)));
    if let Some(last) = ids.last() {
        a.seen = Some(last.clone());
    }
}

/// Up to where mime may be told the messages are saved: not past the first
/// room copy held (`wake: false`) that no turn has taken, which stays in
/// mime's inbox until one does. `last` is where it is without any held.
pub fn ack_point(a: &Agent, last: Option<String>) -> Option<String> {
    match a.pending.iter().position(crate::runner::held) {
        None => last,
        Some(0) => a.seen.clone(),
        Some(i) => a.pending[i - 1]["id"].as_str().map(String::from),
    }
}

/// The open question `m` answers, if it does: the human's `answer` posted to
/// a room, naming a question of `asks` with `re`, or with no `re` when there's
/// only one open. With two or more open and no `re`, it answers none of them
/// (the agent still gets it); an `re` that isn't in `asks` (another agent's
/// question) answers none either.
pub fn answers(asks: &[String], m: &Value) -> Option<String> {
    if m["type"] != "answer"
        || m["from"] != "human"
        || !m["to"].as_str().is_some_and(|t| t.starts_with("room:"))
    {
        return None;
    }
    match m["re"].as_str() {
        Some(re) => asks.iter().find(|q| *q == re).cloned(),
        None if asks.len() == 1 => asks.first().cloned(),
        None => None,
    }
}

/// Closes the questions of `a.asks` that `messages` answer; returns them.
pub fn close_asks(a: &mut Agent, messages: &[Value]) -> Vec<String> {
    let open = a.asks.clone();
    let closed: Vec<String> = messages.iter().filter_map(|m| answers(&open, m)).collect();
    a.asks.retain(|q| !closed.contains(q));
    closed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn m(id: &str) -> Value {
        json!({"id": id, "type": "note"})
    }

    fn agent() -> Agent {
        serde_json::from_value(json!({
            "vm": "v", "ticket": "t", "role": "worker", "repo": "o/r", "branch": "b",
            "workspace": "/w", "harness": "claude-code", "status": "active",
            "turns": 0, "tokens": 0, "started": ""
        }))
        .unwrap()
    }

    fn ids(a: &Agent) -> Vec<&str> {
        a.pending.iter().filter_map(|m| m["id"].as_str()).collect()
    }

    #[test]
    fn merge_skips_duplicates_and_ids_at_or_before_the_place() {
        let mut a = agent();
        a.seen = Some("02".into());
        let added = merge(&mut a, vec![m("01"), m("02"), m("03"), m("03"), m("04")]);
        assert_eq!(added.len(), 2);
        assert_eq!(ids(&a), ["03", "04"]);
        // Read again after a crash between saving and acknowledging.
        assert!(merge(&mut a, vec![m("03"), m("04")]).is_empty());
        assert_eq!(ids(&a), ["03", "04"]);
        assert_eq!(place(&a).as_deref(), Some("04"));
        // Out of order: before the place.
        assert!(merge(&mut a, vec![m("035")]).is_empty());
        assert_eq!(merge(&mut a, vec![m("05")]).len(), 1);
    }

    #[test]
    fn a_batch_taken_removes_exactly_its_ids_and_sets_seen() {
        let mut a = agent();
        merge(&mut a, vec![m("01"), m("02"), m("03")]);
        taken(&mut a, &["01".into(), "02".into()]);
        assert_eq!(ids(&a), ["03"]);
        assert_eq!(a.seen.as_deref(), Some("02"));
        // The place is the last pending, or else seen.
        assert_eq!(place(&a).as_deref(), Some("03"));
        taken(&mut a, &["03".into()]);
        assert!(a.pending.is_empty());
        assert_eq!(place(&a).as_deref(), Some("03"));
        // Nothing taken changes nothing.
        taken(&mut a, &[]);
        assert_eq!(a.seen.as_deref(), Some("03"));
        // What's already seen isn't added again.
        assert!(merge(&mut a, vec![m("03")]).is_empty());
    }
}
