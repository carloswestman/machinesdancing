//! What an agent is told first (docs/design/instructions.md): the role's
//! instructions (the instance's file, or the lifecycle's default), then the
//! contract regisseur generates, then the task message.
//!
//! The contract is the lifecycle's own sentences and one sentence for each
//! protocol type the role has a channel for. It is always there: regisseur's
//! code relies on it.

use std::collections::BTreeSet;
use std::path::{Component, Path};

use crate::instance::{self, Instance};

/// The default instructions of a lifecycle, for a role with none of its own.
const DEFAULT_PULL_REQUEST: &str = include_str!("../roles/pull-request.md");
const DEFAULT_MESSAGES: &str = include_str!("../roles/messages.md");

/// Placeholders every lifecycle fills.
const COMMON: &[&str] = &["role", "ticket", "workspace"];
const PULL_REQUEST: &[&str] = &["repo", "branch"];
const MESSAGES: &[&str] = &["clones", "work"];

/// What a type's sentence says, once, for every role that has a channel for
/// the type. `{fields}` is the required fields of `ready-for-review`, from
/// its schema. Types with no sentence here (`task`, which is the message
/// below; an instance's own types) say what they are in `mime types`.
const SENTENCES: &[(&str, Dir, &str)] = &[
    (
        "question",
        Dir::Send,
        "If you're blocked on a decision that's the human's, ask with `question` and end your turn: \
         the answer comes back as your next prompt.",
    ),
    (
        "ready-for-review",
        Dir::Send,
        "When the pull request is open and your last commit is pushed, send ready-for-review to \
         system, with the fields {fields}, and end your turn. The system checks it; if something's \
         missing, it says what.",
    ),
    (
        "nothing-to-do",
        Dir::Send,
        "On a scheduled ticket, when the check finds nothing to change, send `nothing-to-do` to \
         system instead of a pull request.",
    ),
    (
        "not-ready",
        Dir::Receive,
        "If the system answers with `not-ready`, it names what's missing: fix that, push, and send \
         ready-for-review again.",
    ),
    (
        "review",
        Dir::Receive,
        "After that, the system may send you a `review` of your pull request (read it with `gh`). \
         Address it, push, and send ready-for-review again.",
    ),
    (
        "conflict",
        Dir::Receive,
        "The system may send you a `conflict` with main. Resolve it, push, and send \
         ready-for-review again.",
    ),
    (
        "note",
        Dir::Receive,
        "The human may send a note. It isn't a new task: answer it in that same turn with a `reply` \
         to human naming it (`\"note\"` set to its id in the body), and then carry on.",
    ),
    (
        "propose-ticket",
        Dir::Send,
        "Propose each ticket with `propose-ticket` to system (the mime skill says how). It becomes a \
         draft that only the human can queue, edit or discard; you never queue.",
    ),
    (
        "proposed",
        Dir::Receive,
        "The system answers each proposal with `proposed`: the ticket's id and what became of it.",
    ),
    (
        "progress",
        Dir::Receive,
        "The system tells you what became of the tickets you proposed (queued, in review, done, \
         blocked, cancelled, discarded) with `progress`.",
    ),
    (
        "propose-review",
        Dir::Send,
        "Send your review of a pull request to the human as `propose-review`.",
    ),
];

/// The sentences for a conversation type that goes to the ticket's room, not
/// to a channel to `human`. The same advice, with the room in it.
const ROOM_SENTENCES: &[(&str, Dir, &str)] = &[
    (
        "question",
        Dir::Send,
        "If you're blocked on a decision that's the human's, ask with `question` in your room and \
         end your turn: the answer comes back as your next prompt.",
    ),
    (
        "note",
        Dir::Receive,
        "The human may post a note in your room. It isn't a new task: answer it in that same turn \
         with a `reply` there naming it (`\"note\"` set to its id in the body), and then carry on.",
    ),
    (
        "propose-review",
        Dir::Send,
        "Send your review of a pull request to the human as `propose-review` in your room.",
    ),
];

