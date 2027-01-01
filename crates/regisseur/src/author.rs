//! Tickets written from the web app: `write`, `queue` and `discard` on the
//! viewer socket (docs/design/lead.md#writing-tickets). Each is one commit
//! to the work repo's `main`, made after the request is checked against
//! `types/ticket.json` and against the instance. The checks and the change
//! are `plan`, which only reads; `run` makes the commit, and starts again
//! from the remote's `main` if the human pushed in between.

use std::path::Path;

use serde_json::Value;

use crate::instance::{Instance, github_repo};
use crate::schedule::Schedule;
use crate::ticket::{self, State};
use crate::work::{Checkout, Pushed};

/// The most followers a ticket may have.
pub const MAX_FOLLOWERS: usize = 3;

/// The most a ticket's text may be.
pub const MAX_TEXT: usize = 64 * 1024;

/// How many times a commit is tried when the human keeps pushing first.
const TRIES: usize = 3;

pub enum Op {
    /// The request as it came: `id`, `title`, `text`, `repo?`, `role?`, `state`.
    Write(Value),
    Queue(String),
    Discard(String),
    /// The human attaches a lead ticket's agent to a ticket (or detaches it);
    /// or, with `by`, a schedule does (`schedule:<name>`).
    Follow {
        ticket: String,
        lead: String,
        on: bool,
        by: Option<String>,
    },
    /// An agent's proposal: its `propose-ticket` body, as a draft.
    Propose(Proposal),
    /// A schedule's run: a new ticket from its template.
    Run(Run),
    /// The human writes a schedule (`write-schedule`): a new one, or all of an old one.
    WriteSchedule(Value),
    /// The human pauses or resumes a schedule.
    PauseSchedule {
        name: String,
        paused: bool,
    },
    DeleteSchedule(String),
}

impl Op {
    /// Where the op's file is in the work repo: a schedule's or a ticket's.
    pub fn dir(&self) -> &'static str {
        match self {
            Op::WriteSchedule(_) | Op::PauseSchedule { .. } | Op::DeleteSchedule(_) => "schedules",
            _ => "tickets",
        }
    }
}

/// A schedule's run, with everything filled in.
pub struct Run {
    /// `<schedule>-<yyyymmdd>-<hhmm>`.
    pub id: String,
    pub schedule: String,
    pub title: String,
    pub text: String,
    pub repo: Option<String>,
    pub role: Option<String>,
    /// `draft` or `queued`.
    pub state: State,
    /// When it was scheduled, for the commit.
    pub time: String,
}

impl Run {
    /// `schedule:<name>`, as `origin` says it.
    pub fn origin(&self) -> String {
        format!("schedule:{}", self.schedule)
    }
}

/// A `propose-ticket` message, and who sent it.
pub struct Proposal {
    /// The body as it came: the schema decides what's in it.
    pub body: Value,
    pub role: String,
    pub vm: String,
    /// The ticket the VM was on.
    pub on: String,
}

impl Proposal {
    /// `<role>:<vm>`, as `origin` says it.
    pub fn origin(&self) -> String {
        format!("{}:{}", self.role, self.vm)
    }
}

/// What an operation changes.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub id: String,
    /// The state it was in, if the ticket existed.
    pub from: Option<State>,
    /// The state it'll be in; none if it's deleted.
    pub to: Option<State>,
    /// The file's new contents; none to delete it.
    pub content: Option<String>,
    /// What the commit says after its subject, and the event's `why`.
    pub why: String,
    /// The commit's subject, if not `<id>: <state>`.
    pub subject: Option<String>,
    /// Nothing differs from what's there.
    pub unchanged: bool,
}

impl Change {
    pub fn message(&self) -> String {
        if let Some(s) = &self.subject {
            return s.clone();
        }
        let what = match self.to {
            Some(s) => s.as_str(),
            None => "discarded",
        };
        format!("{}: {what}\n\n{}", self.id, self.why)
    }
}

/// The ticket as it is in the clone: a draft, or why it isn't.
fn draft(dir: &Path, id: &str) -> Result<(String, String), String> {
    ticket::check_id(id)?;
    let raw = std::fs::read_to_string(dir.join("tickets").join(format!("{id}.md")))
        .map_err(|_| format!("no ticket {id}"))?;
    match ticket::parse(id, &raw) {
        Ok(t) if t.state == State::Draft => Ok((raw, t.text)),
        Ok(t) => Err(format!("{id} is {}, not a draft", t.state)),
        Err(e) => Err(format!("{id} isn't a valid ticket: {e}")),
    }
}

