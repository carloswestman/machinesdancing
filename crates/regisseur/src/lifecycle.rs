//! The lifecycle, as decisions: given a ticket and what's true of it now,
//! what to do (docs/design/regisseur.md#the-lifecycle). No effects here, so
//! every step can be checked on its own, and repeating one is harmless.

use crate::github::{Pull, Review};
use crate::state::{Agent, Ready, Status};
use crate::ticket::{State, Ticket};

#[derive(Debug, PartialEq)]
pub enum Do {
    /// Boot an agent for the ticket.
    Spawn,
    /// Remove its agent, with its VM and access.
    Remove(String),
    /// Change the ticket's state, with its pull request or the reason.
    Set {
        state: State,
        pull_request: Option<String>,
        reason: Option<String>,
    },
    /// Stop the agent, keeping its VM: the ticket is blocked.
    Block(&'static str, String),
    /// Check what the agent's ready-for-review said against GitHub.
    CheckReady,
}

fn set(state: State) -> Do {
    Do::Set {
        state,
        pull_request: None,
        reason: None,
    }
}

/// Whether the human may change a ticket's state from `prev` (None: a new
/// ticket) to `now`: queue it, hold it back, or cancel it. Every other state
/// is regisseur's to set.
pub fn human_may(prev: Option<State>, now: State) -> bool {
    use State::*;
    match (prev, now) {
        (None, Draft | Queued) => true,
        (Some(p), n) if p == n => true,
        (Some(Draft), Queued) | (Some(Queued), Draft) | (Some(Blocked), Queued) => true,
        (Some(p), Cancelled) => !p.finished(),
        _ => false,
    }
}

pub struct Seen<'a> {
    pub ticket: &'a Ticket,
    pub agent: Option<&'a Agent>,
    /// Whether its VM is still there.
    pub vm_alive: bool,
    /// The newest pull request from its branch.
    pub pull: Option<&'a Pull>,
    /// Whether another agent may start.
    pub slot: bool,
    /// The other ticket of a role that delivers messages that is running, if
    /// this ticket's role does: at most one runs at a time, and this waits.
    pub held_by: Option<&'a str>,
}

/// Whether a ready-for-review counts: it's there, not checked yet, and newer
/// than the last review sent to the agent (message ids are ULIDs from one
/// generator, so they compare). One older than the review was overtaken: it
/// says nothing about the agent's answer to it.
pub fn ready_counts(ready: Option<&str>, checked: Option<&str>, review_sent: Option<&str>) -> bool {
    match ready {
        None => false,
        Some(id) => checked != Some(id) && review_sent.is_none_or(|r| id > r),
    }
}

pub fn decide(s: &Seen) -> Vec<Do> {
    use State::*;
    let t = s.ticket;
    match (t.state, s.agent) {
        (Draft, _) => vec![],
        (Queued, None) if s.held_by.is_some() => vec![],
        (Queued, None) if s.slot => vec![Do::Spawn],
        (Queued, None) => vec![],
        // Queued again after it was blocked: a fresh agent, on its branch.
        (Queued, Some(a)) if a.status != Status::Active => vec![Do::Remove(a.vm.clone())],
        // Spawned, but the commit saying so didn't land.
        (Queued, Some(_)) => vec![set(InFlight)],
        (InFlight | Review, None) => vec![Do::Set {
            state: Blocked,
            pull_request: None,
            reason: Some("its agent is gone".into()),
        }],
        (InFlight | Review, Some(a)) => {
            if let Status::Blocked { reason, .. } = &a.status {
                return vec![Do::Set {
                    state: Blocked,
                    pull_request: None,
                    reason: Some(reason.clone()),
                }];
            }
            if let Some(p) = s.pull
                && p.merged
            {
                return vec![
                    Do::Set {
                        state: Done,
                        pull_request: Some(p.url.clone()),
                        reason: Some("its pull request was merged".into()),
                    },
                    Do::Remove(a.vm.clone()),
                ];
            }
            if !s.vm_alive {
                return vec![Do::Block("vm-gone", "its VM is gone".into())];
            }
            if t.state == Review
                && let Some(p) = s.pull
                && !p.open
            {
                return vec![
                    Do::Set {
                        state: Cancelled,
                        pull_request: Some(p.url.clone()),
                        reason: Some("its pull request was closed without merging".into()),
                    },
                    Do::Remove(a.vm.clone()),
                ];
            }
            // A ticket that delivers messages has no pull request to check.
            if a.ready_counts() && !a.delivers_messages() {
                return vec![Do::CheckReady];
            }
            vec![]
        }
        (Blocked, Some(a)) if matches!(a.status, Status::Active | Status::Parked) => {
            vec![Do::Block(
                "other",
                t.reason.clone().unwrap_or_else(|| "blocked".into()),
            )]
        }
        (Blocked, _) => vec![],
        (Done | Cancelled, Some(a)) => vec![Do::Remove(a.vm.clone())],
        (Done | Cancelled, None) => vec![],
    }
}

