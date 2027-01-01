//! Notes: from the human to a running agent, and its replies. The runner
//! runs against a fake host: a script that stands in for `sudo`, and answers
//! `mime` and `jete exec` from files.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use regisseur::harness::Harness;
use regisseur::host::Host;
use regisseur::inbox::{self, Inbox};
use regisseur::instance::{BUILTIN, Budget};
use regisseur::runner::{Control, Report, Runner};
use regisseur::state::{Agent, Status};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

const VM: &str = "aaaa0000";

/// The fake host's script. `mime wait` prints the files of `inbox/` after
/// `--after` (all without it) and leaves them; `mime ack` removes those up to
/// `--upto`; a turn (`jete exec ... claude`) writes its prompt to `prompts/N`,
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
        after=""
        while [ $# -gt 0 ]; do [ "$1" = "--after" ] && after="$2"; shift; done
        for i in $(seq 1 30); do
          out=""
          for f in $(ls "$d/inbox" 2>/dev/null | sort); do
            if [ -z "$after" ] || [[ "$f" > "$after" ]]; then out="$out$(cat "$d/inbox/$f")"$'\n'; fi
          done
          if [ -n "$out" ]; then printf '%s' "$out"; exit 0; fi
          sleep 0.1
        done
        echo "no message within the time" >&2; exit 1 ;;
      ack)
        while [ $# -gt 0 ]; do [ "$1" = "--upto" ] && upto="$2"; shift; done
        for f in $(ls "$d/inbox" 2>/dev/null | sort); do
          if [ "$f" = "$upto" ] || [[ "$f" < "$upto" ]]; then rm -f "$d/inbox/$f"; fi
        done
        exit 0 ;;
    esac ;;
  */jete)
    case " $* " in
      *" rev-parse "*) cat "$d/head"; exit 0 ;;
    esac
    n=$(ls "$d/prompts" | wc -l)
    printf '%s' "${@: -1}" > "$d/prompts/$((n + 1))"
    # The whole command line of the turn, one word a line.
    printf '%s\n' "$@" > "$d/argv/$((n + 1))"
    while [ -e "$d/hold" ]; do sleep 0.05; done
    if [ -e "$d/push" ]; then echo pushed > "$d/head"; fi
    # What OpenCode prints, recorded from the real one (1.19.6): JSON lines.
    if [ -e "$d/opencode" ]; then cat "$d/opencode"; exit "$(cat "$d/opencode-exit" 2>/dev/null || echo 0)"; fi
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
        std::fs::create_dir_all(dir.join("argv")).unwrap();
        std::fs::write(dir.join("head"), "start\n").unwrap();
        let script = dir.join("sudo");
        let aside = dir.join("sudo.new");
        std::fs::write(&aside, SCRIPT).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&aside, &script).unwrap();
        Fake { dir }
    }

    fn host(&self) -> Host {
        Host {
            name: "home".into(),
            sudo: vec![self.dir.join("sudo").to_string_lossy().into_owned()],
            instance: "test".into(),
            remote: None,
        }
    }

    /// Puts a message in the agent's inbox.
    fn deliver(&self, id: &str, from: &str, ty: &str, body: Value) {
        let m = json!({"id": id, "from": from, "type": ty, "body": body});
        std::fs::write(self.dir.join("inbox").join(id), format!("{m}")).unwrap();
    }

    /// The words of turn `n`'s command, after the runner's own prefix.
    fn argv(&self, n: usize) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("argv").join(n.to_string()))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn prompt(&self, n: usize) -> Option<String> {
        std::fs::read_to_string(self.dir.join("prompts").join(n.to_string())).ok()
    }

    async fn prompt_after_wait(&self, n: usize) -> String {
        for _ in 0..200 {
            // The file exists before its content does.
            if let Some(p) = self.prompt(n).filter(|p| !p.is_empty()) {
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

struct Running {
    reports: mpsc::UnboundedReceiver<Report>,
    stop: watch::Sender<bool>,
    ctl: mpsc::UnboundedSender<Control>,
    /// The agent as regisseur last saved it.
    saved: Arc<Mutex<Agent>>,
}

fn run(fake: &Fake, agent: Agent) -> Running {
    run_with(fake, agent, false, true)
}

/// Starts a runner; `save` is whether regisseur, here, saves what the runner
/// reports (if not, it never answers that it has).
fn run_with(fake: &Fake, agent: Agent, parked: bool, save: bool) -> Running {
    run_as(
        fake,
        agent,
        parked,
        save,
        Harness::get("claude-code").unwrap(),
        None,
    )
}

fn run_as(
    fake: &Fake,
    agent: Agent,
    parked: bool,
    save: bool,
    harness: Harness,
    model: Option<String>,
) -> Running {
    let (tx, mut raw) = mpsc::unbounded_channel();
    let (fwd, reports) = mpsc::unbounded_channel();
    let (ctl, ctl_rx) = mpsc::unbounded_channel();
    let saved = Arc::new(Mutex::new(agent.clone()));
    let keep = saved.clone();
    let (stop, stop_rx) = watch::channel(false);
    // regisseur's part: it reads the inbox, merges into its copy of the agent,
    // saves, acknowledges, and hands the runner the messages.
    {
        let (host, tx, ctl, mut stop_rx) = (fake.host(), tx.clone(), ctl.clone(), stop_rx.clone());
        let mut ag = agent.clone();
        tokio::spawn(async move {
            let mut inbox = Some(Inbox::start(
                host.clone(),
                tx.clone(),
                VM.into(),
                inbox::place(&ag),
                None,
                0,
            ));
            loop {
                let r = tokio::select! {
                    r = raw.recv() => match r {
                        Some(r) => r,
                        None => break,
                    },
                    _ = stop_rx.wait_for(|s| *s) => break,
                };
                match &r {
                    Report::Progress(p) => {
                        ag.session = p.session.clone();
                        ag.turns = p.turns;
                        ag.tokens = p.tokens;
                        ag.in_turn = p.in_turn;
                        ag.turn_messages = p.turn_messages.clone();
                        ag.failures = p.failures;
                        ag.note_turn = p.note_turn;
                        ag.turn_for = p.turn_for.clone();
                        inbox::taken(&mut ag, &p.taken);
                        if save {
                            *keep.lock().unwrap() = ag.clone();
                        }
                    }
                    Report::Inbox { result, .. } => {
                        let mut ack = None;
                        if let Ok(m) = result {
                            let last = m.last().and_then(|m| m["id"].as_str()).map(String::from);
                            let added = inbox::merge(&mut ag, m.clone());
                            if save {
                                *keep.lock().unwrap() = ag.clone();
                                ack = last;
                            }
                            let _ = ctl.send(Control::Messages(added));
                        }
                        inbox = Some(Inbox::start(
                            host.clone(),
                            tx.clone(),
                            VM.into(),
                            inbox::place(&ag),
                            ack,
                            0,
                        ));
                    }
                    _ => {}
                }
                if !matches!(r, Report::Inbox { .. }) {
                    let _ = fwd.send(r);
                }
            }
            if let Some(i) = inbox {
                i.stop();
            }
        });
    }
    let runner = Runner {
        host: fake.host(),
        vm_host: fake.host(),
        agent,
        harness,
        model,
        budget: Budget::default(),
        author: ("worker".into(), "w@example.com".into()),
        preamble: "You're an agent.".into(),
        wait_after: vec!["question".into()],
        reports: tx,
        stop: stop_rx,
        ctl: ctl_rx,
        parked,
        hold: Default::default(),
        clock: regisseur::clock::Clock::real(),
    };
    tokio::spawn(runner.run());
    Running {
        reports,
        stop,
        ctl,
        saved,
    }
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
    fake.deliver("01A", "system", "task", json!({"ticket": "t"}));
    let mut run = run(&fake, agent());

    // The first turn is running; the note arrives meanwhile and interrupts
    // nothing.
    let first = fake.prompt_after_wait(1).await;
    assert!(first.contains("task 01A"), "{first}");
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
        "01A1",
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
        p.contains("proposed 01A1") && p.contains("note 01N1"),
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
        ("followers", json!(["lead-1"])),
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
    fake.deliver("01A", "system", "task", json!({"ticket": "t"}));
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

fn inbox_files(fake: &Fake) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(fake.dir.join("inbox"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_read_but_not_saved_before_a_restart_is_in_the_next_turn() {
    let fake = Fake::new("unsaved");
    fake.deliver("01N1", "human", "note", json!({"text": "Hello"}));
    // Regisseur never saves what the runner reports, and stops it.
    let first = run_with(&fake, agent(), true, false);
    tokio::time::sleep(Duration::from_millis(600)).await;
    first.stop.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(inbox_files(&fake), ["01N1"], "it was acknowledged unsaved");
    assert!(fake.prompt(1).is_none());

    // The restart, from the state saved before: the message is read again.
    let again = run(&fake, first.saved.lock().unwrap().clone());
    let p = fake.prompt_after_wait(1).await;
    assert!(p.contains("note 01N1"), "{p}");
    again.stop.send(true).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_saved_and_acknowledged_is_not_in_a_turn_twice() {
    let fake = Fake::new("twice");
    fake.deliver("01N1", "human", "note", json!({"text": "Hello"}));
    let mut first = run(&fake, agent());
    fake.prompt_after_wait(1).await;
    first.turn().await;
    assert!(inbox_files(&fake).is_empty(), "{:?}", inbox_files(&fake));
    first.stop.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    let saved = first.saved.lock().unwrap().clone();
    let again = run(&fake, saved.clone());
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(fake.prompt(2).is_none(), "{:?}", fake.prompt(2));
    // Saved but not acknowledged (it died between): skipped by its place, and
    // removed by the next acknowledgement.
    fake.deliver("01N1", "human", "note", json!({"text": "Hello"}));
    again.stop.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut again = run(&fake, saved);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(fake.prompt(2).is_none(), "{:?}", fake.prompt(2));
    fake.deliver("01N2", "human", "note", json!({"text": "More"}));
    let p = fake.prompt_after_wait(2).await;
    assert!(p.contains("note 01N2") && !p.contains("01N1"), "{p}");
    again.turn().await;
    assert!(inbox_files(&fake).is_empty(), "{:?}", inbox_files(&fake));
    again.stop.send(true).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_dropped_at_go_then_a_message_reaches_the_next_turn() {
    let fake = Fake::new("go");
    let mut a = agent();
    a.session = Some("s-1".into());
    // Parked, with a wait running; a message wakes it, and `Go` drops the wait.
    let mut run = run_with(&fake, a, true, true);
    tokio::time::sleep(Duration::from_millis(300)).await;
    fake.deliver("01N1", "human", "note", json!({"text": "First"}));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(fake.prompt(1).is_none(), "a parked agent started a turn");
    run.ctl.send(Control::Go).unwrap();
    let p = fake.prompt_after_wait(1).await;
    assert!(p.contains("note 01N1"), "{p}");
    run.turn().await;
    // A few seconds after, the second one starts a turn.
    tokio::time::sleep(Duration::from_secs(2)).await;
    fake.deliver("01N2", "human", "note", json!({"text": "Second"}));
    let p = fake.prompt_after_wait(2).await;
    assert!(p.contains("note 01N2") && !p.contains("01N1"), "{p}");
    run.stop.send(true).unwrap();
}

/// What `opencode run --format json` printed for a turn with a tool call (two
/// model calls, so two step_finish events), as recorded, trimmed.
const OPENCODE_TURN: &str = r#"{"type":"step_start","timestamp":1,"sessionID":"ses_abc","part":{"type":"step-start"}}
{"type":"tool_use","timestamp":2,"sessionID":"ses_abc","part":{"type":"tool","tool":"bash","state":{"status":"completed","output":"hi\n"}}}
{"type":"step_finish","timestamp":3,"sessionID":"ses_abc","part":{"reason":"tool-calls","type":"step-finish","tokens":{"total":120,"input":100,"output":20,"reasoning":0,"cache":{"write":0,"read":0}},"cost":0}}
{"type":"step_start","timestamp":4,"sessionID":"ses_abc","part":{"type":"step-start"}}
{"type":"text","timestamp":5,"sessionID":"ses_abc","part":{"type":"text","text":"All done."}}
{"type":"step_finish","timestamp":6,"sessionID":"ses_abc","part":{"reason":"stop","type":"step-finish","tokens":{"total":150,"input":130,"output":20,"reasoning":0,"cache":{"write":3,"read":50}},"cost":0}}
"#;

fn opencode_agent() -> Agent {
    Agent {
        harness: "opencode".into(),
        ..agent()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_opencode_turn_starts_with_the_model_and_its_session_is_read_and_resumed() {
    let fake = Fake::new("opencode");
    std::fs::write(fake.dir.join("opencode"), OPENCODE_TURN).unwrap();
    fake.deliver("01A", "system", "task", json!({"ticket": "t"}));
    let mut run = run_as(
        &fake,
        opencode_agent(),
        false,
        true,
        Harness::get("opencode").unwrap(),
        Some("qwen4-35b-a3b".into()),
    );

    // The first turn: a new session, on the role's model.
    fake.prompt_after_wait(1).await;
    assert_eq!(run.turn().await.1, Some(false));
    let words = fake.argv(1);
    let i = words.iter().position(|w| w == "opencode").unwrap();
    assert_eq!(
        &words[i..i + 6],
        [
            "opencode",
            "run",
            "--format",
            "json",
            "-m",
            "local/qwen4-35b-a3b"
        ]
    );
    assert!(!words.contains(&"-s".to_string()), "{words:?}");

    // Its session and tokens (input, output and cache writes of both steps;
    // cache reads aren't counted) are in the agent as saved.
    let mut saved = None;
    for _ in 0..100 {
        let a = run.saved.lock().unwrap().clone();
        if a.session.is_some() && a.tokens > 0 {
            saved = Some(a);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let saved = saved.expect("the session and tokens were never saved");
    assert_eq!(saved.session.as_deref(), Some("ses_abc"));
    assert_eq!(saved.tokens, 100 + 20 + 130 + 20 + 3);

    // The next turn resumes it.
    fake.deliver("01N1", "human", "note", json!({"text": "More."}));
    fake.prompt_after_wait(2).await;
    run.turn().await;
    let words = fake.argv(2);
    let s = words.iter().position(|w| w == "-s").unwrap();
    assert_eq!(words[s + 1], "ses_abc");
    assert!(words.contains(&"local/qwen4-35b-a3b".to_string()));
    run.stop.send(true).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_opencode_error_event_fails_the_turn() {
    let fake = Fake::new("opencode-error");
    std::fs::write(
        fake.dir.join("opencode"),
        r#"{"type":"error","timestamp":1,"sessionID":"ses_abc","error":{"name":"APIError","data":{"message":"Cannot connect to API","isRetryable":true}}}
"#,
    )
    .unwrap();
    std::fs::write(fake.dir.join("opencode-exit"), "1").unwrap();
    fake.deliver("01A", "system", "task", json!({"ticket": "t"}));
    let mut run = run_as(
        &fake,
        opencode_agent(),
        false,
        true,
        Harness::get("opencode").unwrap(),
        Some("m".into()),
    );
    fake.prompt_after_wait(1).await;
    assert_eq!(run.turn().await.1, Some(true));
    run.stop.send(true).unwrap();
}