/// Checks `op` against the schema and the instance, and against the work
/// repo's clone in `dir`, and says what it changes. `seen` says whether an
/// id was used before.
pub fn plan(
    op: &Op,
    dir: &Path,
    inst: &Instance,
    seen: &dyn Fn(&str) -> bool,
) -> Result<Change, String> {
    match op {
        Op::Queue(id) => {
            let (raw, _) = draft(dir, id)?;
            let content = ticket::edit(&raw, &[("state", Some("queued".into()))])?;
            Ok(Change {
                id: id.clone(),
                from: Some(State::Draft),
                to: Some(State::Queued),
                content: Some(content),
                why: "queued by the human, from the web app".into(),
                subject: None,
                unchanged: false,
            })
        }
        Op::Discard(id) => {
            draft(dir, id)?;
            Ok(Change {
                id: id.clone(),
                from: Some(State::Draft),
                to: None,
                content: None,
                why: "discarded by the human, from the web app".into(),
                subject: None,
                unchanged: false,
            })
        }
        Op::Follow {
            ticket,
            lead,
            on,
            by,
        } => plan_follow(dir, ticket, lead, *on, by.as_deref()),
        Op::Write(req) => plan_write(req, None, dir, inst, seen),
        Op::Propose(p) => plan_write(&p.body, Some(p), dir, inst, seen),
        Op::Run(r) => plan_run(r, dir, inst, seen),
        Op::WriteSchedule(req) => plan_write_schedule(req, dir, inst),
        Op::PauseSchedule { name, paused } => plan_pause(name, *paused, dir),
        Op::DeleteSchedule(name) => {
            let _ = schedule_file(dir, name)?;
            Ok(schedule_change(
                name,
                None,
                "deleted by the human, from the web app",
                "deleted",
                false,
            ))
        }
    }
}

/// A schedule's file in the clone, as written, and whether it parses.
fn schedule_file(dir: &Path, name: &str) -> Result<(String, Result<Schedule, String>), String> {
    if !crate::is_name(name) {
        return Err(format!(
            "{name}: a schedule's name must be lowercase letters, digits and dashes"
        ));
    }
    let raw = std::fs::read_to_string(dir.join("schedules").join(format!("{name}.md")))
        .map_err(|_| format!("no schedule {name}"))?;
    let parsed = Schedule::parse(name, &raw);
    Ok((raw, parsed))
}

/// A schedule's change: `content` is the file's new text, none to delete it.
fn schedule_change(
    name: &str,
    content: Option<String>,
    why: &str,
    what: &str,
    unchanged: bool,
) -> Change {
    Change {
        id: name.to_string(),
        from: None,
        to: None,
        content,
        why: why.to_string(),
        subject: Some(format!("schedule {name}: {what}\n\n{why}")),
        unchanged,
    }
}

fn plan_pause(name: &str, paused: bool, dir: &Path) -> Result<Change, String> {
    let (raw, parsed) = schedule_file(dir, name)?;
    parsed.map_err(|e| {
        format!("schedule {name} isn't valid, so it can't be paused or resumed: {e}")
    })?;
    let content = ticket::edit(&raw, &[("paused", Some(paused.to_string()))])?;
    let (what, why) = if paused {
        ("paused", "paused by the human, from the web app")
    } else {
        ("resumed", "resumed by the human, from the web app")
    };
    Ok(schedule_change(
        name,
        Some(content.clone()),
        why,
        what,
        content == raw,
    ))
}

/// `write-schedule`: `name`, `title`, `text`, `repo?`, `role?`, `cron`,
/// `tz?`, `state`, `followed_by?` and `paused?` (kept, if not said).
fn plan_write_schedule(req: &Value, dir: &Path, inst: &Instance) -> Result<Change, String> {
    let Some(fields) = req.as_object() else {
        return Err("write-schedule: not an object".into());
    };
    let mut fields = fields.clone();
    fields.remove("op");
    fields.remove("via");
    let name = match fields.remove("name") {
        Some(Value::String(n)) => n,
        _ => return Err("name: it is required".into()),
    };
    let text = match fields.remove("text") {
        Some(Value::String(t)) => t,
        Some(_) => return Err("text: it must be text".into()),
        None => String::new(),
    };
    if let Some(k) = fields.keys().find(|k| {
        ![
            "title",
            "repo",
            "role",
            "cron",
            "tz",
            "state",
            "followed_by",
            "paused",
        ]
        .contains(&k.as_str())
    }) {
        return Err(format!("{k}: not a field of a schedule"));
    }
    if text.len() > MAX_TEXT {
        return Err(format!(
            "text: {} bytes, over the {} KiB it may be",
            text.len(),
            MAX_TEXT / 1024
        ));
    }
    let path = dir.join("schedules").join(format!("{name}.md"));
    let existing = std::fs::read_to_string(&path).ok();
    // A pause isn't said by an edit: it stays as it was.
    if !fields.contains_key("paused") {
        let was = existing
            .as_deref()
            .and_then(|raw| Schedule::parse(&name, raw).ok())
            .is_some_and(|s| s.paused);
        fields.insert("paused".into(), Value::Bool(was));
    }
    // Blank optional fields are none.
    for k in ["repo", "role", "followed_by"] {
        if fields.get(k).and_then(Value::as_str) == Some("") {
            fields.remove(k);
        }
    }
    let s = Schedule::from_fields(&name, &Value::Object(fields), text)?;
    inst.check_schedule(&s)?;
    let content = s.render();
    let (what, why) = if existing.is_some() {
        ("edited", "edited by the human, from the web app")
    } else {
        ("written", "written by the human, from the web app")
    };
    let unchanged = existing.as_deref() == Some(content.as_str());
    Ok(schedule_change(&name, Some(content), why, what, unchanged))
}