/// Which end of a channel a role must be on for a type's sentence: the
/// sentence is written for the sender or for the receiver.
#[derive(Clone, Copy, PartialEq)]
enum Dir {
    Send,
    Receive,
}

/// The facts of one agent, for the placeholders and the contract.
pub struct Facts<'a> {
    pub role: &'a str,
    pub ticket: &'a str,
    pub workspace: &'a str,
    /// OWNER/REPO and branch: a role that delivers a pull request.
    pub repo: &'a str,
    pub branch: &'a str,
    /// The read-only clones' repos and the work repo: a role that delivers
    /// messages.
    pub repos: &'a [String],
    pub work: &'a str,
}

/// The placeholders an instructions file of a role that delivers
/// `delivers` may use.
pub fn placeholders(delivers: &str) -> Vec<&'static str> {
    let own = if delivers == "messages" {
        MESSAGES
    } else {
        PULL_REQUEST
    };
    COMMON.iter().chain(own).copied().collect()
}

/// The `{name}` placeholders in `text`: lowercase letters and underscores
/// between braces, so JSON in an example isn't taken for one.
fn names(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        rest = &rest[i + 1..];
        if let Some(j) = rest.find('}') {
            let n = &rest[..j];
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                out.push(n);
            }
        }
    }
    out
}

/// The placeholders in `text` that a role delivering `delivers` doesn't have.
pub fn unknown_placeholders(text: &str, delivers: &str) -> Vec<String> {
    let known = placeholders(delivers);
    let mut bad: Vec<String> = names(text)
        .into_iter()
        .filter(|n| !known.contains(n))
        .map(|n| format!("{{{n}}}"))
        .collect();
    bad.dedup();
    bad
}

fn clones(f: &Facts) -> String {
    if f.repos.is_empty() {
        "none".to_string()
    } else {
        f.repos
            .iter()
            .map(|r| format!("{}/{r}", f.workspace))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// `text` with its placeholders replaced.
fn fill(text: &str, delivers: &str, f: &Facts) -> String {
    let mut out = text.to_string();
    let mut values = vec![
        ("role", f.role.to_string()),
        ("ticket", f.ticket.to_string()),
        ("workspace", f.workspace.to_string()),
    ];
    if delivers == "messages" {
        values.push(("clones", clones(f)));
        values.push(("work", f.work.to_string()));
    } else {
        values.push(("repo", f.repo.to_string()));
        values.push(("branch", f.branch.to_string()));
    }
    for (k, v) in values {
        out = out.replace(&format!("{{{k}}}"), &v);
    }
    out
}

/// The types `role` has a channel for, sending or receiving.
fn role_types<'a>(inst: &'a Instance, role: &str) -> BTreeSet<&'a str> {
    types_on(inst, role, |c| c.from == role || c.to == role)
}

/// The types the role may post, or reads, in any room template it is in: as
/// its own `agent`, by its name, or as `proposer` when it proposes tickets.
pub(crate) fn room_types(inst: &Instance, role: &str) -> BTreeSet<String> {
    let proposes = types_on(inst, role, |c| c.from == role).contains("propose-ticket");
    let mut out = BTreeSet::new();
    for t in inst.room_templates() {
        let mut who = vec![role];
        if inst.room_template(role) == Some(t) {
            who.push("agent");
        }
        if proposes {
            who.push("proposer");
        }
        if inst.delivers_messages(role) {
            who.push("follower");
        }
        let me = crate::rooms::rights_of(t, &who);
        out.extend(me.post.iter().cloned());
        if me.read {
            for m in t.members.iter().filter(|m| !who.contains(&m.who.as_str())) {
                out.extend(m.post.iter().cloned());
            }
        }
    }
    out
}

