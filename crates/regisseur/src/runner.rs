//! The runner: one agent's sessions, turn by turn, through its harness
//! adapter (docs/design/regisseur.md#the-runner). It knows a VM, a harness
//! and an inbox, and nothing about tickets or rules: what a turn came to, it
//! reports, and regisseur decides.
//!
//! Each turn's prompt is the messages in the agent's inbox. With none, it
//! waits, for as long as it takes: an answer, a nudge, a review.

use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::sync::{mpsc, watch};

use crate::harness::{Harness, Outcome};
use crate::host::Host;
use crate::instance::Budget;
use crate::state::Agent;

/// The largest prompt in one turn: an argument can't be much longer
/// (Linux's limit is 128 KiB). More messages wait for the next turn.
const PROMPT_LIMIT: usize = 100 << 10;
/// How long one wait on the inbox lasts before checking for a stop. Long:
/// each wait is a sudo session in the host's journal, and removing an agent
/// doesn't wait on it (its VM goes, and the wait ends with it).
const WAIT: u64 = 300;

/// What the runner tells regisseur.
#[derive(Debug)]
pub enum Report {
    /// Its own fields of the agent changed: save them.
    Progress(Box<Agent>),
    /// A turn ended.
    Turn {
        vm: String,
        outcome: Option<Outcome>,
        /// The question it asked this turn, if it did: a type in
        /// `wait_after`, accepted by mime.
        asked: Option<String>,
        /// Its ready-for-review this turn, if it sent one. mime hands
        /// system's copy over once; this one is from the record.
        ready: Option<Value>,
        /// How long the turn took.
        seconds: u64,
        /// For a turn of notes only: whether its workspace's HEAD moved
        /// during it (true too when that couldn't be told).
        moved: bool,
    },
    /// It can't go on; the ticket is blocked, with why.
    Blocked {
        vm: String,
        kind: &'static str,
        reason: String,
    },
}

pub struct Runner {
    pub host: Host,
    pub agent: Agent,
    pub harness: Harness,
    pub budget: Budget,
    /// The commit author: the role's App bot, naming the role and the VM.
    pub author: (String, String),
    /// What the first prompt says before the messages.
    pub preamble: String,
    pub wait_after: Vec<String>,
    pub reports: mpsc::UnboundedSender<Report>,
    pub stop: watch::Receiver<bool>,
}