/// A schedule's run: a new ticket with the template's fields and the
/// schedule as its origin. An id in use, in the clone, makes nothing (the
/// change is `unchanged`); one used before, and gone, is refused.
fn plan_run(
    run: &Run,
    dir: &Path,
    inst: &Instance,
    seen: &dyn Fn(&str) -> bool,
) -> Result<Change, String> {
    ticket::check_id(&run.id)?;
    if !matches!(run.state, State::Draft | State::Queued) {
        return Err(format!("a run is a draft or queued, not {}", run.state));
    }
    if run.title.trim().is_empty() {
        return Err("title: it is empty".into());
    }
    if run.text.len() > MAX_TEXT {
        return Err(format!(
            "text: {} bytes, over the {} KiB it may be",
            run.text.len(),
            MAX_TEXT / 1024
        ));
    }
    inst.assign(run.role.as_deref(), run.repo.as_deref())?;
    let path = dir.join("tickets").join(format!("{}.md", run.id));
    let why = format!("made by schedule {}, for {}", run.schedule, run.time);
    let mut content = format!("---\ntitle: {}\n", ticket::yaml_str(&run.title));
    if let Some(r) = &run.repo {
        content.push_str(&format!("repo: {}\n", ticket::yaml_str(r)));
    }
    if let Some(r) = &run.role {
        content.push_str(&format!("role: {}\n", ticket::yaml_str(r)));
    }
    content.push_str(&format!(
        "state: {}\norigin: {}\n---\n",
        run.state,
        ticket::yaml_str(&run.origin())
    ));
    if !run.text.trim().is_empty() {
        content.push_str(&format!("\n{}\n", run.text.trim()));
    }
    ticket::parse(&run.id, &content)
        .map_err(|e| format!("what would be written is invalid: {e}"))?;
    let existing = std::fs::read_to_string(&path).ok();
    if existing.is_none() && seen(&run.id) {
        return Err(format!(
            "{} was a ticket before, even if it's gone: ids aren't used twice",
            run.id
        ));
    }
    Ok(Change {
        id: run.id.clone(),
        from: existing.is_some().then_some(run.state),
        to: Some(run.state),
        // An id taken makes nothing, whatever the file says now.
        unchanged: existing.is_some(),
        content: Some(content),
        subject: Some(format!("{}: {}\n\n{why}", run.id, run.state)),
        why,
    })
}

/// `follow` or `unfollow`: the ticket's `followers`, with `lead` added or
/// removed. The lead ticket's own checks (a messages role, running) are
/// regisseur's, from what it knows; these are the ticket's.
fn plan_follow(
    dir: &Path,
    id: &str,
    lead: &str,
    on: bool,
    by: Option<&str>,
) -> Result<Change, String> {
    ticket::check_id(id)?;
    ticket::check_id(lead)?;
    let raw = std::fs::read_to_string(dir.join("tickets").join(format!("{id}.md")))
        .map_err(|_| format!("no ticket {id}"))?;
    let t = ticket::parse(id, &raw).map_err(|e| format!("{id} isn't a valid ticket: {e}"))?;
    if t.state.finished() {
        return Err(format!("{id} is {} already: nothing follows it", t.state));
    }
    let mut followers = t.followers.clone();
    if on {
        if lead == id {
            return Err(format!("{id} can't follow itself"));
        }
        if !followers.iter().any(|f| f == lead) {
            if followers.len() >= MAX_FOLLOWERS {
                return Err(format!(
                    "{id} has {} followers already, the most it may have: unfollow one first",
                    followers.len()
                ));
            }
            followers.push(lead.to_string());
        }
    } else {
        followers.retain(|f| f != lead);
    }
    let content = ticket::edit(
        &raw,
        &[(
            "followers",
            (!followers.is_empty()).then(|| ticket::yaml_list(&followers)),
        )],
    )?;
    let what = if on {
        "followed by"
    } else {
        "no longer followed by"
    };
    let who = match by {
        Some(b) => b.to_string(),
        None => "the human, from the web app".to_string(),
    };
    Ok(Change {
        id: id.to_string(),
        from: Some(t.state),
        to: Some(t.state),
        why: format!("{what} {lead}, by {who}"),
        subject: Some(format!("{id}: {what} {lead}\n\nby {who}")),
        unchanged: content == raw,
        content: Some(content),
    })
}

/// How many open drafts `origin` has in the clone: `state: draft`, and
/// it as their `origin`.
fn open_drafts(dir: &Path, origin: &str) -> usize {
    let Ok(files) = std::fs::read_dir(dir.join("tickets")) else {
        return 0;
    };
    files
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().into_string().ok()?;
            let id = name.strip_suffix(".md")?.to_string();
            ticket::parse(&id, &std::fs::read_to_string(f.path()).ok()?).ok()
        })
        .filter(|t| t.state == State::Draft && t.origin.as_deref() == Some(origin))
        .count()
}

