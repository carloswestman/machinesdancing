use std::path::{Path, PathBuf};

use super::*;

// The team text, as the PR description gives it for the instance repo's
// roles/worker.md and roles/lead.md: only here, for the test.
const WORKER_MD: &str = r#"You're an agent in the {role} role, working on ticket {ticket}.
"#;
const LEAD_MD: &str = r#"You're an agent in the {role} role, working on ticket {ticket}. You talk with the human, and propose tickets for others to do.

- When the system tells you a ticket you proposed is in review, review its pull request (the mime skill's "Reviewing a pull request" says how): fetch the branch into your clone and check it out, read the ticket and the diff, run what the ticket's done-when names, and for a web change build it and look at it at 1280 and 390 wide. Then send `propose-review` to the human, saying what you couldn't check. Never review the same commit twice. You never post on GitHub, and never send to the worker.
- The ticket's done-when is the least a change must do, not what makes it good. A change that leaves the page or the code worse than before (an empty gap, a lost control, a new way to fail), or that you couldn't see when it's a web change, is `changes` or `comment`, not `approve`, even when the done-when passes. Say what's worse and what would fix it.
"#;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("regisseur-instr-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("mime")).unwrap();
    std::fs::create_dir_all(d.join("roles")).unwrap();
    for t in [] as [&str; 0] {
        std::fs::write(
            d.join(format!("mime/{t}.json")),
            r#"{"type": "object", "x-headline": "text", "properties": {"text": {"description": "d", "type": "string"}}}"#,
        )
        .unwrap();
    }
    d
}

const CHANNELS: &str = r#"
[mime.types]