/// Messages as a prompt, as `claude-vm` gives them.
/// The types of the messages, in order, without repeats.
pub fn turn_for(messages: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in messages.iter().filter_map(|m| m["type"].as_str()) {
        if !out.iter().any(|o| o == t) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn render(messages: &[Value]) -> String {
    let mut out = String::from("Messages for you arrived on the bus:\n\n");
    for m in messages {
        let refs: Vec<&str> = m["refs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let about = if refs.is_empty() {
            String::new()
        } else {
            format!(" about {}", refs.join(", "))
        };
        let id = m["id"].as_str().unwrap_or("?");
        let ty = m["type"].as_str().unwrap_or("?");
        // A note's id is what the reply names.
        let how = if ty == "note" {
            let refs = if refs.is_empty() {
                "the note's refs".to_string()
            } else {
                refs.join(" --ref ")
            };
            format!(
                " (a note, not a new task: answer it with a reply to human, with \"note\": \"{id}\" in its body and --ref {refs}; the mime skill shows how)"
            )
        } else {
            String::new()
        };
        out.push_str(&format!(
            "From {}, {ty} {id}{how}{about}:\n{}\n\n",
            m["from"].as_str().unwrap_or("?"),
            serde_json::to_string_pretty(&m["body"]).unwrap_or_default()
        ));
    }
    out.push_str("Carry on with your task.");
    out
}

/// Whether there's nothing to start a turn on: no messages, or only
/// `proposed` (regisseur's answer to a proposed ticket).
pub fn only_proposed(pending: &[Value]) -> bool {
    pending.iter().all(|m| m["type"] == "proposed")
}

/// As many of `pending`'s messages, from the front, as fit in one prompt:
/// always at least one.
fn batch(pending: &[Value]) -> usize {
    let mut size = 0;
    for (i, m) in pending.iter().enumerate() {
        size += m.to_string().len() + 200;
        if size > PROMPT_LIMIT && i > 0 {
            return i;
        }
    }
    pending.len()
}

impl Runner {
    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    fn progress(&self) {
        let _ = self
            .reports
            .send(Report::Progress(Box::new(self.agent.clone())));
    }

    fn blocked(&self, kind: &'static str, reason: String) {
        let _ = self.reports.send(Report::Blocked {
            vm: self.agent.vm.clone(),
            kind,
            reason,
        });
    }

    /// Runs until stopped, or until the agent can't go on.
    pub async fn run(mut self) {
        let vm = self.agent.vm.clone();
        let mut redo = self.agent.in_turn.then(|| {
            "Your last turn was cut short, as regisseur restarted. Carry on with your task."
                .to_string()
        });
        loop {
            if self.stopped() {
                return;
            }
            let prompt = match redo.take() {
                Some(p) => p,
                None => match self.next_messages().await {
                    Some(p) => p,
                    None => return,
                },
            };
            // Stopped while it waited: what it took stays pending in the
            // agent's saved state, which was saved before it was taken.
            if self.stopped() {
                return;
            }
            let budget = &self.budget;
            if self.agent.turns >= budget.turns {
                return self.blocked(
                    "budget-turns",
                    format!("its budget of {} turns is spent", budget.turns),
                );
            }
            if self.agent.tokens >= budget.tokens {
                return self.blocked(
                    "budget-tokens",
                    format!(
                        "its budget of {} tokens is spent ({} used)",
                        budget.tokens, self.agent.tokens
                    ),
                );
            }
            let mark = match self.host.last_id().await {
                Ok(m) => m,
                Err(e) => {
                    redo = Some(prompt);
                    eprintln!("regisseur: {vm}: reading mime's record: {e}");
                    tokio::time::sleep(Duration::from_secs(WAIT)).await;
                    continue;
                }
            };

            // For a turn of notes: where the workspace is, to tell whether the
            // turn pushed anything.
            let head = if self.agent.note_turn {
                self.head().await
            } else {
                None
            };
            self.agent.in_turn = true;
            self.progress();
            let began = std::time::Instant::now();
            let ran = self.turn(&prompt).await;
            let seconds = began.elapsed().as_secs();
            self.agent.in_turn = false;
            self.agent.turns += 1;
            let outcome = match ran {
                Turn::Stopped => {
                    self.progress();
                    return;
                }
                Turn::TimedOut => {
                    self.progress();
                    return self.blocked(
                        "turn-timeout",
                        format!(
                            "a turn ran longer than {} minutes, and was stopped",
                            self.budget.turn_minutes
                        ),
                    );
                }
                Turn::Ran(o) => o,
            };
            if let Some(o) = &outcome {
                self.agent.tokens += o.tokens;
                if let Some(s) = &o.session {
                    self.agent.session = Some(s.clone());
                }
            }
            self.progress();

            // What it said this turn, from mime's record.
            let sent: Vec<Value> = match self.host.sent_by(&vm).await {
                Ok(all) => all
                    .into_iter()
                    .filter(|m| m["outcome"] == "accepted")
                    .filter(|m| {
                        mark.as_deref()
                            .is_none_or(|k| m["id"].as_str().is_some_and(|i| i > k))
                    })
                    .collect(),
                Err(e) => {
                    eprintln!("regisseur: {vm}: reading mime's record: {e}");
                    Vec::new()
                }
            };
            let asked = sent
                .iter()
                .rev()
                .find(|m| self.wait_after.iter().any(|t| m["type"] == t.as_str()))
                .and_then(|m| m["id"].as_str())
                .map(String::from);
            let ready = sent
                .iter()
                .rev()
                .find(|m| m["type"] == "ready-for-review")
                .cloned();
            let failed = match &outcome {
                None => Some("its output wasn't what the harness prints".to_string()),
                Some(o) if o.failed => Some(o.result.clone()),
                _ => None,
            };
            let moved = if self.agent.note_turn {
                head.is_none() || self.head().await != head
            } else {
                true
            };
            let _ = self.reports.send(Report::Turn {
                vm: vm.clone(),
                outcome,
                asked,
                ready,
                seconds,
                moved,
            });
            match failed {
                Some(why) => {
                    self.agent.failures += 1;
                    self.progress();
                    if self.agent.failures >= 2 {
                        return self.blocked(
                            "turn-failed",
                            format!("two turns in a row failed; the last: {why}"),
                        );
                    }
                    redo = Some(format!(
                        "Your last turn ended with an error: {why}\n\nCarry on with your task."
                    ));
                }
                None if self.agent.failures > 0 => {
                    self.agent.failures = 0;
                    self.progress();
                }
                None => {}
            }
        }
    }

    /// The commit its workspace is at, if that can be told.
    async fn head(&self) -> Option<String> {
        let argv: Vec<String> = [
            "runuser",
            "-u",
            &self.harness.user,
            "--",
            "git",
            "-C",
            &self.agent.workspace,
            "rev-parse",
            "HEAD",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = self.host.exec(&self.agent.vm, &argv).await.ok()?;
        let head = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.code == Some(0) && !head.is_empty()).then_some(head)
    }

    /// The next prompt: what's pending, or what arrives, waiting as long as
    /// it takes. None if stopped meanwhile.
    async fn next_messages(&mut self) -> Option<String> {
        let vm = self.agent.vm.clone();
        // A `proposed` is an answer, not work: held until something else
        // arrives, so it costs no turn and wakes nobody in review.
        while only_proposed(&self.agent.pending) {
            if self.stopped() {
                return None;
            }
            match self.host.wait(&vm, WAIT).await {
                Ok(m) if m.is_empty() => {}
                Ok(m) => {
                    self.agent.pending.extend(m);
                    self.progress();
                }
                Err(e) => {
                    eprintln!("regisseur: {vm}: waiting on its inbox: {e}");
                    let mut stop = self.stop.clone();
                    let _ = tokio::time::timeout(Duration::from_secs(WAIT), stop.changed()).await;
                }
            }
        }
        let n = batch(&self.agent.pending);
        let messages: Vec<Value> = self.agent.pending.drain(..n).collect();
        if let Some(id) = messages.last().and_then(|m| m["id"].as_str()) {
            self.agent.seen = Some(id.to_string());
        }
        self.agent.note_turn = messages.iter().all(|m| m["type"] == "note");
        self.agent.turn_for = turn_for(&messages);
        let mut prompt = render(&messages);
        if self.agent.session.is_none() {
            prompt = format!("{}\n\n{prompt}", self.preamble);
        }
        Some(prompt)
    }

    /// One turn, in the VM, as the harness's user, in its home.
    async fn turn(&mut self, prompt: &str) -> Turn {
        let h = &self.harness;
        let mut argv: Vec<String> = [
            "runuser",
            "-u",
            &h.user,
            "--",
            "bash",
            "-c",
            "cd && exec env \"$@\" </dev/null",
            "regisseur",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for (k, v) in &h.env {
            argv.push(format!("{k}={v}"));
        }
        let (name, email) = &self.author;
        for k in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
            argv.push(format!("{k}={name}"));
        }
        for k in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
            argv.push(format!("{k}={email}"));
        }
        argv.extend(h.argv(prompt, self.agent.session.as_deref()));

        let mut child = match self.host.spawn_exec(&self.agent.vm, &argv) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("regisseur: {}: {e}", self.agent.vm);
                return Turn::Ran(None);
            }
        };
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let read = async {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let _ = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
            (out, err)
        };
        let limit = Duration::from_secs(self.budget.turn_minutes * 60);
        let mut stop = self.stop.clone();
        let stopping = async {
            while !*stop.borrow() {
                if stop.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        };
        let ended = tokio::select! {
            r = tokio::time::timeout(limit, read) => r.ok(),
            _ = stopping => {
                terminate(&child);
                let _ = child.wait().await;
                return Turn::Stopped;
            }
        };
        let Some((out, err)) = ended else {
            terminate(&child);
            let _ = child.wait().await;
            return Turn::TimedOut;
        };
        let _ = child.wait().await;
        let outcome = self.harness.outcome(&out);
        if outcome.is_none() {
            eprintln!(
                "regisseur: {}: a turn printed no result: {}",
                self.agent.vm,
                String::from_utf8_lossy(&err).trim()
            );
        }
        Turn::Ran(outcome)
    }
}

