//! The runner: one agent's sessions, turn by turn, through its harness
//! adapter (docs/design/regisseur.md#the-runner). It knows a VM, a harness
//! and an inbox, and nothing about tickets or rules: what a turn came to, it
//! reports, and regisseur decides.
//!
//! Each turn's prompt is the messages regisseur has handed it (`Control::Messages`:
//! regisseur reads the inbox, `crate::inbox`). With none, it waits, for as long
//! as it takes: an answer, a nudge, a review.

use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::sync::{mpsc, watch};

use crate::clock::Clock;
use crate::harness::{Harness, Outcome};
use crate::host::Host;
use crate::instance::Budget;
use crate::state::Agent;

/// The largest prompt in one turn: an argument can't be much longer
/// (Linux's limit is 128 KiB). More messages wait for the next turn.
const PROMPT_LIMIT: usize = 100 << 10;

/// How long to wait before trying again when mime's record couldn't be read.
const RETRY: u64 = 300;
/// Where a turn's wrapper records its pid in the VM (/run is cleared at boot,
/// as the VM's processes are).
/// How many times ending the old turn is tried, and the pause between.
const END_TRIES: u32 = 3;
#[cfg(not(test))]
const END_PAUSE: Duration = Duration::from_secs(3);
#[cfg(test)]
const END_PAUSE: Duration = Duration::from_millis(50);
pub const TURN_PID: &str = "/run/agent-turn.pid";
/// What ends the turn that pid belongs to, and what the harness's user (its
/// first argument) left: the turn's process group gets SIGTERM, then SIGKILL
/// after 10 s, then every process of the user is killed (tools started in a
/// group of their own, with setsid, are in none of the turn's). A zombie (state
/// Z, not yet reaped by a parent that may be on the far side of a cut session)
/// is gone. Exit 0 when nothing is left; 1, saying what is, if something is.
pub const END_TURN: &str = r#"f=/run/agent-turn.pid
[ -s "$f" ] || exit 0
p=$(cat "$f")
alive() { st=$(cat "/proc/$1/stat" 2>/dev/null) || return 1; st=${st##*) }; [ "${st%% *}" != Z ]; }
alive "$p" || exit 0
st=$(cat "/proc/$p/stat"); st=${st##*) }; set -- "$1" $st; g=$4
kill -TERM "-$g" 2>/dev/null
for i in $(seq 1 50); do alive "$p" || break; sleep 0.2; done
alive "$p" && { kill -KILL "-$g" 2>/dev/null; sleep 0.5; }
if [ -n "$1" ] && command -v pkill >/dev/null; then pkill -KILL -u "$1"; sleep 0.2; fi
alive "$p" && { echo "turn $p is still there: $(cat /proc/$p/stat)" >&2; exit 1; }
exit 0
"#;
/// How often an unreachable host is asked whether it answers again.
#[cfg(not(test))]
const HOST_POLL: Duration = Duration::from_secs(10);
#[cfg(test)]
const HOST_POLL: Duration = Duration::from_millis(200);

/// Resolves when stopped; never, if the sender is gone without stopping.
async fn stopping(stop: &mut watch::Receiver<bool>) {
    while !*stop.borrow() {
        if stop.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// What the runner tells regisseur.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // one report per turn: boxing each field buys nothing
pub enum Report {
    /// Its own fields of the agent changed: save them.
    Progress(Box<Progress>),
    /// What regisseur's wait on an agent's inbox came to (`crate::inbox`):
    /// `wait_id` names the wait, so one of a runner since removed is ignored.
    Inbox {
        vm: String,
        wait_id: u64,
        result: Result<Vec<Value>, String>,
    },
    /// A turn cut short (regisseur restarted) is starting again: sent just
    /// before the `Progress` that says it's in a turn, which regisseur can't
    /// tell from the saved state, already in a turn.
    Redo { vm: String },
    /// A turn ended.
    Turn {
        vm: String,
        outcome: Option<Outcome>,
        /// The question it asked this turn, if it did: a type in
        /// `wait_after`, accepted by mime.
        asked: Option<String>,
        /// Those of them it posted to a room (`to: "room:..."`), in order.
        room_asked: Box<Vec<String>>,
        /// Its ready-for-review this turn, if it sent one. mime hands
        /// system's copy over once; this one is from the record.
        ready: Option<Value>,
        /// How long the turn took.
        seconds: u64,
        /// Why it failed, if it did: what the redo prompt and the blocked
        /// reason say.
        failure: Option<String>,
        /// For a turn of notes only: whether its workspace's HEAD moved
        /// during it (true too when that couldn't be told).
        moved: bool,
    },
    /// Its answer to `Control::ParkIfIdle`: it's waiting, in no turn, with
    /// nothing to start one on, and holds off starting one until `Go`.
    ParkReady { vm: String },
    /// Its answer to `Control::ParkIfIdle` when it isn't: try again later.
    Busy { vm: String },
    /// Parked, it has something to start a turn on, and waits for `Go`.
    WakeNeeded { vm: String },
    /// It can't go on; the ticket is blocked, with why.
    Blocked {
        vm: String,
        kind: &'static str,
        reason: String,
    },
}

/// The runner's own fields of the agent. `pending` and `seen` are not among
/// them: only regisseur writes those, and `taken` says which messages a turn
/// is for.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub vm: String,
    pub session: Option<String>,
    pub turns: u32,
    pub tokens: u64,
    pub in_turn: bool,
    pub turn_messages: Vec<Value>,
    pub failures: u32,
    pub note_turn: bool,
    pub turn_for: Vec<String>,
    /// The ids of the messages taken from `pending` for a turn since the last
    /// report: regisseur removes them, and sets `seen` to the last.
    pub taken: Vec<String>,
}

impl Progress {
    pub fn of(a: &Agent) -> Progress {
        Progress {
            vm: a.vm.clone(),
            session: a.session.clone(),
            turns: a.turns,
            tokens: a.tokens,
            in_turn: a.in_turn,
            turn_messages: a.turn_messages.clone(),
            failures: a.failures,
            note_turn: a.note_turn,
            turn_for: a.turn_for.clone(),
            taken: Vec::new(),
        }
    }
}

/// What regisseur tells a runner, besides stopping it.
#[derive(Debug)]
pub enum Control {
    /// Park if idle: `turns` is how many turns the agent had when regisseur
    /// looked. If one has run since, regisseur's view is stale: `Busy`.
    ParkIfIdle { turns: u32 },
    /// The VM is up (or parking failed): start turns again.
    Go,
    /// New messages for `pending`, from regisseur's read of the inbox.
    Messages(Vec<Value>),
}

/// The runner's own bookkeeping.
#[derive(Default)]
pub struct Hold {
    /// The ids of the messages taken for a turn, not yet reported.
    taken: Vec<String>,
    /// `WakeNeeded` was sent for what's pending.
    wake_sent: bool,
    /// Regisseur's end of `ctl` is gone: nothing more will be asked.
    ctl_closed: bool,
}

pub struct Runner {
    /// The home host: mime is its.
    pub host: Host,
    /// The host the agent's VM is on: `jete exec` goes there.
    pub vm_host: Host,
    pub agent: Agent,
    pub harness: Harness,
    /// The role's model, for a harness that takes one.
    pub model: Option<String>,
    pub budget: Budget,
    /// The commit author: the role's App bot, naming the role and the VM.
    pub author: (String, String),
    /// What the first prompt says before the messages.
    pub preamble: String,
    pub wait_after: Vec<String>,
    pub reports: mpsc::UnboundedSender<Report>,
    pub stop: watch::Receiver<bool>,
    pub ctl: mpsc::UnboundedReceiver<Control>,
    /// Parked: no turn starts until `Go`. The VM is stopped; the inbox is
    /// still waited on.
    pub parked: bool,
    pub hold: Hold,
    pub clock: Clock,
}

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

/// Messages as a prompt, as `claude-vm` gives them.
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

/// Whether `m` starts a turn: not a `proposed` (regisseur's answer to a
/// proposed ticket), and not a room copy with `wake: false`. A direct message
/// has no `wake` field and wakes.
pub fn wakes(m: &Value) -> bool {
    m["type"] != "proposed" && m["wake"] != false
}

/// Whether a message waits in the inbox until a turn takes it, unacknowledged:
/// a room copy with `wake: false`.
pub fn held(m: &Value) -> bool {
    m["wake"] == false
}

/// Whether there's nothing to start a turn on: no messages, or only ones
/// that don't wake (`wakes`).
pub fn only_proposed(pending: &[Value]) -> bool {
    !pending.iter().any(wakes)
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

    fn progress(&mut self) {
        let mut p = Progress::of(&self.agent);
        p.taken = std::mem::take(&mut self.hold.taken);
        let _ = self.reports.send(Report::Progress(Box::new(p)));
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
        self.hold.wake_sent = false;
        let mut redo = self
            .agent
            .in_turn
            .then(|| self.redo_prompt("regisseur restarted"));
        // Said once, when the redone turn starts (a retry below reuses `redo`).
        let mut cut_short = self.agent.in_turn;
        loop {
            if self.stopped() {
                return;
            }
            let prompt = match redo.take() {
                Some(p) => {
                    // Cut short, and parked (the host restarted): it wakes.
                    if !self.await_go().await || !self.end_old_turn().await {
                        return;
                    }
                    p
                }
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
                    tokio::time::sleep(Duration::from_secs(RETRY)).await;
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
            if std::mem::take(&mut cut_short) {
                let _ = self.reports.send(Report::Redo { vm: vm.clone() });
            }
            self.progress();
            let began = self.clock.instant();
            let ran = self.turn(&prompt).await;
            if matches!(ran, Turn::Unreachable) {
                // Nothing counts: not a turn, not a failure, not toward any
                // limit. The agent stays in its turn, as saved, and the same
                // turn is redone when the host answers.
                redo = Some(self.redo_prompt("the link to its host dropped"));
                // The first turn may still run in the VM: sshd ends a session
                // with no pty without hanging up its command. So a redo is
                // always "end the old turn, then start": the top of the loop does it
                // (`end_old_turn`) for a cut turn as for one cut by a restart.
                if !self.await_host().await {
                    return;
                }
                continue;
            }
            let seconds = self.clock.since(began).as_secs();
            self.agent.in_turn = !matches!(ran, Turn::Ran(_) | Turn::TimedOut);
            // A turn cut short isn't counted: it's redone as the same turn,
            // as it is when regisseur was killed before it could count it.
            if !matches!(ran, Turn::Stopped) {
                self.agent.turns += 1;
            }
            let outcome = match ran {
                Turn::Stopped => {
                    // Cut short: the next run redoes it, with what it was for.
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
                Turn::Unreachable => unreachable!("handled above"),
                Turn::Ran(o) => o,
            };
            // Kept until the turn is known to have worked: a failed first turn
            // is redone with them.
            let turn_messages = std::mem::take(&mut self.agent.turn_messages);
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
            let room_asked: Vec<String> = sent
                .iter()
                .filter(|m| self.wait_after.iter().any(|t| m["type"] == t.as_str()))
                .filter(|m| m["to"].as_str().is_some_and(|t| t.starts_with("room:")))
                .filter_map(|m| m["id"].as_str().map(String::from))
                .collect();
            let ready = sent
                .iter()
                .rev()
                .find(|m| m["type"] == "ready-for-review")
                .cloned();
            let failed = match &outcome {
                // Only a failed turn is looked into: a kernel log read is
                // one more call into the VM.
                None => Some(match self.oom_kill(seconds).await {
                    Some(killed) => format!("the VM ran out of memory: the kernel killed {killed}"),
                    None => "its output wasn't what the harness prints".to_string(),
                }),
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
                room_asked: Box::new(room_asked),
                ready,
                seconds,
                failure: failed.clone(),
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
                    redo = Some(
                        if self.agent.session.is_none() && !turn_messages.is_empty() {
                            // Nothing to resume: a new session starts, so the
                            // redo is what the failed turn was for, again.
                            let p = format!(
                                "Your last turn ended with an error: {why}\n\nIt was for these messages; \
                             carry on with them, checking what you already did (git status, git log, the pull request).\n\n{}",
                                render(&turn_messages)
                            );
                            self.agent.turn_messages = turn_messages;
                            self.with_preamble(p)
                        } else {
                            format!(
                                "Your last turn ended with an error: {why}\n\nCarry on with your task."
                            )
                        },
                    );
                }
                None if self.agent.failures > 0 => {
                    self.agent.failures = 0;
                    self.progress();
                }
                None => {}
            }
        }
    }

    /// What the guest's kernel killed for lack of memory during the last
    /// `seconds` (plus a margin), as "name (RSS)", if it killed anything.
    /// Times are the guest's own, relative to its now, so the clocks of host
    /// and guest needn't agree.
    async fn oom_kill(&self, seconds: u64) -> Option<String> {
        let since = format!("-{} seconds", seconds + 30);
        let argv: Vec<String> = ["journalctl", "-k", "--no-pager", "--since", &since]
            .iter()
            .map(|s| s.to_string())
            .collect();
        match self.vm_host.exec(&self.agent.vm, &argv).await {
            Ok(out) if out.code == Some(0) => last_oom_kill(&String::from_utf8_lossy(&out.stdout)),
            Ok(_) | Err(_) => None,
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
        let out = self.vm_host.exec(&self.agent.vm, &argv).await.ok()?;
        let head = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.code == Some(0) && !head.is_empty()).then_some(head)
    }

    /// What regisseur asked, answered. Only ever called when the runner is
    /// between turns, waiting.
    fn control(&mut self, c: Control) {
        let vm = self.agent.vm.clone();
        match c {
            Control::ParkIfIdle { turns } => {
                // Idle: in no turn, none since regisseur looked, and nothing
                // to start one on.
                let idle = !self.agent.in_turn
                    && self.agent.turns == turns
                    && only_proposed(&self.agent.pending);
                if idle {
                    self.parked = true;
                    self.hold.wake_sent = false;
                    let _ = self.reports.send(Report::ParkReady { vm });
                } else {
                    let _ = self.reports.send(Report::Busy { vm });
                }
            }
            Control::Go => self.parked = false,
            Control::Messages(m) => self.agent.pending.extend(m),
        }
    }

    /// Takes what regisseur has told it, without waiting.
    fn drain_ctl(&mut self) {
        while !self.hold.ctl_closed {
            match self.ctl.try_recv() {
                Ok(c) => self.control(c),
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    self.hold.ctl_closed = true;
                    self.parked = false;
                }
            }
        }
    }

    /// Ends whatever is left of the agent's last turn in its VM, and waits
    /// until it's gone. A turn runs under a wrapper that records its pid in
    /// `TURN_PID` (see `turn`), and the program's process group is its own
    /// (jete-agent makes it): the group gets SIGTERM, then SIGKILL after 10 s.
    /// With no record, or a process that's gone, it's one quick call. A host
    /// that can't be reached is waited for; any other failure is said and
    /// the redo goes on (best effort: the VM may be gone). False if stopped.
    async fn end_old_turn(&mut self) -> bool {
        let argv: Vec<String> = ["sh", "-c", END_TURN, "end-turn", &self.harness.user]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut tries = 0;
        loop {
            if self.stopped() {
                return false;
            }
            match self.vm_host.exec(&self.agent.vm, &argv).await {
                Ok(out) if out.code == Some(0) => return true,
                // Something of the old turn is still alive: two harnesses
                // must never run on one workspace, so try again, and if it
                // won't end, the turn fails, visibly.
                Ok(out) => {
                    tries += 1;
                    eprintln!(
                        "regisseur: {}: ending the old turn: exit {:?}: {}",
                        self.agent.vm,
                        out.code,
                        out.stderr.trim()
                    );
                    if tries >= END_TRIES {
                        self.blocked(
                            "turn-failed",
                            format!(
                                "the previous turn couldn't be ended ({})",
                                out.stderr.trim()
                            ),
                        );
                        return false;
                    }
                    let mut stop = self.stop.clone();
                    tokio::select! {
                        _ = tokio::time::sleep(END_PAUSE) => {}
                        _ = stopping(&mut stop) => return false,
                    }
                }
                Err(e) if crate::host::unreachable(&e) => {
                    if !self.await_host().await {
                        return false;
                    }
                }
                // The VM is gone, or can't be run in: nothing to end.
                Err(e) => {
                    eprintln!("regisseur: {}: ending the old turn: {e}", self.agent.vm);
                    return true;
                }
            }
        }
    }

    /// Waits until the agent's host answers (`jete ls`), asking every
    /// `HOST_POLL`. False if stopped meanwhile.
    async fn await_host(&mut self) -> bool {
        let mut stop = self.stop.clone();
        loop {
            tokio::select! {
                _ = tokio::time::sleep(HOST_POLL) => {}
                _ = stopping(&mut stop) => return false,
            }
            if self.vm_host.vms().await.is_ok() {
                return !self.stopped();
            }
        }
    }

    /// Between turns with a turn to start (a cut-short one): while parked,
    /// says so and waits for `Go`. False if stopped meanwhile.
    async fn await_go(&mut self) -> bool {
        let mut stop = self.stop.clone();
        while self.parked {
            if self.stopped() {
                return false;
            }
            if !self.hold.wake_sent {
                self.hold.wake_sent = true;
                let _ = self.reports.send(Report::WakeNeeded {
                    vm: self.agent.vm.clone(),
                });
            }
            tokio::select! {
                c = self.ctl.recv(), if !self.hold.ctl_closed => match c {
                    // A turn is waiting: not idle, whatever was asked.
                    Some(Control::ParkIfIdle { .. }) => {
                        let _ = self.reports.send(Report::Busy { vm: self.agent.vm.clone() });
                    }
                    Some(Control::Go) => self.parked = false,
                    Some(c @ Control::Messages(_)) => self.control(c),
                    None => self.hold.ctl_closed = true,
                },
                _ = stopping(&mut stop) => {}
            }
            if self.hold.ctl_closed {
                self.parked = false;
            }
        }
        !self.stopped()
    }

    /// The next prompt: what's pending, or what regisseur hands over, waiting
    /// as long as it takes. Parked, it starts nothing until `Go` (regisseur
    /// wakes it when there's something to start on). A `proposed` is an
    /// answer, not work: held until something else arrives, so it costs no
    /// turn and wakes nobody in review. None if stopped meanwhile.
    async fn next_messages(&mut self) -> Option<String> {
        let mut stop = self.stop.clone();
        loop {
            if self.stopped() {
                return None;
            }
            self.drain_ctl();
            let ready = !only_proposed(&self.agent.pending);
            if ready && !self.parked {
                break;
            }
            tokio::select! {
                c = self.ctl.recv(), if !self.hold.ctl_closed => match c {
                    Some(c) => self.control(c),
                    None => {
                        self.hold.ctl_closed = true;
                        self.parked = false;
                    }
                },
                _ = stopping(&mut stop) => {}
            }
        }
        let n = batch(&self.agent.pending);
        let messages: Vec<Value> = self.agent.pending.drain(..n).collect();
        self.hold.taken = messages
            .iter()
            .filter_map(|m| m["id"].as_str().map(String::from))
            .collect();
        if let Some(id) = self.hold.taken.last() {
            self.agent.seen = Some(id.clone());
        }
        self.agent.note_turn = messages.iter().all(|m| m["type"] == "note");
        self.agent.turn_for = turn_for(&messages);
        let prompt = self.with_preamble(render(&messages));
        self.agent.turn_messages = messages;
        Some(prompt)
    }

    /// The preamble goes before the prompt of a turn that has no session yet.
    fn with_preamble(&self, prompt: String) -> String {
        if self.agent.session.is_none() {
            format!("{}\n\n{prompt}", self.preamble)
        } else {
            prompt
        }
    }

    /// The prompt for a turn cut short: what it was for, again.
    fn redo_prompt(&self, why: &str) -> String {
        if self.agent.turn_messages.is_empty() {
            return format!("Your last turn was cut short, as {why}. Carry on with your task.");
        }
        let p = format!(
            "Your last turn was cut short, as {why}. It was for these messages; \
             carry on with them, checking what you already did (git status, git log, the pull request).\n\n{}",
            render(&self.agent.turn_messages)
        );
        self.with_preamble(p)
    }

    /// One turn, in the VM, as the harness's user, in its home.
    async fn turn(&mut self, prompt: &str) -> Turn {
        let h = &self.harness;
        let mut argv: Vec<String> = [
            // Records its pid for `end_old_turn`, then becomes the turn.
            "sh",
            "-c",
            "echo $$ > /run/agent-turn.pid && exec \"$@\"",
            "turn",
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
        argv.extend(h.argv(prompt, self.agent.session.as_deref(), self.model.as_deref()));

        let mut child = match self.vm_host.spawn_exec(&self.agent.vm, &argv) {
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
        let status = child.wait().await.ok().and_then(|s| s.code());
        // ssh, not the harness, ended it: the link to the host is gone. Not
        // a result, and not the agent's failure.
        if self.vm_host.remote.is_some() && status == Some(crate::host::SSH_FAILED) {
            eprintln!(
                "regisseur: {}: host {} unreachable: {}",
                self.agent.vm,
                self.vm_host.name,
                String::from_utf8_lossy(&err).trim()
            );
            return Turn::Unreachable;
        }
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

/// The last kernel oom-kill in a kernel log, as "name (RSS)": from a line
/// like `Out of memory: Killed process 812 (node) total-vm:9kB, anon-rss:2300000kB, ...`.
pub fn last_oom_kill(log: &str) -> Option<String> {
    let line = log.lines().rev().find(|l| l.contains("Killed process"))?;
    let rest = line.split("Killed process").nth(1)?.trim_start();
    let name = rest
        .split_once('(')
        .and_then(|(_, r)| r.split_once(')'))
        .map_or("a process", |(n, _)| n);
    let kb = |key: &str| -> u64 {
        line.split(key)
            .nth(1)
            .and_then(|r| r.split("kB").next())
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(0)
    };
    let kb = kb("anon-rss:") + kb("file-rss:") + kb("shmem-rss:");
    Some(if kb == 0 {
        name.to_string()
    } else if kb >= 1 << 20 {
        format!("{name} ({:.1} GB)", kb as f64 / (1u64 << 20) as f64)
    } else {
        format!("{name} ({} MB)", kb >> 10)
    })
}

enum Turn {
    Ran(Option<Outcome>),
    /// The host couldn't be reached (ssh's own exit): the turn is tried
    /// again once it answers.
    Unreachable,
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
    fn oom_kills_are_read_from_the_kernel_log() {
        let log = "Jan 01 kernel: oom-kill:constraint=CONSTRAINT_NONE,task=node,pid=812\n\
                   Jan 01 kernel: Out of memory: Killed process 812 (node) total-vm:9000000kB, anon-rss:2300000kB, file-rss:1000kB, shmem-rss:0kB, UID:1000\n";
        assert_eq!(last_oom_kill(log).as_deref(), Some("node (2.2 GB)"));
        assert_eq!(last_oom_kill("Jan 01 kernel: eth0 up\n"), None);
    }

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