/// Whether a ticket a note took out of review goes back: its turn went well,
/// pushed nothing, and sent neither a ready-for-review nor a question. If it
/// did any of those, the usual checks apply.
pub fn back_to_review(woken: bool, turn_ok: bool, moved: bool, ready: bool, asked: bool) -> bool {
    woken && turn_ok && !moved && !ready && !asked
}

/// Why a ready-for-review isn't accepted.
#[derive(Debug, PartialEq)]
pub struct NotReady {
    /// For the agent.
    pub reason: String,
    /// The head is the only thing wrong: GitHub may just not have caught up
    /// with a push made a moment ago.
    pub head_only: bool,
}

/// How often, and how many times, to look at GitHub again when only the head
/// is wrong: the first look and four more, about ten seconds in all.
pub const LOOKS: u32 = 5;
pub const LOOK_EVERY: std::time::Duration = std::time::Duration::from_millis(2500);

/// What to do with a failed check, after `looks` looks at GitHub.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// Look again later.
    Wait,
    /// Tell the agent.
    Refuse(String),
}

pub fn verdict(failed: NotReady, looks: u32) -> Verdict {
    if failed.head_only && looks < LOOKS {
        Verdict::Wait
    } else {
        Verdict::Refuse(failed.reason)
    }
}

/// Checks a ready-for-review against the pull requests from the ticket's
/// branch: the pull request it names is one of them, open, opened by the
/// role's App, with the commit it names at its head. Its URL, or why not,
/// for the agent.
pub fn check_ready(
    ready: &Ready,
    pulls: &[Pull],
    branch: &str,
    app: &str,
) -> Result<String, NotReady> {
    let refuse = |reason: String| NotReady {
        reason,
        head_only: false,
    };
    let Some(p) = pulls.iter().find(|p| p.url == ready.pull_request) else {
        return Err(refuse(format!(
            "{} isn't a pull request from {branch}: open it from that branch",
            ready.pull_request
        )));
    };
    if !p.open {
        return Err(refuse(format!("{} is closed", p.url)));
    }
    let bot = format!("{app}[bot]");
    if p.author != bot {
        return Err(refuse(format!(
            "{} was opened by {}, not by {bot}",
            p.url, p.author
        )));
    }
    if p.head != ready.head {
        return Err(NotReady {
            reason: format!(
                "{}'s head on GitHub is {}, not {}, the commit you named: push it, or name the one that's there",
                p.url, p.head, ready.head
            ),
            head_only: true,
        });
    }
    Ok(p.url.clone())
}

/// The reviews to pass to the agent: newer than the last it was given, by
/// someone other than its own App, asking for changes or commenting.
pub fn new_reviews<'a>(reviews: &'a [Review], seen: u64, bot: &str) -> Vec<&'a Review> {
    reviews
        .iter()
        .filter(|r| r.id > seen && r.author != bot)
        .filter(|r| matches!(r.state.as_str(), "CHANGES_REQUESTED" | "COMMENTED"))
        .collect()
}