/// The types on the channels of `role` that `end` picks.
fn types_on<'a>(
    inst: &'a Instance,
    role: &str,
    end: impl Fn(&instance::Channel) -> bool,
) -> BTreeSet<&'a str> {
    let _ = role;
    inst.mime
        .iter()
        .flat_map(|m| &m.channels)
        .filter(|c| end(c))
        .flat_map(|c| c.types.iter().map(String::as_str))
        .collect()
}

/// The role's allow names, as written but without `@credential`: names
/// only, no secret. Generated from the instance, so it can't drift.
fn allow_names(inst: &Instance, role: &str) -> Vec<String> {
    inst.roles.get(role).map_or(vec![], |r| {
        r.allow
            .iter()
            .map(|a| a.split_once('@').map_or(a.as_str(), |(n, _)| n).to_string())
            .collect()
    })
}

/// What the VM may reach, and, for a role that can ask, what to do when
/// something else is needed.
fn egress(inst: &Instance, role: &str, can_ask: bool) -> Vec<String> {
    let names = allow_names(inst, role);
    let mut out = vec![if names.is_empty() {
        "Your VM may reach nothing outside. Everything is refused by policy. A refused connection \
         isn't an outage: don't retry it or look for a way around it."
            .to_string()
    } else {
        format!(
            "Your VM may reach: {}. Everything else is refused by policy. A refused connection \
             isn't an outage: don't retry it or look for a way around it.",
            names.join(", ")
        )
    }];
    if can_ask {
        out.push(
            "When something you need isn't on the list: first use what's there, since the guest \
             image's packages and the registries on the list may already cover it. If the task \
             truly can't be done or checked without a site, ask once with `question`: the name, \
             what for, and what you'd do without it; then go on with what you can while you wait, \
             if there's anything. Otherwise, don't ask: say in the pull request what you couldn't \
             run or check, and why. Don't ask twice for the same site in one ticket."
                .into(),
        );
    }
    out
}

/// What the role's rooms add to the contract: the sentences naming them, the
/// types it may post in them, and the types it hears there (posted by
/// another member of its own ticket's room).
fn rooms(
    inst: &Instance,
    role: &str,
    ticket: &str,
) -> (Vec<String>, BTreeSet<String>, BTreeSet<String>) {
    let (mut lines, mut posts, mut hears) = (vec![], BTreeSet::new(), BTreeSet::new());
    let mine = inst.room_template(role);
    if let Some(t) = mine {
        let me = crate::rooms::rights_of(t, &["agent", role]);
        let room = format!("room:ticket:{ticket}");
        if !me.post.is_empty() {
            lines.push(format!(
                "Your ticket's room is {room}: you may post {} there (`mime send TYPE --to {room}`).",
                join_types(&me.post)
            ));
        } else if me.read {
            lines.push(format!(
                "Your ticket's room is {room}: you read it and can't post there."
            ));
        }
        if me.read {
            for m in t
                .members
                .iter()
                .filter(|m| m.who != "agent" && m.who != role)
            {
                hears.extend(m.post.iter().cloned());
            }
        }
        posts.extend(me.post);
    }
    for t in inst.room_templates() {
        if mine == Some(t) || !t.members.iter().any(|m| m.who == role) {
            continue;
        }
        let me = crate::rooms::rights_of(t, &[role]);
        let of = t.roles.join(", ");
        lines.push(if me.post.is_empty() {
            format!(
                "You read room:ticket:ID, the room of each ticket of {of}: you can't post there."
            )
        } else {
            format!(
                "You are in room:ticket:ID, the room of each ticket of {of}: you may post {} there (`mime send TYPE --to room:ticket:ID`).",
                join_types(&me.post)
            )
        });
    }
    // A role that proposes tickets is in the room of each ticket it proposed,
    // as `proposer`, while it runs.
    let proposes = types_on(inst, role, |c| c.from == role).contains("propose-ticket");
    let mut proposer = crate::rooms::Rights::default();
    let mut any = false;
    for t in inst.room_templates() {
        any |= t.members.iter().any(|m| m.who == "proposer");
        proposer.merge(crate::rooms::rights_of(t, &["proposer"]));
    }
    if proposes && any {
        lines.push(if proposer.post.is_empty() {
            "You read room:ticket:ID of each ticket you proposed, while it runs: you can't post \
             there. Tell the human what you suggest."
                .to_string()
        } else {
            format!(
                "You are in room:ticket:ID of each ticket you proposed, while it runs: you may post {} there (`mime send TYPE --to room:ticket:ID`).",
                join_types(&proposer.post)
            )
        });
    }
    // A role that delivers messages may be attached to a ticket it didn't
    // propose, as `follower`, while it runs.
    if inst.delivers_messages(role) {
        let mut follower = crate::rooms::Rights::default();
        let mut any = false;
        for t in inst.room_templates() {
            any |= t.members.iter().any(|m| m.who == "follower");
            follower.merge(crate::rooms::rights_of(t, &["follower"]));
        }
        if any {
            lines.push(if follower.post.is_empty() {
                "You read room:ticket:ID of each ticket you follow, while it runs: you can't post \
                 there."
                    .to_string()
            } else {
                format!(
                    "You are in room:ticket:ID of each ticket you follow, while it runs: you may post {} there (`mime send TYPE --to room:ticket:ID`).",
                    join_types(&follower.post)
                )
            });
        }
    }
    (lines, posts, hears)
}