[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready", "review", "conflict", "proposed"]
[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review", "propose-ticket"]
[[mime.channels]]
from = "worker"
to = "human"
types = ["question", "reply"]
[[mime.channels]]
from = "human"
to = "worker"
types = ["note"]

[[mime.channels]]
from = "system"
to = "lead"
types = ["task", "progress", "proposed"]
[[mime.channels]]
from = "lead"
to = "system"
types = ["propose-ticket"]
[[mime.channels]]
from = "lead"
to = "human"
types = ["question", "reply", "propose-review"]
[[mime.channels]]
from = "human"
to = "lead"
types = ["note"]
"#;

fn instance(d: &Path, worker: &str, lead: &str, channels: &str) -> Result<Instance, String> {
    // Every role needs its credentials to load: give the default ones unless
    // the test sets `allow` itself.
    let worker = if worker.contains("allow") {
        worker.to_string()
    } else {
        format!(
            "{worker}\nallow = [\"api.anthropic.com@claude\", \"github.com@github-git\", \"api.github.com@github-api\"]"
        )
    };
    let lead = if lead.contains("allow") {
        lead.to_string()
    } else {
        format!("{lead}\nallow = [\"api.anthropic.com@claude\"]")
    };
    std::fs::write(
        d.join("instance.toml"),
        format!(
            r#"
name = "example"
[roles.worker]
github_app = "w"
{worker}
[roles.lead]
github_app = "l"
delivers = "messages"
{lead}
[regisseur]
work = "https://github.com/o/work"
github_app = "r"
{channels}
"#
        ),
    )
    .unwrap();
    Instance::load(d)
}

fn facts<'a>(role: &'a str, repos: &'a [String]) -> Facts<'a> {
    Facts {
        role,
        ticket: "t1",
        workspace: "/w",
        repo: "o/r",
        branch: "ticket/t1",
        repos,
        work: "o/work",
    }
}

#[test]
fn a_role_with_instructions_gets_the_file_filled_then_the_contract() {
    let d = dir("file");
    std::fs::write(
        d.join("roles/worker.md"),
        "Be {role} on {ticket} in {workspace}, {repo} {branch}.",
    )
    .unwrap();
    let inst = instance(&d, "instructions = \"roles/worker.md\"", "", CHANNELS).unwrap();
    let p = preamble(&inst, "worker", &facts("worker", &[])).unwrap();
    assert!(
        p.starts_with("Be worker on t1 in /w, o/r ticket/t1.\n\n"),
        "{p}"
    );
    let (i, c) = (
        p.find("Be worker").unwrap(),
        p.find("Your workspace is /w").unwrap(),
    );
    assert!(
        i < c && p.ends_with("Your task is the message below."),
        "{p}"
    );
}

#[test]
fn a_role_without_instructions_gets_the_default() {
    let d = dir("default");
    let inst = instance(&d, "", "", CHANNELS).unwrap();
    let w = preamble(&inst, "worker", &facts("worker", &[])).unwrap();
    assert!(
        w.starts_with("You're an agent in the worker role, working on ticket t1."),
        "{w}"
    );
    let repos = vec!["o/r".to_string()];
    let l = preamble(&inst, "lead", &facts("lead", &repos)).unwrap();
    assert!(
        l.starts_with(
            "You're an agent in the lead role, working on ticket t1. You talk with the human"
        ),
        "{l}"
    );
    assert!(!l.contains("1280"), "{l}");
}

#[test]
fn the_contract_names_only_the_types_on_the_roles_channels() {
    let d = dir("types");
    let inst = instance(&d, "", "", CHANNELS).unwrap();
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(
        w.contains("`propose-ticket`") && w.contains("ready-for-review"),
        "{w}"
    );
    assert!(
        w.contains("`head` (the output of `git rev-parse HEAD` after the last push"),
        "{w}"
    );
    for t in ["`progress`", "`propose-review`"] {
        assert!(!w.contains(t), "{t}: {w}");
    }
    // No propose-ticket channel for the worker: it isn't told to propose.
    let no_propose = CHANNELS
        .replace(
            "types = [\"ready-for-review\", \"propose-ticket\"]",
            "types = [\"ready-for-review\"]",
        )
        .replace("\"conflict\", \"proposed\"]", "\"conflict\"]");
    let inst = instance(&d, "", "", &no_propose).unwrap();
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(!w.contains("propose"), "{w}");
    let l = contract(&inst, "lead", &facts("lead", &[]));
    assert!(
        l.contains("`progress`")
            && l.contains("`propose-review`")
            && l.contains("ready-for-review for you"),
        "{l}"
    );
    assert!(!l.contains("`review`") && !l.contains("`conflict`"), "{l}");
}

#[test]
fn the_contract_is_there_when_the_instructions_are_empty() {
    let d = dir("empty");
    std::fs::write(d.join("roles/worker.md"), "").unwrap();
    let inst = instance(&d, "instructions = \"roles/worker.md\"", "", CHANNELS).unwrap();
    let p = preamble(&inst, "worker", &facts("worker", &[])).unwrap();
    assert!(p.starts_with("- Your workspace is /w"), "{p}");
    assert!(
        p.contains("Deliver the work as a pull request from ticket/t1"),
        "{p}"
    );
}

#[test]
fn check_errors_on_a_missing_file_and_an_unknown_placeholder() {
    let d = dir("check");
    let e = instance(&d, "instructions = \"roles/none.md\"", "", CHANNELS).unwrap_err();
    assert!(e.contains("roles/none.md"), "{e}");
    let e = instance(&d, "instructions = \"../x.md\"", "", CHANNELS).unwrap_err();
    assert!(e.contains("inside the instance repo"), "{e}");
    std::fs::write(d.join("roles/worker.md"), "In {clones} on {branch}.").unwrap();
    let e = instance(&d, "instructions = \"roles/worker.md\"", "", CHANNELS).unwrap_err();
    assert!(e.contains("{clones}"), "{e}");
    std::fs::write(d.join("roles/worker.md"), "JSON {\"a\": 1} and {role}.").unwrap();
    instance(&d, "instructions = \"roles/worker.md\"", "", CHANNELS).unwrap();
    std::fs::write(d.join("roles/lead.md"), "On {branch}.").unwrap();
    let e = instance(&d, "", "instructions = \"roles/lead.md\"", CHANNELS).unwrap_err();
    assert!(e.contains("{branch}"), "{e}");
}

#[test]
fn check_warns_on_a_type_the_role_cannot_use() {
    let d = dir("warn");
    std::fs::write(
        d.join("roles/worker.md"),
        "Send `propose-review` and run `gh`, `question`, `ready-for-review`.",
    )
    .unwrap();
    let inst = instance(&d, "instructions = \"roles/worker.md\"", "", CHANNELS).unwrap();
    let (errors, warnings) = check_role(&inst, "worker");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`propose-review`"), "{warnings:?}");
}

#[test]
fn check_counts_the_types_a_role_has_in_a_room() {
    let d = dir("warn-room");
    std::fs::write(
        d.join("roles/lead.md"),
        "Send `propose-review` and `progress`; `ready-for-review` too.",
    )
    .unwrap();
    // The lead has no channel for propose-review, only a room post.
    let ch = CHANNELS.replace(", \"propose-review\"", "")
        + "\n[[mime.rooms]]\nfor = [\"lead\"]\nmembers = [{ who = \"agent\", post = [\"propose-review\"] }]\n";
    let inst = instance(&d, "", "instructions = \"roles/lead.md\"", &ch).unwrap();
    let (errors, warnings) = check_role(&inst, "lead");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`ready-for-review`"), "{warnings:?}");
}

// Today's first prompts, as they were written in serve.rs before the
// instructions came from the instance.
fn old_worker(a: &Facts) -> String {
    format!(
        "You're an agent in the {role} role, working on ticket {ticket}. Your workspace is {ws}, \
    a clone of https://github.com/{repo}, on the branch {branch}, with git and gh signed in for it.\n\n\
    - Deliver the work as a pull request from {branch}. You can't merge: the human does.\n\
    - You reach the human and the system with the mime command (the mime skill says how; `mime types` \
    says what you may send). If you're blocked on a decision that's the human's, ask with mime and end \
    your turn: the answer comes back as your next prompt.\n\
    - When the pull request is open and your last commit is pushed, send ready-for-review to system, \
    with the fields {fields}, and end your turn. \
    The system checks it; if something's missing, it says what.\n\
    - After that, the system may send you a review of your pull request (read it with `gh`) or a \
    conflict with main. Address it, push, and send ready-for-review again.\n\
    - The human may send a note. It isn't a new task: answer it in that same turn with a `reply` to \
    human naming it (`\"note\"` set to its id in the body), and then carry on.\n\
    - If you find work outside your own ticket, propose a ticket (`propose-ticket`) as the mime skill \
    says; don't do it in this pull request.\n\n\
    Your task is the message below.",
        role = a.role,
        ticket = a.ticket,
        ws = a.workspace,
        repo = a.repo,
        branch = a.branch,
        fields = crate::instance::required_fields("ready-for-review"),
    )
}

fn old_lead(a: &Facts, clones: &str) -> String {
    format!(
        "You're an agent in the {role} role, working on ticket {ticket}. You talk with the human, and \
    propose tickets for others to do. There's no branch and no pull request: your ticket stays open \
    until the human stops it.\n\n\
    - Read-only clones of the repos you work with, on their default branch, are in {ws}: {clones}. You \
    can't push, open a pull request, merge, or change a ticket's state; git and gh are signed in to read.\n\
    - The work repo, {work}, has the tickets in `tickets/`: read them with `gh` to see what exists \
    and what became of it.\n\
    - You reach the human and the system with the mime command (the mime skill says how; `mime types` \
    says what you may send). When you need a decision that's the human's, ask with `question` and end \
    your turn: the answer comes back as your next prompt.\n\
    - Propose each ticket with `propose-ticket` to system (the mime skill says how). It becomes a draft \
    that only the human can queue, edit or discard; you never queue.\n\
    - The system tells you what became of the tickets you proposed (queued, in review, done, blocked, \
    cancelled, discarded) with `progress`.\n\
    - When the system tells you a ticket you proposed is in review, review its pull request (the \
    mime skill's \"Reviewing a pull request\" says how): fetch the branch into your clone and check it \
    out, read the ticket and the diff, run what the ticket's done-when names, and for a web change \
    build it and look at it at 1280 and 390 wide. Then send `propose-review` to the human, saying \
    what you couldn't check. Never review the same commit twice. You never post on GitHub, and never \
    send to the worker.\n\
    - The ticket's done-when is the least a change must do, not what makes it good. A change that \
    leaves the page or the code worse than before (an empty gap, a lost control, a new way to fail), \
    or that you couldn't see when it's a web change, is `changes` or `comment`, not `approve`, even \
    when the done-when passes. Say what's worse and what would fix it.\n\
    - The human may send a note. It isn't a new task: answer it in that same turn with a `reply` to \
    human naming it (`\"note\"` set to its id in the body), and then carry on.\n\
    - There's no ready-for-review for you. When you've said what you have to say, end your turn: the \
    next message wakes you.\n\n\
    Your task is the message below.",
        role = a.role,
        ticket = a.ticket,
        ws = a.workspace,
        clones = clones,
        work = a.work,
    )
}

/// Sentences the contract says in one wording for every role, where the two
/// prompts had each its own: the old sentence, and what now says it.
const REWORDED: &[(&str, &str)] = &[
    (
        "If you're blocked on a decision that's the human's, ask with mime and end your turn: the answer comes back as your next prompt",
        "ask with `question` and end your turn: the answer comes back as your next prompt",
    ),
    (
        "When you need a decision that's the human's, ask with `question` and end your turn: the answer comes back as your next prompt",
        "ask with `question` and end your turn: the answer comes back as your next prompt",
    ),
    (
        "After that, the system may send you a review of your pull request (read it with `gh`) or a conflict with main",
        "the system may send you a `review` of your pull request (read it with `gh`)",
    ),
    (
        "If you find work outside your own ticket, propose a ticket (`propose-ticket`) as the mime skill says; don't do it in this pull request",
        "If you find work outside your own ticket, propose it with `propose-ticket` rather than doing it in this pull request",
    ),
];

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every sentence of `old` is in `new`, or its rewording is.
fn assert_sentences_kept(old: &str, new: &str) {
    let new = squash(new);
    let old = squash(old).replace(". - ", ". ");
    let mut n = 0;
    for s in old.split(". ") {
        let s = s.trim_start_matches("- ").trim_end_matches('.');
        let want = REWORDED
            .iter()
            .find(|(o, _)| *o == s)
            .map_or(s, |(_, n)| *n);
        assert!(new.contains(want), "missing: {s}\nin: {new}");
        n += 1;
    }
    assert!(n > 5);
}

#[test]
fn the_teams_files_keep_every_sentence_of_todays_prompts() {
    let d = dir("team");
    std::fs::write(d.join("roles/worker.md"), WORKER_MD).unwrap();
    std::fs::write(d.join("roles/lead.md"), LEAD_MD).unwrap();
    let inst = instance(
        &d,
        "instructions = \"roles/worker.md\"",
        "instructions = \"roles/lead.md\"",
        CHANNELS,
    )
    .unwrap();
    let w = facts("worker", &[]);
    assert_sentences_kept(&old_worker(&w), &preamble(&inst, "worker", &w).unwrap());
    let repos = vec!["o/r".to_string(), "o/s".to_string()];
    let l = facts("lead", &repos);
    assert_sentences_kept(
        &old_lead(&l, "/w/o/r, /w/o/s"),
        &preamble(&inst, "lead", &l).unwrap(),
    );
}

#[test]
fn a_sentence_is_for_the_end_of_the_channel_the_role_is_on() {
    let d = dir("dir");
    // The worker only receives question and sends progress; the lead sends
    // question and propose-review, as before.
    let ch = format!(
        "{CHANNELS}\n[[mime.channels]]\nfrom = \"lead\"\nto = \"worker\"\ntypes = [\"question\", \"propose-review\"]\n\
         [[mime.channels]]\nfrom = \"worker\"\nto = \"lead\"\ntypes = [\"progress\"]\n"
    );
    let ch = ch.replace(
        "types = [\"question\", \"reply\"]\n[[mime.channels]]\nfrom = \"human\"\nto = \"worker\"",
        "types = [\"reply\"]\n[[mime.channels]]\nfrom = \"human\"\nto = \"worker\"",
    );
    let inst = instance(&d, "", "", &ch).unwrap();
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(!w.contains("ask with `question`"), "{w}");
    assert!(!w.contains("as `propose-review`"), "{w}");
    assert!(!w.contains("`progress`"), "{w}");
    let l = contract(&inst, "lead", &facts("lead", &[]));
    assert!(
        l.contains("ask with `question`") && l.contains("`progress`"),
        "{l}"
    );
}

#[test]
fn the_lead_is_told_to_propose_each_ticket_not_only_outside_work() {
    let d = dir("lead-propose");
    let inst = instance(&d, "", "", CHANNELS).unwrap();
    let l = contract(&inst, "lead", &facts("lead", &[]));
    assert!(
        l.contains("Propose each ticket with `propose-ticket` to system"),
        "{l}"
    );
    assert!(
        !l.contains("outside your own ticket") && !l.contains("pull request."),
        "{l}"
    );
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(w.contains("work outside your own ticket, propose it with `propose-ticket` rather than doing it in this pull request"), "{w}");
}

#[test]
fn the_contract_names_the_roles_allow_list_without_credentials() {
    let d = dir("allow");
    let inst = instance(
        &d,
        "allow = [\"api.anthropic.com@claude\", \"github.com@github-git\", \"api.github.com@github-api\", \"registry.npmjs.org:443\"]",
        "allow = [\"api.anthropic.com@claude\"]",
        CHANNELS,
    )
    .unwrap();
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(
        w.contains("Your VM may reach: api.anthropic.com, github.com, api.github.com, registry.npmjs.org:443. Everything else is refused by policy."),
        "{w}"
    );
    assert!(!w.contains("github-git") && !w.contains("@claude"), "{w}");
    for s in [
        "isn't an outage: don't retry it or look for a way around it",
        "first use what's there",
        "ask once with `question`: the name, what for, and what you'd do without it",
        "Otherwise, don't ask: say in the pull request what you couldn't run or check, and why",
        "Don't ask twice for the same site in one ticket",
    ] {
        assert!(w.contains(s), "{s}: {w}");
    }
    let (q, e) = (
        w.find("ask with `question`").unwrap(),
        w.find("Your VM may reach").unwrap(),
    );
    assert!(q < e);
    let l = contract(&inst, "lead", &facts("lead", &[]));
    assert!(l.contains("Your VM may reach: api.anthropic.com."), "{l}");
    assert!(!l.contains("github.com"), "{l}");
}

#[test]
fn a_role_with_an_empty_allow_reaches_nothing_outside() {
    let d = dir("empty");
    let mut inst = instance(&d, "", "", CHANNELS).unwrap();
    inst.roles.get_mut("worker").unwrap().allow.clear();
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(w.contains("Your VM may reach nothing outside."), "{w}");
    assert!(!w.contains("Your VM may reach:"), "{w}");
}

/// The channels with those to and from `human` gone: what the rooms replace.
fn without_human_channels() -> String {
    CHANNELS
        .replace("[[mime.channels]]\nfrom = \"worker\"\nto = \"human\"\ntypes = [\"question\", \"reply\"]\n", "")
        .replace("[[mime.channels]]\nfrom = \"human\"\nto = \"worker\"\ntypes = [\"note\"]\n", "")
        .replace("[[mime.channels]]\nfrom = \"lead\"\nto = \"human\"\ntypes = [\"question\", \"reply\", \"propose-review\"]\n", "")
        .replace("[[mime.channels]]\nfrom = \"human\"\nto = \"lead\"\ntypes = [\"note\"]\n", "")
}

const ROOMS: &str = r#"
[[mime.rooms]]
for = ["worker"]
members = [
  { who = "agent", post = ["question", "progress", "reply"], wake = ["answer", "note"] },
  { who = "human", post = ["answer", "note"] },
  { who = "lead", read = true, wake = ["question"] },
]
"#;

#[test]
fn the_contract_names_the_room_a_member_may_post_in_and_one_it_only_reads() {
    let d = dir("rooms");
    let ch = format!("{}{ROOMS}", without_human_channels());
    let inst = instance(&d, "", "", &ch).unwrap();
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(
        w.contains(
            "Your ticket's room is room:ticket:t1: you may post progress, question, reply there \
             (`mime send TYPE --to room:ticket:t1`)."
        ),
        "{w}"
    );
    // The human's notes come to the room.
    assert!(w.contains("may post a note in your room"), "{w}");
    assert!(w.contains("ask with `question` in your room"), "{w}");
    let l = contract(&inst, "lead", &facts("lead", &[]));
    assert!(
        l.contains(
            "You read room:ticket:ID, the room of each ticket of worker: you can't post there."
        ),
        "{l}"
    );
    assert!(!l.contains("Your ticket's room"), "{l}");
}

#[test]
fn a_read_only_agent_is_told_it_cant_post_in_its_own_room() {
    let d = dir("rooms-ro");
    let ch = format!(
        "{}\n[[mime.rooms]]\nfor = [\"worker\"]\nmembers = [{{ who = \"agent\", read = true }}]\n",
        without_human_channels()
    );
    let inst = instance(&d, "", "", &ch).unwrap();
    let w = contract(&inst, "worker", &facts("worker", &[]));
    assert!(
        w.contains("Your ticket's room is room:ticket:t1: you read it and can't post there."),
        "{w}"
    );
}

#[test]
fn a_proposing_role_is_told_about_the_rooms_of_the_tickets_it_proposed() {
    let d = dir("rooms-proposer");
    let base = without_human_channels();
    // A template with a proposer that only reads: the worker proposes, the lead too.
    let inst = instance(&d, "", "", &format!("{base}{ROOMS_PROPOSER}")).unwrap();
    for role in ["worker", "lead"] {
        let c = contract(&inst, role, &facts(role, &[]));
        assert!(
            c.contains("You read room:ticket:ID of each ticket you proposed, while it runs: you can't post there. Tell the human what you suggest."),
            "{role}: {c}"
        );
    }
    // With a post right, it says what it may post.
    let ch = format!(
        "{base}{}",
        ROOMS_PROPOSER.replace("read = true", "post = [\"reply\"]")
    );
    let inst = instance(&dir("rooms-proposer-post"), "", "", &ch).unwrap();
    let c = contract(&inst, "lead", &facts("lead", &[]));
    assert!(
        c.contains("you may post reply there (`mime send TYPE --to room:ticket:ID`)"),
        "{c}"
    );
    // No proposer member, or a role that doesn't propose: no sentence.
    let inst = instance(&dir("rooms-noproposer"), "", "", &format!("{base}{ROOMS}")).unwrap();
    assert!(!contract(&inst, "lead", &facts("lead", &[])).contains("of each ticket you proposed"));
    let ch = base.replace(
        "types = [\"ready-for-review\", \"propose-ticket\"]",
        "types = [\"ready-for-review\"]",
    );
    let inst = instance(
        &dir("rooms-nopropose"),
        "",
        "",
        &format!("{ch}{ROOMS_PROPOSER}"),
    )
    .unwrap();
    assert!(
        !contract(&inst, "worker", &facts("worker", &[])).contains("of each ticket you proposed")
    );
}

const ROOMS_PROPOSER: &str = r#"
[[mime.rooms]]
for = ["worker"]
members = [
  { who = "agent", post = ["question"] },
  { who = "proposer", read = true, wake = ["question"] },
]
"#;

const ROOMS_FOLLOWER: &str = r#"
[[mime.rooms]]
for = ["worker"]
members = [
  { who = "agent", post = ["question"] },
  { who = "follower", read = true, wake = ["question"] },
]
"#;

#[test]
fn a_messages_role_is_told_about_the_rooms_of_the_tickets_it_follows() {
    let base = without_human_channels();
    let inst = instance(
        &dir("rooms-follower"),
        "",
        "",
        &format!("{base}{ROOMS_FOLLOWER}"),
    )
    .unwrap();
    let c = contract(&inst, "lead", &facts("lead", &[]));
    assert!(
        c.contains("You read room:ticket:ID of each ticket you follow, while it runs: you can't post there."),
        "{c}"
    );
    // A role that delivers a pull request can't follow.
    assert!(!contract(&inst, "worker", &facts("worker", &[])).contains("ticket you follow"));
    // With a post right, it says what it may post, and the type is in room_types.
    let ch = format!(
        "{base}{}",
        ROOMS_FOLLOWER.replace("read = true, wake", "post = [\"reply\"], wake")
    );
    let inst = instance(&dir("rooms-follower-post"), "", "", &ch).unwrap();
    let c = contract(&inst, "lead", &facts("lead", &[]));
    assert!(
        c.contains("of each ticket you follow, while it runs: you may post reply there"),
        "{c}"
    );
    assert!(room_types(&inst, "lead").contains("reply"));
    // And it hears what the ticket's agent posts there.
    let inst = instance(
        &dir("rooms-follower-types"),
        "",
        "",
        &format!("{base}{ROOMS_FOLLOWER}"),
    )
    .unwrap();
    assert!(room_types(&inst, "lead").contains("question"));
    // No follower member: no sentence.
    let inst = instance(&dir("rooms-nofollower"), "", "", &format!("{base}{ROOMS}")).unwrap();
    assert!(!contract(&inst, "lead", &facts("lead", &[])).contains("ticket you follow"));
}
