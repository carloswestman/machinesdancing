//! Notes: from the human to a running agent, and its replies. The runner
//! runs against a fake host: a script that stands in for `sudo`, and answers
//! `mime` and `jete exec` from files.

use std::path::PathBuf;
use std::time::Duration;

use regisseur::harness::Harness;
use regisseur::host::Host;
use regisseur::instance::{BUILTIN, Budget};
use regisseur::runner::{Report, Runner};
use regisseur::state::{Agent, Status};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

const VM: &str = "aaaa0000";

/// The fake host's script. `mime wait` hands over one file of `inbox/` at a
/// time; a turn (`jete exec ... claude`) writes its prompt to `prompts/N`,
/// waits while `hold` exists, and prints a result; asking for HEAD answers
/// with the file `head`, and a turn changes it if `push` exists.
const SCRIPT: &str = r#"#!/bin/bash
d="$(dirname "$0")"
cmd="$1"; shift
case "$cmd" in
  */mime)
    case "$1" in
      log) exit 0 ;;
      wait)
        for i in $(seq 1 30); do
          f=$(ls "$d/inbox" 2>/dev/null | sort | head -n 1)
          if [ -n "$f" ]; then cat "$d/inbox/$f"; rm "$d/inbox/$f"; exit 0; fi
          sleep 0.1
        done
        echo "no message within the time" >&2; exit 1 ;;
    esac ;;
  */jete)
    case " $* " in
      *" rev-parse "*) cat "$d/head"; exit 0 ;;
    esac
    n=$(ls "$d/prompts" | wc -l)
    printf '%s' "${@: -1}" > "$d/prompts/$((n + 1))"
    while [ -e "$d/hold" ]; do sleep 0.05; done
    if [ -e "$d/push" ]; then echo pushed > "$d/head"; fi
    echo '{"type":"result","is_error":false,"result":"ok","session_id":"s-1","usage":{"input_tokens":1,"output_tokens":1}}'
    exit 0 ;;
esac
echo "fake host: unexpected $cmd $*" >&2
exit 2
"#;

struct Fake {
    dir: PathBuf,
}