/// What bringing a branch up to main came to, in the agent's workspace.
#[derive(Debug, PartialEq)]
pub enum Updated {
    /// It had main already.
    Current,
    /// main merged in, and pushed.
    Merged,
    /// main conflicts with it, in these files; the merge was undone.
    Conflict(Vec<String>),
}

/// Brings the branch in the workspace `$1` up to main, as the agent would:
/// exit 3 and the conflicting files on a conflict, with the merge undone.
pub const UPDATE: &str = "cd \"$1\" && git fetch --quiet origin || exit 1
if git merge-base --is-ancestor origin/HEAD HEAD; then echo current; exit 0; fi
# Already in main: merged meanwhile, and the pass hasn't seen it yet.
if git merge-base --is-ancestor HEAD origin/HEAD; then echo current; exit 0; fi
base=$(git rev-parse --abbrev-ref origin/HEAD); base=${base#origin/}
if git merge --quiet -m \"Merge $base into $(git branch --show-current)\" origin/HEAD >/dev/null; then
  git push --quiet origin HEAD && echo merged
else
  git diff --name-only --diff-filter=U; git merge --abort; exit 3
fi";

pub fn updated(code: Option<i32>, stdout: &str, stderr: &str) -> Result<Updated, String> {
    match (code, stdout.trim()) {
        (Some(0), "current") => Ok(Updated::Current),
        (Some(0), "merged") => Ok(Updated::Merged),
        (Some(3), files) => Ok(Updated::Conflict(files.lines().map(String::from).collect())),
        _ => Err(format!(
            "bringing the branch up to main: exit code {code:?}: {}",
            stderr.trim()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn ticket(state: State) -> Ticket {
        Ticket {
            id: "t".into(),
            title: "T".into(),
            repo: None,
            role: None,
            origin: None,
            followers: vec![],
            state,
            agents: BTreeMap::new(),
            pull_request: None,
            reason: None,
            text: String::new(),
        }
    }

    fn agent(status: Status) -> Agent {
        Agent {
            vm: "aaaa0000".into(),
            ticket: "t".into(),
            role: "worker".into(),
            repo: "o/r".into(),
            branch: "ticket/t".into(),
            workspace: "/home/agent/r".into(),
            harness: "claude-code".into(),
            status,
            host: None,
            session: None,
            seen: None,
            pending: vec![],
            turns: 0,
            tokens: 0,
            in_turn: false,
            turn_messages: Vec::new(),
            failures: 0,
            nudges: 0,
            asked: None,
            asks: Vec::new(),
            waiting: None,
            ready: None,
            checked: None,
            review_sent: None,
            reviews_seen: 0,
            main: None,
            note_turn: false,
            turn_for: vec![],
            woken: false,
            parked_since: None,
            parked_reason: None,
            parked_at: None,
            idle_since: None,
            woken_at: None,
            started: String::new(),
        }
    }

    fn pull(open: bool, merged: bool) -> Pull {
        Pull {
            url: "https://github.com/o/r/pull/1".into(),
            number: 1,
            open,
            merged,
            head: "h".repeat(40),
            author: "example-worker[bot]".into(),
        }
    }

    fn seen<'a>(t: &'a Ticket, a: Option<&'a Agent>, pull: Option<&'a Pull>) -> Seen<'a> {
        Seen {
            ticket: t,
            agent: a,
            vm_alive: true,
            pull,
            slot: true,
            held_by: None,
        }
    }

    #[test]
    fn a_woken_ticket_goes_back_to_review_unless_the_turn_did_something() {
        assert!(back_to_review(true, true, false, false, false));
        assert!(!back_to_review(false, true, false, false, false));
        assert!(!back_to_review(true, false, false, false, false));
        assert!(!back_to_review(true, true, true, false, false));
        assert!(!back_to_review(true, true, false, true, false));
        assert!(!back_to_review(true, true, false, false, true));
    }

    #[test]
    fn the_lifecycle() {
        use State::*;
        let active = agent(Status::Active);
        let blocked = agent(Status::Blocked {
            reason: "budget".into(),
            kind: "budget-turns".into(),
        });

        let t = ticket(Queued);
        assert_eq!(decide(&seen(&t, None, None)), [Do::Spawn]);
        let mut full = seen(&t, None, None);
        full.slot = false;
        assert_eq!(decide(&full), []);
        assert_eq!(
            decide(&seen(&t, Some(&blocked), None)),
            [Do::Remove(blocked.vm.clone())]
        );
        assert!(matches!(
            decide(&seen(&t, Some(&active), None))[..],
            [Do::Set {
                state: InFlight,
                ..
            }]
        ));

        let t = ticket(InFlight);
        assert_eq!(decide(&seen(&t, Some(&active), None)), []);
        let mut ready = active.clone();
        ready.ready = Some(Ready {
            id: "01A".into(),
            pull_request: "u".into(),
            head: "h".into(),
        });
        assert_eq!(decide(&seen(&t, Some(&ready), None)), [Do::CheckReady]);
        let tr = ticket(Review);
        assert_eq!(decide(&seen(&tr, Some(&ready), None)), [Do::CheckReady]);
        ready.review_sent = Some("01B".into());
        assert_eq!(decide(&seen(&tr, Some(&ready), None)), []);
        ready.review_sent = None;
        let mut gone = seen(&t, Some(&active), None);
        gone.vm_alive = false;
        assert_eq!(
            decide(&gone),
            [Do::Block("vm-gone", "its VM is gone".into())]
        );
        assert!(matches!(
            &decide(&seen(&t, Some(&blocked), None))[..],
            [Do::Set { state: Blocked, reason: Some(r), .. }] if r == "budget"
        ));

        let t = ticket(Review);
        let merged = pull(false, true);
        let d = decide(&seen(&t, Some(&active), Some(&merged)));
        assert!(
            matches!(&d[..], [Do::Set { state: Done, .. }, Do::Remove(_)]),
            "{d:?}"
        );
        let closed = pull(false, false);
        let d = decide(&seen(&t, Some(&active), Some(&closed)));
        assert!(
            matches!(
                &d[..],
                [
                    Do::Set {
                        state: Cancelled,
                        ..
                    },
                    Do::Remove(_)
                ]
            ),
            "{d:?}"
        );
        assert_eq!(
            decide(&seen(&t, Some(&active), Some(&pull(true, false)))),
            []
        );

        let t = ticket(Cancelled);
        assert_eq!(
            decide(&seen(&t, Some(&blocked), None)),
            [Do::Remove(blocked.vm.clone())]
        );
        assert_eq!(decide(&seen(&ticket(Done), None, None)), []);
    }

    #[test]
    fn reviews_and_updates() {
        let r = |id, author: &str, state: &str| Review {
            id,
            url: format!("u{id}"),
            author: author.into(),
            state: state.into(),
        };
        let all = [
            r(1, "reviewer", "CHANGES_REQUESTED"),
            r(2, "example-worker[bot]", "COMMENTED"),
            r(3, "reviewer", "APPROVED"),
            r(4, "reviewer", "COMMENTED"),
        ];
        let ids = |seen| {
            new_reviews(&all, seen, "example-worker[bot]")
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(0), [1, 4]);
        assert_eq!(ids(1), [4]);
        assert_eq!(ids(4), Vec::<u64>::new());

        assert_eq!(updated(Some(0), "current\n", ""), Ok(Updated::Current));
        assert_eq!(updated(Some(0), "merged\n", ""), Ok(Updated::Merged));
        assert_eq!(
            updated(Some(3), "README.md\nsrc/a.rs\n", ""),
            Ok(Updated::Conflict(vec![
                "README.md".into(),
                "src/a.rs".into()
            ]))
        );
        assert!(updated(Some(1), "", "fatal: no remote").is_err());
    }

    #[test]
    fn what_the_human_may_change() {
        use State::*;
        assert!(human_may(None, Queued));
        assert!(human_may(None, Draft));
        assert!(!human_may(None, Review));
        assert!(human_may(Some(Draft), Queued));
        assert!(human_may(Some(Blocked), Queued));
        assert!(human_may(Some(InFlight), Cancelled));
        assert!(human_may(Some(Review), Review));
        assert!(!human_may(Some(InFlight), Review));
        assert!(!human_may(Some(InFlight), Queued));
        assert!(!human_may(Some(Done), Cancelled));
        assert!(!human_may(Some(Cancelled), Queued));
    }

    #[test]
    fn ready_counts_by_id() {
        assert!(!ready_counts(None, None, None));
        assert!(ready_counts(Some("01B"), None, None));
        assert!(ready_counts(Some("01C"), Some("01A"), Some("01B")));
        assert!(!ready_counts(Some("01A"), None, Some("01B")));
        assert!(!ready_counts(Some("01B"), None, Some("01B")));
        assert!(!ready_counts(Some("01C"), Some("01C"), Some("01B")));
    }

    #[test]
    fn ready_for_review_is_checked() {
        let p = pull(true, false);
        let ready = Ready {
            id: "01A".into(),
            pull_request: p.url.clone(),
            head: p.head.clone(),
        };
        let app = "example-worker";
        assert_eq!(
            check_ready(&ready, std::slice::from_ref(&p), "ticket/t", app).unwrap(),
            p.url
        );
        let e = check_ready(&ready, &[], "ticket/t", app)
            .unwrap_err()
            .reason;
        assert!(e.contains("isn't a pull request from ticket/t"), "{e}");
        let mut other = p.clone();
        other.author = "someone".into();
        assert!(
            check_ready(&ready, &[other], "ticket/t", app)
                .unwrap_err()
                .reason
                .contains("opened by someone")
        );
        let mut moved = p.clone();
        moved.head = "b".repeat(40);
        assert!(
            check_ready(&ready, &[moved], "ticket/t", app)
                .unwrap_err()
                .reason
                .contains("push it")
        );
        assert!(
            check_ready(&ready, &[pull(false, false)], "ticket/t", app)
                .unwrap_err()
                .reason
                .contains("closed")
        );
    }

    /// Looks as serve does: until accepted, refused, or told to wait out of looks.
    fn looks(ready: &Ready, seen: Vec<Pull>) -> Result<String, String> {
        let mut n = 0;
        loop {
            let p = seen[n.min(seen.len() - 1)].clone();
            n += 1;
            match check_ready(ready, &[p], "ticket/t", "example-worker") {
                Ok(url) => return Ok(url),
                Err(e) => match verdict(e, n as u32) {
                    Verdict::Wait => {}
                    Verdict::Refuse(why) => return Err(why),
                },
            }
        }
    }

    #[test]
    fn a_head_that_catches_up_is_accepted() {
        let p = pull(true, false);
        let ready = Ready {
            id: "01A".into(),
            pull_request: p.url.clone(),
            head: p.head.clone(),
        };
        let mut old = p.clone();
        old.head = "b".repeat(40);
        assert_eq!(looks(&ready, vec![old, p.clone()]), Ok(p.url));
    }

    #[test]
    fn a_head_that_never_catches_up_is_refused() {
        let p = pull(true, false);
        let ready = Ready {
            id: "01A".into(),
            pull_request: p.url.clone(),
            head: p.head.clone(),
        };
        let mut old = p.clone();
        old.head = "b".repeat(40);
        let want = check_ready(&ready, &[old.clone()], "ticket/t", "example-worker")
            .unwrap_err()
            .reason;
        assert_eq!(looks(&ready, vec![old]), Err(want));
    }

    #[test]
    fn other_reasons_are_refused_at_once() {
        let p = pull(false, false);
        let ready = Ready {
            id: "01A".into(),
            pull_request: p.url.clone(),
            head: p.head.clone(),
        };
        let e = check_ready(&ready, &[p], "ticket/t", "example-worker").unwrap_err();
        assert!(matches!(verdict(e, 1), Verdict::Refuse(_)));
    }
}
