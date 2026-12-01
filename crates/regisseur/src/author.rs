//! Tickets written from the web app: `write`, `queue` and `discard` on the
//! viewer socket (docs/design/lead.md#writing-tickets). Each is one commit
//! to the work repo's `main`, made after the request is checked against
//! `types/ticket.json` and against the instance. The checks and the change
//! are `plan`, which only reads; `run` makes the commit, and starts again
//! from the remote's `main` if the human pushed in between.

use std::path::Path;

use serde_json::Value;

use crate::instance::{Instance, github_repo};
use crate::ticket::{self, State};
use crate::work::{Checkout, Pushed};

/// The most a ticket's text may be.
pub const MAX_TEXT: usize = 64 * 1024;

/// How many times a commit is tried when the human keeps pushing first.
const TRIES: usize = 3;

pub enum Op {
    /// The request as it came: `id`, `title`, `text`, `repo?`, `role?`, `state`.
    Write(Value),
    Queue(String),
    Discard(String),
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
    /// What the commit says, and the event's `why`.
    pub why: &'static str,
    /// Nothing differs from what's there.
    pub unchanged: bool,
}

impl Change {
    pub fn message(&self) -> String {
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
                why: "queued by the human, from the web app",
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
                why: "discarded by the human, from the web app",
                unchanged: false,
            })
        }
        Op::Write(req) => plan_write(req, dir, inst, seen),
    }
}

fn plan_write(
    req: &Value,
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
    let state = match authored.remove("state").as_ref().and_then(Value::as_str) {
        Some("draft") => State::Draft,
        Some("queued") => State::Queued,
        Some(s) => return Err(format!("state: {s:?} is not draft or queued")),
        None => return Err("state: it is required: draft or queued".into()),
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
        if role.delivers != "pull-request" {
            return Err(format!(
                "role: {r} delivers {}, not a pull request",
                role.delivers
            ));
        }
        if let Some(repo) = &repo {
            inst.assign(Some(r), Some(repo))?;
        }
    }

    let path = dir.join("tickets").join(format!("{id}.md"));
    let existing = std::fs::read_to_string(&path).ok();
    let (from, why) = match &existing {
        Some(raw) => match ticket::parse(&id, raw) {
            Ok(t) if t.state == State::Draft => {
                (Some(State::Draft), "edited by the human, from the web app")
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
        None => (None, "written by the human, from the web app"),
    };

    let mut content = format!("---\ntitle: {}\n", ticket::yaml_str(&title));
    if let Some(r) = &repo {
        content.push_str(&format!("repo: {}\n", ticket::yaml_str(r)));
    }
    if let Some(r) = &role {
        content.push_str(&format!("role: {}\n", ticket::yaml_str(r)));
    }
    content.push_str(&format!("state: {state}\n---\n"));
    if !text.trim().is_empty() {
        content.push_str(&format!("\n{}\n", text.trim()));
    }
    // What's written is what regisseur will read.
    ticket::parse(&id, &content).map_err(|e| format!("what would be written is invalid: {e}"))?;
    let unchanged = existing.as_deref() == Some(content.as_str());
    Ok(Change {
        id,
        from,
        to: Some(state),
        content: Some(content),
        why,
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
        let rel = format!("tickets/{}.md", change.id);
        let file = work.dir.join(&rel);
        match &change.content {
            Some(c) => {
                std::fs::create_dir_all(work.dir.join("tickets")).map_err(|e| e.to_string())?;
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
allow = ["api.anthropic.com@claude"]

[roles.other]
github_app = "example-other"
allow = ["api.anthropic.com@claude"]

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
question = "mime/q.json"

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