impl Fake {
    fn new(name: &str) -> Fake {
        let dir =
            std::env::temp_dir().join(format!("regisseur-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("inbox")).unwrap();
        std::fs::create_dir_all(dir.join("prompts")).unwrap();
        std::fs::write(dir.join("head"), "start\n").unwrap();
        let script = dir.join("sudo");
        std::fs::write(&script, SCRIPT).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fake { dir }
    }

    fn host(&self) -> Host {
        Host {
            sudo: vec![self.dir.join("sudo").to_string_lossy().into_owned()],
        }
    }

    /// Puts a message in the agent's inbox.
    fn deliver(&self, id: &str, from: &str, ty: &str, body: Value) {
        let m = json!({"id": id, "from": from, "type": ty, "body": body});
        std::fs::write(self.dir.join("inbox").join(id), format!("{m}\n")).unwrap();
    }

    fn prompt(&self, n: usize) -> Option<String> {
        std::fs::read_to_string(self.dir.join("prompts").join(n.to_string())).ok()
    }

    async fn prompt_after_wait(&self, n: usize) -> String {
        for _ in 0..200 {
            if let Some(p) = self.prompt(n) {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no prompt {n} within 10 s");
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn agent() -> Agent {
    Agent {
        vm: VM.into(),
        ticket: "t".into(),
        role: "worker".into(),
        repo: "o/r".into(),
        branch: "ticket/t".into(),
        workspace: "/home/agent/r".into(),
        harness: "claude-code".into(),
        status: Status::Active,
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
        waiting: None,
        ready: None,
        checked: None,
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

struct Running {
    reports: mpsc::UnboundedReceiver<Report>,
    stop: watch::Sender<bool>,
}

fn run(fake: &Fake, agent: Agent) -> Running {
    let (tx, reports) = mpsc::unbounded_channel();
    let (stop, stop_rx) = watch::channel(false);
    let runner = Runner {
        host: fake.host(),
        agent,
        harness: Harness::get("claude-code").unwrap(),
        budget: Budget::default(),
        author: ("worker".into(), "w@example.com".into()),
        preamble: "You're an agent.".into(),
        wait_after: vec!["question".into()],
        reports: tx,
        stop: stop_rx,
        ctl: mpsc::unbounded_channel().1,
        parked: false,
        hold: Default::default(),
    };
    tokio::spawn(runner.run());
    Running { reports, stop }
}

impl Running {
    /// The types the next turn that starts is for, as reported.
    async fn started_for(&mut self) -> Vec<String> {
        loop {
            let r = tokio::time::timeout(Duration::from_secs(10), self.reports.recv())
                .await
                .expect("no report within 10 s")
                .expect("the runner ended");
            if let Report::Progress(p) = r
                && p.in_turn
            {
                return p.turn_for;
            }
        }
    }

    /// The next turn's end, as reported.
    async fn turn(&mut self) -> (bool, Option<bool>) {
        loop {
            let r = tokio::time::timeout(Duration::from_secs(10), self.reports.recv())
                .await
                .expect("no report within 10 s")
                .expect("the runner ended");
            if let Report::Turn { outcome, moved, .. } = r {
                return (moved, outcome.map(|o| o.failed));
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_to_an_agent_mid_turn_is_its_next_prompt() {
    let fake = Fake::new("mid-turn");
    std::fs::write(fake.dir.join("hold"), "").unwrap();
    fake.deliver("01T", "system", "task", json!({"ticket": "t"}));
    let mut run = run(&fake, agent());

    // The first turn is running; the note arrives meanwhile and interrupts
    // nothing.
    let first = fake.prompt_after_wait(1).await;
    assert!(first.contains("task 01T"), "{first}");
    fake.deliver(
        "01N00000000000000000000001",
        "human",
        "note",
        json!({"text": "Use the old API."}),
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(fake.prompt(2).is_none(), "a note interrupted a turn");
    std::fs::remove_file(fake.dir.join("hold")).unwrap();
    run.turn().await;

    // After it, the note is the next prompt, as from the human, with its id.
    let second = fake.prompt_after_wait(2).await;
    assert!(
        second.contains("From human, note 01N00000000000000000000001"),
        "{second}"
    );
    assert!(
        second.contains("\"note\": \"01N00000000000000000000001\" in its body"),
        "{second}"
    );
    assert!(second.contains("Use the old API."), "{second}");
    run.stop.send(true).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_wakes_an_idle_agent_and_the_turn_says_whether_it_pushed() {
    let fake = Fake::new("wake");
    // The agent has a session already and nothing to do: it's waiting, as
    // it does in review.
    let mut a = agent();
    a.session = Some("s-1".into());
    let mut run = run(&fake, a);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(fake.prompt(1).is_none());

    fake.deliver(
        "01N1",
        "human",
        "note",
        json!({"text": "What did you change?"}),
    );
    let p = fake.prompt_after_wait(1).await;
    assert!(p.contains("note 01N1"), "{p}");
    // Nothing pushed: the turn says so, and regisseur puts the ticket back.
    assert_eq!(run.turn().await, (false, Some(false)));

    // A turn that pushes says so too, and the usual check applies.
    std::fs::write(fake.dir.join("push"), "").unwrap();
    fake.deliver(
        "01N2",
        "human",
        "note",
        json!({"text": "Fix the typo too."}),
    );
    fake.prompt_after_wait(2).await;
    assert_eq!(run.turn().await, (true, Some(false)));
    run.stop.send(true).unwrap();
}

fn schema(name: &str) -> jsonschema::Validator {
    let (_, text) = BUILTIN.iter().find(|(n, _)| *n == name).unwrap();
    jsonschema::validator_for(&serde_json::from_str(text).unwrap()).unwrap()
}

#[test]
fn the_schemas_of_a_note_and_its_reply() {
    let note = schema("note");
    assert!(note.is_valid(&json!({"text": "Hi"})));
    assert!(note.is_valid(&json!({"text": "Hi", "refs": ["https://example.com/a"]})));
    assert!(!note.is_valid(&json!({})));
    assert!(!note.is_valid(&json!({"text": ""})));
    assert!(!note.is_valid(&json!({"text": "x".repeat(16385)})));
    assert!(note.is_valid(&json!({"text": "x".repeat(16384)})));
    assert!(!note.is_valid(&json!({"text": "Hi", "refs": ["not a url"]})));

    let reply = schema("reply");
    let id = "01M8SHM1FM2ZC36NH4806FPR94";
    assert!(reply.is_valid(&json!({"text": "Done.", "note": id})));
    assert!(
        reply.is_valid(&json!({"text": "Done.", "note": id, "refs": ["https://example.com/a"]}))
    );
    // Without the note it answers, or with one that can't be a message's id.
    assert!(!reply.is_valid(&json!({"text": "Done."})));
    assert!(!reply.is_valid(&json!({"text": "Done.", "note": ""})));
    assert!(!reply.is_valid(&json!({"text": "Done.", "note": "unknown"})));
    assert!(!reply.is_valid(&json!({"text": "Done.", "note": "01m8shm1fm2zc36nh4806fpr94"})));
    assert!(!reply.is_valid(&json!({"note": id})));
}

#[test]
fn a_note_with_the_budget_spent_is_refused_with_the_reason() {
    let b = Budget {
        turns: 3,
        turn_minutes: 60,
        tokens: 1000,
    };
    assert_eq!(b.refuses_notes(2, 999), None);
    let why = b.refuses_notes(3, 10).unwrap();
    assert!(why.contains("budget of 3 turns is spent"), "{why}");
    let why = b.refuses_notes(1, 1000).unwrap();
    assert!(why.contains("budget of 1000 tokens is spent"), "{why}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposed_wakes_nobody_and_rides_with_the_next_message() {
    let fake = Fake::new("proposed");
    let mut a = agent();
    a.session = Some("s-1".into());
    let mut run = run(&fake, a);

    // The agent waits, as in review: the answer to its proposal starts no turn.
    fake.deliver(
        "01P1",
        "system",
        "proposed",
        json!({"ticket": "x", "outcome": "draft"}),
    );
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(fake.prompt(1).is_none(), "a proposed woke the agent");

    // Whatever wakes it next brings the answer along.
    fake.deliver("01N1", "human", "note", json!({"text": "Hello"}));
    let p = fake.prompt_after_wait(1).await;
    assert!(
        p.contains("proposed 01P1") && p.contains("note 01N1"),
        "{p}"
    );
    run.turn().await;
    run.stop.send(true).unwrap();
}

#[test]
fn the_schemas_of_a_proposal_and_its_answer() {
    let propose = schema("propose-ticket");
    let ok = json!({"id": "fix-it", "title": "Fix it", "text": "Why."});
    assert!(propose.is_valid(&ok));
    assert!(
        propose.is_valid(
            &json!({"id": "a", "title": "t", "text": "", "repo": "o/r", "role": "worker"})
        )
    );
    for (k, v) in [
        ("state", json!("queued")),
        ("origin", json!("worker:x")),
        ("agents", json!({})),
        ("id", json!("Bad_Id")),
        ("title", json!("")),
    ] {
        let mut b = ok.clone();
        b[k] = v;
        assert!(!propose.is_valid(&b), "{k}");
    }
    assert!(!propose.is_valid(&json!({"id": "a", "title": "t"})));

    let proposed = schema("proposed");
    assert!(proposed.is_valid(&json!({"ticket": "a", "outcome": "draft"})));
    assert!(proposed.is_valid(&json!({"ticket": "a", "outcome": "refused", "reason": "in use"})));
    assert!(!proposed.is_valid(&json!({"ticket": "a", "outcome": "ok"})));
    assert!(!proposed.is_valid(&json!({"outcome": "draft"})));
}

#[test]
fn a_proposal_is_what_an_author_writes() {
    let ticket: Value = serde_json::from_str(include_str!("../types/ticket.json")).unwrap();
    let (_, text) = BUILTIN
        .iter()
        .find(|(n, _)| *n == "propose-ticket")
        .unwrap();
    let propose: Value = serde_json::from_str(text).unwrap();
    let authored = &ticket["$defs"]["authored"];
    for k in ["required", "additionalProperties", "properties"] {
        assert_eq!(propose[k], authored[k], "{k}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_says_the_types_of_the_messages_it_started_on() {
    let fake = Fake::new("for");
    fake.deliver("01T", "system", "task", json!({"ticket": "t"}));
    let mut run = run(&fake, agent());
    assert_eq!(run.started_for().await, ["task"]);
    run.turn().await;
    fake.deliver("01N2", "human", "note", json!({"text": "n"}));
    fake.deliver("01N3", "human", "answer", json!({"text": "a"}));
    fake.deliver("01N4", "human", "note", json!({"text": "m"}));
    let got = run.started_for().await;
    assert!(got.contains(&"note".to_string()), "{got:?}");
    let mut sorted = got.clone();
    sorted.dedup();
    assert_eq!(sorted, got);
    run.stop.send(true).unwrap();
}

#[test]
fn the_schema_of_a_proposed_review() {
    let review = schema("propose-review");
    let pr = "https://github.com/o/r/pull/12";
    for verdict in ["approve", "changes", "comment"] {
        assert!(review.is_valid(&json!({"pull_request": pr, "verdict": verdict, "text": "Fine."})));
    }
    assert!(!review.is_valid(&json!({"pull_request": pr, "verdict": "merge", "text": "x"})));
    assert!(!review.is_valid(&json!({"verdict": "approve", "text": "x"})));
    assert!(!review.is_valid(&json!({"pull_request": pr, "verdict": "approve", "text": ""})));
    assert!(
        review.is_valid(
            &json!({"pull_request": pr, "verdict": "approve", "text": "x".repeat(65536)})
        )
    );
    assert!(
        !review.is_valid(
            &json!({"pull_request": pr, "verdict": "approve", "text": "x".repeat(65537)})
        )
    );
    assert!(
        !review.is_valid(
            &json!({"pull_request": pr, "verdict": "approve", "text": "x", "head": "abc"})
        )
    );
}