/// A `write` from the human, or (with `proposal`) an agent's
/// `propose-ticket`: the same checks and file, but a proposal is always a
/// new draft, with `origin`, and capped.
fn plan_write(
    req: &Value,
    proposal: Option<&Proposal>,
    dir: &Path,
    inst: &Instance,
    seen: &dyn Fn(&str) -> bool,
) -> Result<Change, String> {
    let Some(fields) = req.as_object() else {
        return Err("write: not an object".into());
    };
    // The state is `write`'s own; the rest is what an author writes, and
    // nothing else is taken. (`op` and `via` are the socket's.)
    let mut authored = fields.clone();
    authored.remove("op");
    authored.remove("via");
    let state = if proposal.is_some() {
        // A proposal has no state to say: the schema refuses one.
        State::Draft
    } else {
        match authored.remove("state").as_ref().and_then(Value::as_str) {
            Some("draft") => State::Draft,
            Some("queued") => State::Queued,
            Some(s) => return Err(format!("state: {s:?} is not draft or queued")),
            None => return Err("state: it is required: draft or queued".into()),
        }
    };
    let authored = Value::Object(authored);
    ticket::check_authored(&authored)?;
    let get = |k: &str| authored[k].as_str().map(String::from);
    let (id, title, text) = (
        get("id").unwrap(),
        get("title").unwrap(),
        get("text").unwrap(),
    );
    let (repo, role) = (get("repo"), get("role"));
    if title.trim().is_empty() {
        return Err("title: it is empty".into());
    }
    if text.len() > MAX_TEXT {
        return Err(format!(
            "text: {} bytes, over the {} KiB it may be",
            text.len(),
            MAX_TEXT / 1024
        ));
    }
    if let Some(r) = &repo
        && !inst
            .repos
            .iter()
            .any(|x| github_repo(&x.url).as_deref() == Some(r))
    {
        return Err(format!("repo: the instance has no repo {r}"));
    }
    if let Some(r) = &role {
        let Some(role) = inst.roles.get(r) else {
            return Err(format!("role: the instance has no role {r}"));
        };
        if !crate::instance::DELIVERS.contains(&role.delivers.as_str()) {
            return Err(format!(
                "role: {r} delivers {}, not a pull request",
                role.delivers
            ));
        }
        // An agent may propose work for a role that delivers a pull request;
        // starting a lead is the human's.
        if proposal.is_some() && role.delivers != "pull-request" {
            return Err(format!(
                "role: {r} delivers {}, not a pull request: only the human starts it",
                role.delivers
            ));
        }
        if let Some(repo) = &repo {
            inst.assign(Some(r), Some(repo))?;
        }
    }

    let path = dir.join("tickets").join(format!("{id}.md"));
    let existing = std::fs::read_to_string(&path).ok();
    let mut origin = proposal.map(Proposal::origin);
    let mut followers: Vec<String> = vec![];
    let in_use = || format!("{id} is in use already: ids aren't used twice");
    // A proposal read twice (regisseur died between handling it and
    // acknowledging it) finds its own draft, word for word: not a clash.
    let replay = match (&existing, proposal) {
        (Some(raw), Some(p)) => ticket::parse(&id, raw)
            .is_ok_and(|t| t.state == State::Draft && t.origin.as_deref() == Some(&p.origin())),
        _ => false,
    };
    let (from, why) = match &existing {
        Some(_) if proposal.is_some() && !replay => return Err(in_use()),
        Some(_) if replay => (
            Some(State::Draft),
            format!(
                "proposed by {} on {}",
                origin.as_deref().unwrap_or_default(),
                proposal.map_or("", |p| p.on.as_str())
            ),
        ),
        Some(raw) => match ticket::parse(&id, raw) {
            Ok(t) if t.state == State::Draft => {
                // The human's edit doesn't remove who proposed it.
                origin = t.origin;
                followers = t.followers;
                (
                    Some(State::Draft),
                    "edited by the human, from the web app".to_string(),
                )
            }
            Ok(t) => {
                return Err(format!(
                    "{id} is {} already: only a draft can be written over",
                    t.state
                ));
            }
            Err(e) => return Err(format!("{id} is already a ticket, an invalid one: {e}")),
        },
        None if seen(&id) => {
            return Err(format!(
                "{id} was a ticket before, even if it's gone: ids aren't used twice"
            ));
        }
        None => match proposal {
            Some(p) => (None, format!("proposed by {} on {}", p.origin(), p.on)),
            None => (None, "written by the human, from the web app".to_string()),
        },
    };
    if let Some(p) = proposal.filter(|_| !replay) {
        let (o, cap) = (p.origin(), inst.roles.get(&p.role).map_or(3, |r| r.drafts));
        let open = open_drafts(dir, &o);
        if open >= cap {
            return Err(format!(
                "{o} has {open} open drafts, and {cap} is the most one {} VM may have: wait until the human queues or discards some",
                p.role
            ));
        }
    }

    let mut content = format!("---\ntitle: {}\n", ticket::yaml_str(&title));
    if let Some(r) = &repo {
        content.push_str(&format!("repo: {}\n", ticket::yaml_str(r)));
    }
    if let Some(r) = &role {
        content.push_str(&format!("role: {}\n", ticket::yaml_str(r)));
    }
    content.push_str(&format!("state: {state}\n"));
    if let Some(o) = &origin {
        content.push_str(&format!("origin: {}\n", ticket::yaml_str(o)));
    }
    if !followers.is_empty() {
        content.push_str(&format!("followers: {}\n", ticket::yaml_list(&followers)));
    }
    content.push_str("---\n");
    if !text.trim().is_empty() {
        content.push_str(&format!("\n{}\n", text.trim()));
    }
    // What's written is what regisseur will read.
    ticket::parse(&id, &content).map_err(|e| format!("what would be written is invalid: {e}"))?;
    let unchanged = existing.as_deref() == Some(content.as_str());
    if replay && !unchanged {
        return Err(in_use());
    }
    let subject = proposal.map(|_| format!("{id}: draft, {why}"));
    Ok(Change {
        id,
        from,
        to: Some(state),
        content: Some(content),
        why,
        subject,
        unchanged,
    })
}