enum Turn {
    Ran(Option<Outcome>),
    TimedOut,
    Stopped,
}

/// Ends a turn: sudo hands SIGTERM to jete, whose session ends, and
/// jete-agent kills the program's whole process group in the VM.
fn terminate(child: &tokio::process::Child) {
    if let Some(pid) = child
        .id()
        .and_then(|p| rustix::process::Pid::from_raw(p as i32))
    {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prompts() {
        let m = json!({"id": "01A", "from": "human", "type": "answer", "refs": ["https://x/1"],
                       "body": {"text": "Yes."}});
        let p = render(std::slice::from_ref(&m));
        assert!(!p.contains("a note"), "{p}");
        assert!(
            p.contains("From human, answer 01A about https://x/1:"),
            "{p}"
        );
        assert!(p.contains("\"text\": \"Yes.\""), "{p}");

        let n = json!({"id": "01N", "from": "human", "type": "note", "refs": ["https://x/1"],
                       "body": {"text": "Hi."}});
        let p = render(&[n]);
        assert!(
            p.contains("(a note, not a new task: answer it with a reply to human, with \"note\": \"01N\" in its body and --ref https://x/1; the mime skill shows how)"),
            "{p}"
        );

        let ty = |t: &str| json!({"type": t});
        assert_eq!(
            turn_for(&[ty("answer"), ty("note"), ty("answer")]),
            ["answer", "note"]
        );

        let big = json!({"body": {"text": "x".repeat(60 << 10)}});
        assert_eq!(batch(&[m.clone(), m.clone()]), 2);
        assert_eq!(batch(&[big.clone(), big.clone(), big.clone()]), 1);
        assert_eq!(batch(std::slice::from_ref(&big)), 1);
    }
}