fn join_types(s: &BTreeSet<String>) -> String {
    s.iter().cloned().collect::<Vec<_>>().join(", ")
}

/// The contract: the lifecycle's sentences, then one for each type the
/// role has a channel for, then the pointer to the task.
pub fn contract(inst: &Instance, role: &str, f: &Facts) -> String {
    let messages = inst.delivers_messages(role);
    let mut lines: Vec<String> = if messages {
        vec![
            format!(
                "There's no branch and no pull request: your ticket stays open until the human \
                 stops it. Read-only clones of the repos you work with, on their default branch, \
                 are in {}: {}. You can't push, open a pull request, merge, or change a ticket's \
                 state; git and gh are signed in to read.",
                f.workspace,
                clones(f)
            ),
            format!(
                "The work repo, {}, has the tickets in `tickets/`: read them with `gh` to see \
                 what exists and what became of it.",
                f.work
            ),
        ]
    } else {
        vec![
            format!(
                "Your workspace is {}, a clone of https://github.com/{}, on the branch {}, with \
                 git and gh signed in for it.",
                f.workspace, f.repo, f.branch
            ),
            format!(
                "Deliver the work as a pull request from {}. You can't merge: the human does.",
                f.branch
            ),
        ]
    };
    lines.push(
        "You reach the human and the system with the mime command (the mime skill says how; \
         `mime types` says what you may send)."
            .into(),
    );
    let mut sends = types_on(inst, role, |c| c.from == role);
    let mut receives = types_on(inst, role, |c| c.to == role);
    // What the channels carry, before the rooms add to it.
    let by_channel = (sends.clone(), receives.clone());
    let (room_lines, room_posts, room_hears) = rooms(inst, role, f.ticket);
    sends.extend(room_posts.iter().map(String::as_str));
    receives.extend(room_hears.iter().map(String::as_str));
    lines.extend(room_lines);
    let can_ask = sends.contains("question");
    for (t, dir, sentence) in SENTENCES {
        let on = if *dir == Dir::Send { &sends } else { &receives };
        if !on.contains(t) {
            continue;
        }
        let by = if *dir == Dir::Send {
            &by_channel.0
        } else {
            &by_channel.1
        };
        let sentence = match ROOM_SENTENCES.iter().find(|(r, d, _)| r == t && d == dir) {
            Some((_, _, room)) if !by.contains(t) => room,
            _ => sentence,
        };
        if *t == "propose-ticket" && !messages {
            lines.push(
                "If you find work outside your own ticket, propose it with `propose-ticket` \
                 rather than doing it in this pull request."
                    .into(),
            );
        }
        lines.push(sentence.replace("{fields}", &instance::required_fields("ready-for-review")));
        if *t == "question" {
            lines.extend(egress(inst, role, true));
        }
    }
    if !can_ask {
        lines.extend(egress(inst, role, false));
    }
    if messages {
        lines.push(
            "There's no ready-for-review for you. When you've said what you have to say, end your \
             turn: the next message wakes you."
                .into(),
        );
    }
    let mut out: String = lines.iter().map(|l| format!("- {l}\n")).collect();
    out.push_str("\nYour task is the message below.");
    out
}