/// Makes the commit for `op` and pushes it, from a clone synced just
/// before; if the human pushed first, again from what they pushed, so the
/// checks see it too.
pub async fn run(
    work: &Checkout,
    token: &str,
    author: (&str, &str),
    op: &Op,
    inst: &Instance,
    seen: &dyn Fn(&str) -> bool,
) -> Result<Change, String> {
    for attempt in 0..TRIES {
        work.sync(token).await?;
        let change = plan(op, &work.dir, inst, seen).map_err(|e| {
            if attempt > 0 {
                format!("{e} (the work repo changed meanwhile)")
            } else {
                e
            }
        })?;
        if change.unchanged {
            return Ok(change);
        }
        let rel = format!("{}/{}.md", op.dir(), change.id);
        let file = work.dir.join(&rel);
        match &change.content {
            Some(c) => {
                std::fs::create_dir_all(work.dir.join(op.dir())).map_err(|e| e.to_string())?;
                std::fs::write(&file, c).map_err(|e| format!("{rel}: {e}"))?;
            }
            None => std::fs::remove_file(&file).map_err(|e| format!("{rel}: {e}"))?,
        }
        work.commit(token, &rel, &change.message(), author).await?;
        if work.push(token).await? == Pushed::Yes {
            return Ok(change);
        }
    }
    Err("the work repo keeps changing under it: nothing was written; try again".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;
    use std::process::Command;

    fn scratch(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("regisseur-author-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn instance(dir: &Path) -> Instance {
        std::fs::create_dir_all(dir.join("mime")).unwrap();
        std::fs::write(dir.join("mime/q.json"), r#"{"type": "object"}"#).unwrap();
        std::fs::write(
            dir.join("instance.toml"),
            r#"
name = "example"

[roles.worker]
github_app = "example-worker"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]

[roles.other]
github_app = "example-other"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]

[[repos]]
url = "https://github.com/o/r"
roles = ["worker"]

[[repos]]
url = "https://github.com/o/s"
roles = ["other"]

[regisseur]
work = "https://github.com/o/work"
github_app = "example-regisseur"

[mime.types]

[[mime.channels]]
from = "worker"
to = "human"
types = ["question"]

[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["propose-ticket"]

[[mime.channels]]
from = "system"
to = "worker"
types = ["proposed"]

[[mime.channels]]
from = "system"
to = "other"
types = ["task", "not-ready"]

[[mime.channels]]
from = "other"
to = "system"
types = ["ready-for-review"]
"#,
        )
        .unwrap();
        Instance::load(dir).unwrap()
    }

    fn write(id: &str, state: &str) -> Op {
        Op::Write(
            json!({"op": "write", "via": "viewer", "id": id, "title": "A title",
            "text": "The text.\n", "state": state}),
        )
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A bare repo with one commit on main, and the clone regisseur keeps.
    fn work_repo(name: &str) -> (PathBuf, Checkout) {
        let root = scratch(name);
        let bare = root.join("work.git");
        git(&root, &["init", "-q", "--bare", "-b", "main", "work.git"]);
        let seed = root.join("seed");
        git(&root, &["clone", "-q", bare.to_str().unwrap(), "seed"]);
        std::fs::create_dir_all(seed.join("tickets")).unwrap();
        std::fs::write(
            seed.join("tickets/human.md"),
            "---\ntitle: By hand\nstate: queued\n---\n\nText\n",
        )
        .unwrap();
        git(&seed, &["add", "."]);
        git(&seed, &["commit", "-q", "-m", "first"]);
        git(&seed, &["push", "-q", "origin", "HEAD:main"]);
        let work = Checkout::new(bare.to_str().unwrap(), &root.join("clone"));
        (root, work)
    }

    #[test]
    fn refuses_with_why() {
        let dir = scratch("refuses");
        let inst = instance(&dir);
        let tickets = dir.join("tickets");
        std::fs::create_dir_all(&tickets).unwrap();
        std::fs::write(
            tickets.join("a-draft.md"),
            "---\ntitle: d\nstate: draft\n---\n\nx\n",
        )
        .unwrap();
        std::fs::write(
            tickets.join("a-queued.md"),
            "---\ntitle: q\nstate: queued\n---\n\nx\n",
        )
        .unwrap();
        std::fs::write(
            tickets.join("broken.md"),
            "---\ntitle: q\nstate: nope\n---\n",
        )
        .unwrap();
        let seen = |id: &str| id == "gone";
        let refused = |op: Op| plan(&op, &dir, &inst, &seen).unwrap_err();
        let with = |k: &str, v: Value| {
            let Op::Write(mut r) = write("fresh", "draft") else {
                unreachable!()
            };
            r[k] = v;
            Op::Write(r)
        };

        // An id in use, unless it's a draft; one seen before; a bad one.
        assert!(refused(write("a-queued", "draft")).contains("queued already"));
        assert!(refused(write("broken", "draft")).contains("invalid"));
        assert!(refused(write("gone", "draft")).contains("before"));
        assert!(refused(with("id", json!("Bad_Id"))).starts_with("id: "));
        // States: only draft or queued.
        assert!(refused(write("fresh", "done")).contains("draft or queued"));
        assert!(refused(write("fresh", "in-flight")).contains("draft or queued"));
        assert!(refused(with("state", json!(null))).contains("state"));
        // What the schema says.
        assert!(refused(with("title", json!(""))).starts_with("title: "));
        assert!(refused(with("title", json!("  "))).contains("title"));
        assert!(refused(with("origin", json!("planner"))).contains("origin"));
        // What the instance says.
        assert!(refused(with("repo", json!("o/nope"))).contains("no repo o/nope"));
        assert!(refused(with("role", json!("nobody"))).contains("no role nobody"));
        let e = refused(Op::Write({
            let Op::Write(mut r) = write("fresh", "draft") else {
                unreachable!()
            };
            r["role"] = json!("worker");
            r["repo"] = json!("o/s");
            r
        }));
        assert!(e.contains("doesn't work on o/s"), "{e}");
        let mut other = instance(&dir);
        other.roles.get_mut("worker").unwrap().delivers = "report".into();
        let e = plan(&with("role", json!("worker")), &dir, &other, &seen).unwrap_err();
        assert!(e.contains("not a pull request"), "{e}");
        // The body's size.
        let big = "x".repeat(MAX_TEXT + 1);
        assert!(refused(with("text", json!(big))).contains("64 KiB"));
        let fits = "x".repeat(MAX_TEXT);
        plan(&with("text", json!(fits)), &dir, &inst, &seen).unwrap();
        // Queue and discard: only a draft.
        for op in [Op::Queue("a-queued".into()), Op::Discard("a-queued".into())] {
            assert!(refused(op).contains("queued, not a draft"));
        }
        assert!(refused(Op::Queue("nope".into())).contains("no ticket"));
        assert!(refused(Op::Discard("../x".into())).contains("id must be"));
        assert!(refused(Op::Queue("broken".into())).contains("isn't a valid ticket"));
    }

    #[test]
    fn plans_what_it_writes() {
        let dir = scratch("plans");
        let inst = instance(&dir);
        let op = Op::Write(
            json!({"id": "x", "title": "Say: \"hi\"", "text": "Body\n\nmore\n",
            "repo": "o/r", "role": "worker", "state": "queued"}),
        );
        let c = plan(&op, &dir, &inst, &|_| false).unwrap();
        assert_eq!((c.from, c.to), (None, Some(State::Queued)));
        let content = c.content.clone().unwrap();
        let t = ticket::parse("x", &content).unwrap();
        assert_eq!(
            (
                t.title.as_str(),
                t.repo.as_deref(),
                t.role.as_deref(),
                t.text.as_str()
            ),
            ("Say: \"hi\"", Some("o/r"), Some("worker"), "Body\n\nmore")
        );
        assert_eq!(
            c.message(),
            "x: queued\n\nwritten by the human, from the web app"
        );
    }

    #[tokio::test]
    async fn commits_once_each() {
        let (root, work) = work_repo("commits");
        let inst = instance(&root);
        let go = |op: Op| {
            let (work, inst) = (&work, &inst);
            async move { run(work, "", ("regisseur[bot]", "r@bot"), &op, inst, &|_| false).await }
        };
        let bare = root.join("work.git");
        let count = || {
            git(&bare, &["rev-list", "--count", "main"])
                .trim()
                .parse::<usize>()
                .unwrap()
        };
        // The newest commit: this subject, its body ending so.
        let last = |subject: &str, ends: &str| {
            let l = git(&bare, &["log", "-1", "--format=%s|%b", "main"]);
            assert_eq!(l.trim(), format!("{subject}|{ends}"));
        };
        assert_eq!(count(), 1);

        go(write("one", "draft")).await.unwrap();
        assert_eq!(count(), 2);
        last("one: draft", "written by the human, from the web app");

        // An edit of a draft: still a draft, or queued.
        let Op::Write(mut edit) = write("one", "draft") else {
            unreachable!()
        };
        edit["title"] = json!("A new title");
        let c = go(Op::Write(edit.clone())).await.unwrap();
        assert_eq!(c.from, Some(State::Draft));
        assert_eq!(count(), 3);
        last("one: draft", "edited by the human, from the web app");
        // The same again changes nothing, and commits nothing.
        go(Op::Write(edit.clone())).await.unwrap();
        assert_eq!(count(), 3);
        edit["state"] = json!("queued");
        go(Op::Write(edit)).await.unwrap();
        assert_eq!(count(), 4);
        let one = git(&root.join("work.git"), &["show", "main:tickets/one.md"]);
        assert!(
            one.contains("title: \"A new title\"") && one.contains("state: queued"),
            "{one}"
        );
        // ...and then it's refused.
        let e = go(write("one", "draft")).await.unwrap_err();
        assert!(e.contains("queued already"), "{e}");
        assert_eq!(count(), 4);

        // Queue one draft, discard another.
        go(write("two", "draft")).await.unwrap();
        go(write("three", "draft")).await.unwrap();
        go(Op::Queue("two".into())).await.unwrap();
        last("two: queued", "queued by the human, from the web app");
        go(Op::Discard("three".into())).await.unwrap();
        last(
            "three: discarded",
            "discarded by the human, from the web app",
        );
        assert_eq!(count(), 8);
        let files = git(
            &root.join("work.git"),
            &["ls-tree", "--name-only", "main:tickets/"],
        );
        assert_eq!(
            files.lines().collect::<Vec<_>>(),
            ["human.md", "one.md", "two.md"]
        );
        let two = git(&root.join("work.git"), &["show", "main:tickets/two.md"]);
        assert!(two.contains("state: queued"), "{two}");
        // A ticket the human made by hand isn't a draft.
        let e = go(Op::Discard("human".into())).await.unwrap_err();
        assert!(e.contains("not a draft"), "{e}");
    }

    /// A hook that plays the human: the first push is refused, after the
    /// human's own lands, `file` written as queued.
    fn human_pushes_first(root: &Path, file: &str) {
        let rival = root.join("rival");
        if !rival.exists() {
            git(
                root,
                &[
                    "clone",
                    "-q",
                    root.join("work.git").to_str().unwrap(),
                    "rival",
                ],
            );
        }
        let _ = std::fs::remove_file(root.join("flag"));
        let hook = root.join("work.git/hooks/pre-receive");
        std::fs::write(
            &hook,
            format!(
                "#!/bin/sh\n[ -e '{r}/flag' ] && exit 0\ntouch '{r}/flag'\n\
                 unset GIT_QUARANTINE_PATH GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_DIR\n\
                 cd '{rival}' && git pull -q origin main && \
                 printf -- '---\\ntitle: mine\\nstate: queued\\n---\\n' > tickets/{file}.md && \
                 git add . && git -c user.name=h -c user.email=h@h commit -q -m 'human: {file}' && \
                 git push -q origin HEAD:main\n\
                 echo 'rejected: the human pushed' >&2\nexit 1\n",
                r = root.display(),
                rival = rival.display()
            ),
        )
        .unwrap();
        Command::new("chmod").arg("+x").arg(&hook).status().unwrap();
    }

    fn proposal(id: &str) -> Proposal {
        Proposal {
            body: json!({"id": id, "title": "Next door", "text": "What, why, done when.\n"}),
            role: "worker".into(),
            vm: "cfb213e9".into(),
            on: "my-ticket".into(),
        }
    }

    #[tokio::test]
    async fn a_proposal_is_a_draft_with_its_origin() {
        let (root, work) = work_repo("propose");
        let inst = instance(&root);
        let bare = root.join("work.git");
        let go = |op: Op| {
            let (work, inst) = (&work, &inst);
            async move { run(work, "", ("regisseur[bot]", "r@bot"), &op, inst, &|_| false).await }
        };
        let c = go(Op::Propose(proposal("one"))).await.unwrap();
        assert_eq!((c.from, c.to), (None, Some(State::Draft)));
        assert_eq!(
            git(&bare, &["log", "-1", "--format=%B", "main"]).trim(),
            "one: draft, proposed by worker:cfb213e9 on my-ticket"
        );
        let file = git(&bare, &["show", "main:tickets/one.md"]);
        let t = ticket::parse("one", &file).unwrap();
        assert_eq!(t.state, State::Draft);
        assert_eq!(t.origin.as_deref(), Some("worker:cfb213e9"));

        // The human queues it, or edits it: the origin stays.
        let Op::Write(mut edit) = write("one", "draft") else {
            unreachable!()
        };
        edit["title"] = json!("Edited");
        go(Op::Write(edit.clone())).await.unwrap();
        let t = ticket::parse("one", &git(&bare, &["show", "main:tickets/one.md"])).unwrap();
        assert_eq!(
            (t.title.as_str(), t.origin.as_deref()),
            ("Edited", Some("worker:cfb213e9"))
        );
        edit["state"] = json!("queued");
        go(Op::Write(edit)).await.unwrap();
        let t = ticket::parse("one", &git(&bare, &["show", "main:tickets/one.md"])).unwrap();
        assert_eq!(t.state, State::Queued);
        assert_eq!(t.origin.as_deref(), Some("worker:cfb213e9"));
        go(Op::Propose(proposal("two"))).await.unwrap();
        go(Op::Queue("two".into())).await.unwrap();
        let t = ticket::parse("two", &git(&bare, &["show", "main:tickets/two.md"])).unwrap();
        assert_eq!(
            (t.state, t.origin.as_deref()),
            (State::Queued, Some("worker:cfb213e9"))
        );
    }

    #[test]
    fn a_proposal_is_refused_with_why() {
        let dir = scratch("propose-refuses");
        let inst = instance(&dir);
        let tickets = dir.join("tickets");
        std::fs::create_dir_all(&tickets).unwrap();
        let draft =
            |origin: &str| format!("---\ntitle: d\nstate: draft\norigin: \"{origin}\"\n---\n\nx\n");
        std::fs::write(tickets.join("used.md"), draft("other:aaaa0000")).unwrap();
        let seen = |id: &str| id == "gone";
        let refused = |p: Proposal| match plan(&Op::Propose(p), &dir, &inst, &seen) {
            Err(e) => e,
            Ok(_) => panic!("a proposal that should be refused was planned"),
        };
        let with = |k: &str, v: Value| {
            let mut p = proposal("fresh");
            p.body[k] = v;
            p
        };
        assert!(refused(proposal("used")).contains("in use"));
        assert!(refused(proposal("gone")).contains("before"));
        // No state, no origin, nothing reserved or unknown.
        for (k, v) in [
            ("state", json!("queued")),
            ("state", json!("draft")),
            ("origin", json!("worker:x")),
            ("followers", json!(["lead-1"])),
            ("after", json!("x")),
            ("agents", json!({})),
        ] {
            let e = refused(with(k, v));
            assert!(e.contains(k), "{k}: {e}");
        }
        assert!(refused(with("role", json!("nobody"))).contains("no role nobody"));
        assert!(refused(with("repo", json!("o/nope"))).contains("no repo o/nope"));
        assert!(refused(with("id", json!("Bad_Id"))).starts_with("id: "));

        // The cap: three open drafts for this VM; another VM's don't count.
        for n in 0..3 {
            std::fs::write(
                tickets.join(format!("mine-{n}.md")),
                draft("worker:cfb213e9"),
            )
            .unwrap();
        }
        std::fs::write(
            tickets.join("queued.md"),
            "---\ntitle: q\nstate: queued\norigin: \"worker:cfb213e9\"\n---\n",
        )
        .unwrap();
        let e = refused(proposal("fourth"));
        assert!(
            e.contains("3 open drafts") && e.contains("3 is the most"),
            "{e}"
        );
        let mut other = proposal("fourth");
        other.vm = "dddd1111".into();
        plan(&Op::Propose(other), &dir, &inst, &seen).unwrap();
        // Queueing one makes room.
        std::fs::write(
            tickets.join("mine-0.md"),
            "---\ntitle: d\nstate: queued\norigin: \"worker:cfb213e9\"\n---\n",
        )
        .unwrap();
        plan(&Op::Propose(proposal("fourth")), &dir, &inst, &seen).unwrap();
        // The role's own cap.
        let mut small = instance(&dir);
        small.roles.get_mut("worker").unwrap().drafts = 2;
        assert!(plan(&Op::Propose(proposal("fourth")), &dir, &small, &seen).is_err());

        // A role that doesn't deliver a pull request.
        let mut report = instance(&dir);
        report.roles.get_mut("worker").unwrap().delivers = "report".into();
        let e = plan(
            &Op::Propose(with("role", json!("worker"))),
            &dir,
            &report,
            &seen,
        )
        .unwrap_err();
        assert!(e.contains("not a pull request"), "{e}");

        // The human can't set origin.
        let Op::Write(mut w) = write("fresh", "draft") else {
            unreachable!()
        };
        w["origin"] = json!("worker:cfb213e9");
        assert!(
            plan(&Op::Write(w), &dir, &inst, &seen)
                .unwrap_err()
                .contains("origin")
        );
    }

    #[tokio::test]
    async fn starts_again_when_the_human_pushed_first() {
        let (root, work) = work_repo("race");
        let inst = instance(&root);
        let subjects = || git(&root.join("work.git"), &["log", "--format=%s", "main"]);

        // The same id as the human's: refused, with why, and nothing of ours stays.
        human_pushes_first(&root, "raced");
        let e = run(
            &work,
            "",
            ("b", "b@b"),
            &write("raced", "draft"),
            &inst,
            &|_| false,
        )
        .await
        .unwrap_err();
        assert!(
            e.contains("queued already") && e.contains("changed meanwhile"),
            "{e}"
        );
        assert_eq!(
            subjects().lines().collect::<Vec<_>>(),
            ["human: raced", "first"]
        );

        // Another id: written on top of the human's commit.
        human_pushes_first(&root, "other");
        run(
            &work,
            "",
            ("b", "b@b"),
            &write("mine", "draft"),
            &inst,
            &|_| false,
        )
        .await
        .unwrap();
        assert_eq!(
            subjects().lines().collect::<Vec<_>>(),
            ["mine: draft", "human: other", "human: raced", "first"]
        );
    }
}