/// The role's instructions: its file in the instance, or the lifecycle's
/// default, with the placeholders filled.
pub fn instructions(inst: &Instance, role: &str, f: &Facts) -> Result<String, String> {
    let r = inst
        .roles
        .get(role)
        .ok_or_else(|| format!("no role {role}"))?;
    let text = match &r.instructions {
        Some(path) => {
            let p = inst.dir.join(path);
            std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?
        }
        None if r.delivers == "messages" => DEFAULT_MESSAGES.to_string(),
        None => DEFAULT_PULL_REQUEST.to_string(),
    };
    Ok(fill(text.trim(), &r.delivers, f))
}

/// What the agent is told before its task: the instructions, then the
/// contract.
pub fn preamble(inst: &Instance, role: &str, f: &Facts) -> Result<String, String> {
    let i = instructions(inst, role, f)?;
    let c = contract(inst, role, f);
    Ok(if i.is_empty() {
        c
    } else {
        format!("{i}\n\n{c}")
    })
}

/// A path in the instance repo, as `instructions` names it: relative, and
/// staying inside the repo.
pub fn relative(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// The problems with a role's `instructions` (errors), and the types its
/// text names in backticks that the role has no channel for (warnings).
pub fn check_role(inst: &Instance, role: &str) -> (Vec<String>, Vec<String>) {
    let (mut errors, mut warnings) = (vec![], vec![]);
    let Some(r) = inst.roles.get(role) else {
        return (errors, warnings);
    };
    let Some(path) = &r.instructions else {
        return (errors, warnings);
    };
    if !relative(path) {
        errors.push(format!(
            "role {role}: instructions {path} must be a path inside the instance repo"
        ));
        return (errors, warnings);
    }
    let p = inst.dir.join(path);
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) => {
            errors.push(format!("role {role}: instructions {}: {e}", p.display()));
            return (errors, warnings);
        }
    };
    for n in unknown_placeholders(&text, &r.delivers) {
        errors.push(format!(
            "role {role}: {path} uses {n}, which a role that delivers {} doesn't have; there are: {}",
            r.delivers,
            placeholders(&r.delivers)
                .iter()
                .map(|n| format!("{{{n}}}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut mine: BTreeSet<String> = role_types(inst, role)
        .into_iter()
        .map(String::from)
        .collect();
    mine.extend(room_types(inst, role));
    let mut known: BTreeSet<&str> = instance::BUILTIN.iter().map(|(n, _)| *n).collect();
    known.extend(
        inst.mime
            .iter()
            .flat_map(|m| m.types.keys().map(String::as_str)),
    );
    known.extend(
        inst.mime
            .iter()
            .flat_map(|m| &m.channels)
            .flat_map(|c| c.types.iter().map(String::as_str)),
    );
    let mut seen = BTreeSet::new();
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 1 && known.contains(part) && !mine.contains(part) && seen.insert(part) {
            warnings.push(format!(
                "role {role}: {path} names `{part}`, which {role} has no channel to send or receive"
            ));
        }
    }
    (errors, warnings)
}

#[cfg(test)]
mod tests;
