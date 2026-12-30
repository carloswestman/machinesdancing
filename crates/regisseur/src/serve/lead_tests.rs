//! The lead, end to end: a `role: lead` ticket through the real
//! `Regisseur`, against a fake host (a script standing in for `sudo`, that
//! answers barre-vm, jete, mime and the credentials scripts from files) and
//! a work repo on disk, in place of GitHub's.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::*;

const SCRIPT: &str = r#"#!/bin/bash
d="$(dirname "$0")"
cmd="$1"; shift
full() { [ -e "$d/max_vms" ] && [ "$(cat "$d/vms" 2>/dev/null | grep -c .)" -ge "$(cat "$d/max_vms")" ]; }
refuse() { echo "jete: the host runs its $(cat "$d/max_vms") VMs (max_vms)" >&2; exit 75; }
next() { n=$(cat "$d/counter" 2>/dev/null || echo 0); n=$((n + 1)); echo $n > "$d/counter"; echo $n; }
case "$cmd" in
  */barre-vm)
    case "$1" in
      run) echo run >> "$d/run-attempts"; if full; then refuse; fi
           id=$(printf 'aaaa%04d' "$(next)"); echo "$id" >> "$d/vms"; echo "$id"; exit 0 ;;
      rm) grep -v "^$2" "$d/vms" > "$d/vms.new"; mv "$d/vms.new" "$d/vms"
          grep -v "^$2" "$d/stopped" > "$d/stopped.new" 2>/dev/null; mv "$d/stopped.new" "$d/stopped" 2>/dev/null
          echo "$2" >> "$d/rm.log"; exit 0 ;;
      stop)
        echo "$2" >> "$d/stop.log"
        if [ -e "$d/fail-stop" ]; then echo "barre-vm: stop failed" >&2; exit 1; fi
        grep -v "^$2" "$d/vms" > "$d/vms.new"; mv "$d/vms.new" "$d/vms"; echo "$2" >> "$d/stopped"; exit 0 ;;
      start)
        if full; then refuse; fi
        echo "$*" >> "$d/start.log"
        if [ -e "$d/fail-start" ]; then echo "barre-vm: start failed" >&2; exit 1; fi
        grep -v "^$2" "$d/stopped" > "$d/stopped.new"; mv "$d/stopped.new" "$d/stopped"; echo "$2" >> "$d/vms"; echo "$2"; exit 0 ;;
    esac ;;
  */github-token) echo "$*" >> "$d/token.log"; echo tok; exit 0 ;;
  */agent-credentials) echo "$*" >> "$d/creds.log"; exit 0 ;;
  */mime)
    case "$1" in
      log)
        # What the test wrote in log.jsonl, as mime prints its record.
        [ -e "$d/log.jsonl" ] || exit 0
        shift; from=""; last=""
        while [ $# -gt 0 ]; do
          case "$1" in
            --from) from="$2"; shift 2 ;;
            -n) last="$2"; shift 2 ;;
            *) shift ;;
          esac
        done
        if [ -n "$from" ]; then out=$(grep "\"from\":\"[a-z]*:$from\"" "$d/log.jsonl"); else out=$(cat "$d/log.jsonl"); fi
        if [ -n "$last" ]; then out=$(printf '%s\n' "$out" | tail -n "$last"); fi
        [ -n "$out" ] && printf '%s\n' "$out"
        exit 0 ;;
      ack) echo "$*" >> "$d/ack.log"; exit 0 ;;
      attach) echo "$*" >> "$d/attach.log"; echo "$4" >> "$d/attached"; cat > "$d/attach/$(next)"; exit 0 ;;
      ls) echo "VM  ROLE"; sed 's/$/  worker/' "$d/attached" 2>/dev/null; exit 0 ;;
      send)
        shift 5; ty="$1"; shift; to=""; refs=""
        while [ $# -gt 0 ]; do
          case "$1" in
            --to) to="$2"; shift 2 ;;
            --ref) refs="$refs $2"; shift 2 ;;
            *) shift ;;
          esac
        done
        body=$(cat | tr -d '\n')
        echo "$ty|$to|${refs# }|$body" >> "$d/sent.log"
        id=$(printf '01M%023d' "$(next)")
        if [ "$ty" = task ] || { [ "$ty" = progress ] && [ -e "$d/deliver" ]; }; then
          mkdir -p "$d/inbox/$to"
          printf '{"id":"%s","from":"system","type":"%s","body":%s}\n' "$id" "$ty" "$body" > "$d/inbox/$to/$id"
        fi
        echo "$id"; exit 0 ;;
      wait)
        for i in $(seq 1 30); do
          for box in "$d/inbox/$5" "$d/inbox"; do
            f=$(ls -p "$box" 2>/dev/null | grep -v / | sort | head -n 1)
            if [ -n "$f" ]; then cat "$box/$f"; rm "$box/$f"; exit 0; fi
          done
          sleep 0.1
        done
        echo "no message within the time" >&2; exit 1 ;;
    esac ;;
  */jete)
    case "$1" in
      ls)
        if [ -e "$d/down" ]; then echo "ssh: connect failed" >&2; exit 255; fi
        if [ -e "$d/hang" ]; then exec sleep 60; fi
        out=""
        for v in $(cat "$d/vms" 2>/dev/null); do out="$out{\"id\":\"$v\",\"state\":\"running\"},"; done
        for v in $(cat "$d/stopped" 2>/dev/null); do out="$out{\"id\":\"$v\",\"state\":\"stopped\"},"; done
        if [ -e "$d/ls-max" ]; then
          echo "{\"max_vms\":$(cat "$d/ls-max"),\"running\":$(cat "$d/vms" 2>/dev/null | grep -c .),\"vms\":[${out%,}]}"
        else echo "[${out%,}]"; fi
        exit 0 ;;
    esac
    # Not the last argument: a turn's prompt, which may say anything.
    case " ${*:1:$#-1} " in
      # The skills: a tar on standard input, to the directory after "skills".
      # Ending the old turn before a redo.
      *"kill -TERM"*) echo "$2" >> "$d/end-turn.log"; if [ -e "$d/end-fails" ]; then echo "turn is still there" >&2; exit 1; fi; exit 0 ;;
      *" skills "*) echo "$*" >> "$d/skills.log"; mkdir -p "$d/skills/$2"; tar -x -C "$d/skills/$2"; exit $? ;;
      *" prepare "*) echo "$*" >> "$d/prepare.log"; exit 0 ;;
      # Bringing a branch up to main (lifecycle::UPDATE); its script says rev-parse too.
      *" update "*)
        echo "$2" >> "$d/update.log"
        if [ -e "$d/conflict" ]; then echo a.txt; exit 3; fi
        echo merged; exit 0 ;;
      *" rev-parse "*) exit 1 ;;
    esac
    n=$(ls "$d/prompts" | wc -l)
    printf '%s' "${@: -1}" > "$d/prompts/$((n + 1))"
    printf '%s' "${*:1:$#-1}" > "$d/argv-$((n + 1))"
    while [ -e "$d/hold" ]; do sleep 0.05; done
    echo '{"type":"result","is_error":false,"result":"ok","session_id":"s-1","usage":{"input_tokens":1,"output_tokens":1}}'
    exit 0 ;;
esac
echo "fake host: unexpected $cmd $*" >&2
exit 2
"#;

fn sh(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const INSTANCE: &str = r#"
name = "example"

[roles.worker]
github_app = "example-worker"
skills = ["alpha"]
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]

[roles.lead]
harness = "claude-code"
delivers = "messages"
github_app = "example-lead"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]
drafts = 2

[roles.lead.budget]
turns = TURNS

[[repos]]
url = "https://github.com/o/r"
roles = ["worker", "lead"]

[[repos]]
url = "https://github.com/o/s"
roles = ["lead"]

[regisseur]
work = "https://github.com/o/work"
github_app = "example-regisseur"
max_agents = MAX
RULE
[mime.types]

[[mime.channels]]
from = "worker"
to = "human"
types = ["question"]

[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready", "review"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review"]

[[mime.channels]]
from = "human"
to = "lead"
types = ["answer", "note"]

[[mime.channels]]
from = "lead"
to = "human"
types = ["question", "reply", "progress", "propose-review"]

[[mime.channels]]
from = "lead"
to = "system"
types = ["propose-ticket"]

[[mime.channels]]
from = "system"
to = "lead"
types = ["task", "proposed", "progress"]
"#;

const RULE: &str = "\n[[regisseur.rules]]\non = \"ticket.state\"\ndo = \"notify-proposer\"\n";

fn instance(
    dir: &Path,
    turns: u32,
    rule: bool,
    extra: &str,
    max: usize,
) -> Result<Instance, String> {
    std::fs::create_dir_all(dir.join("mime")).unwrap();
    std::fs::write(dir.join("mime/q.json"), r#"{"type": "object"}"#).unwrap();
    for s in ["alpha", "beta"] {
        std::fs::create_dir_all(dir.join("skills").join(s).join("refs")).unwrap();
        std::fs::write(
            dir.join("skills").join(s).join("SKILL.md"),
            format!("---\nname: {s}\ndescription: the {s} skill\n---\nDo {s}.\n"),
        )
        .unwrap();
        std::fs::write(
            dir.join("skills").join(s).join("refs/more.txt"),
            format!("more {s}"),
        )
        .unwrap();
    }
    let text = INSTANCE
        .replace("TURNS", &turns.to_string())
        .replace("MAX", &max.to_string())
        .replace("RULE", if rule { RULE } else { "" })
        + extra;
    std::fs::write(dir.join("instance.toml"), text).unwrap();
    Instance::load(dir)
}

struct Lab {
    dir: PathBuf,
    r: Regisseur,
    reports: mpsc::UnboundedReceiver<Report>,
}

impl Lab {
    async fn new(name: &str, turns: u32, rule: bool) -> Lab {
        Lab::with(name, turns, rule, "", 3).await
    }

    /// `extra` is more of the instance's TOML (a parking policy); `max` its slots.
    async fn with(name: &str, turns: u32, rule: bool, extra: &str, max: usize) -> Lab {
        let dir =
            std::env::temp_dir().join(format!("regisseur-lead-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["inbox", "prompts", "attach"] {
            std::fs::create_dir_all(dir.join("fake").join(d)).unwrap();
        }
        let script = dir.join("fake/sudo");
        let aside = dir.join("fake/sudo.new");
        std::fs::write(&aside, SCRIPT).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&aside, &script).unwrap();
        let host = Host {
            name: "home".into(),
            sudo: vec![script.to_string_lossy().into_owned()],
            instance: "test".into(),
            remote: None,
        };

        // The work repo: a bare one, which `https://github.com/o/work` is
        // rewritten to, with a first commit.
        let bare = dir.join("remote.git");
        let seed = dir.join("seed");
        std::fs::create_dir_all(&seed).unwrap();
        sh(
            &dir,
            &["init", "--quiet", "--bare", "-b", "main", "remote.git"],
        );
        sh(&seed, &["init", "--quiet", "-b", "main"]);
        std::fs::create_dir_all(seed.join("tickets")).unwrap();
        std::fs::write(seed.join("tickets/.keep"), "").unwrap();
        sh(&seed, &["add", "."]);
        sh(&seed, &["commit", "--quiet", "-m", "first"]);
        sh(&seed, &["push", "--quiet", bare.to_str().unwrap(), "main"]);
        let mut work = Checkout::new("https://github.com/o/work", &dir.join("work"));
        work.config = vec![(
            format!("url.{}.insteadOf", bare.display()),
            "https://github.com/o/work".into(),
        )];

        let (tx, _rx) = mpsc::unbounded_channel::<Event>();
        let (reports_tx, reports) = mpsc::unbounded_channel::<Report>();
        let (events, _) = broadcast::channel(256);
        let inst_dir = dir.join("instance");
        let inst = instance(&inst_dir, turns, rule, extra, max).unwrap();
        let clock = Clock::fake();
        let mut r = Regisseur {
            gh: GitHub::fake("app", host.clone()),
            store: Store::new(&dir.join("state")).unwrap(),
            instance_repo: Checkout::new("https://github.com/o/i", &dir.join("instance-clone")),
            work: Some(work),
            warned: Default::default(),
            described: Some(inst.describe(
                "https://github.com/o/i",
                Some("abcdef0123"),
                "2026-01-01T00:00:00Z",
            )),
            instance: Some(inst),
            tickets: BTreeMap::new(),
            known: BTreeMap::new(),
            agents: BTreeMap::new(),
            runners: HashMap::new(),
            inboxes: HashMap::new(),
            pulls: HashMap::new(),
            lag: HashMap::new(),
            wake: tx,
            reviews: HashMap::new(),
            heads: HashMap::new(),
            hosts: vec![Pooled::new(host.clone())],
            ctls: HashMap::new(),
            wakes: Vec::new(),
            asking: HashMap::new(),
            wake_tries: HashMap::new(),
            wake_failing: HashMap::new(),
            host_waiting: Default::default(),
            remove_waiting: Default::default(),
            woken_for: HashMap::new(),
            said: Default::default(),
            busy: HashMap::new(),
            skipped: HashMap::new(),
            vm_dir: dir.clone(),
            min_free: 0,
            clock: clock.clone(),
            refreshed: HashMap::new(),
            bots: HashMap::new(),
            // Nothing to poll: GitHub isn't there.
            polled: Some(clock.instant()),
            passes: 0,
            look_now: Vec::new(),
            dirty: false,
            notices: Default::default(),
            found_down: Default::default(),
            reports: reports_tx,
            events,
            record: Arc::new(Record::open(&dir.join("events"), clock.clone()).unwrap()),
            state_dir: dir.clone(),
        };
        for app in ["app", "example-lead", "example-worker"] {
            r.bots.insert(app.into(), 1);
        }
        Lab { dir, r, reports }
    }

    fn fake(&self, file: &str) -> String {
        std::fs::read_to_string(self.dir.join("fake").join(file)).unwrap_or_default()
    }

    /// What system sent, of a type: `(to, refs, body)`.
    fn sent(&self, ty: &str) -> Vec<(String, Vec<String>, Value)> {
        self.fake("sent.log")
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(4, '|');
                let (t, to, refs, body) = (p.next()?, p.next()?, p.next()?, p.next()?);
                (t == ty).then(|| {
                    (
                        to.to_string(),
                        refs.split_whitespace().map(String::from).collect(),
                        serde_json::from_str(body).unwrap(),
                    )
                })
            })
            .collect()
    }

    async fn write(&mut self, id: &str, role: &str, state: &str) {
        let a = self
            .r
            .ask(
                &json!({"op": "write", "via": "viewer", "id": id, "title": id,
                "text": "Do it.", "role": role, "state": state}),
            )
            .await;
        assert_eq!(a["ok"], true, "{a}");
    }

    async fn ask(&mut self, req: Value) -> Value {
        self.r.ask(&req).await
    }

    fn state(&self, id: &str) -> State {
        self.r.tickets[id].as_ref().unwrap().state
    }

    /// The ticket's file, as committed.
    fn file(&self, id: &str) -> String {
        std::fs::read_to_string(self.dir.join("work/tickets").join(format!("{id}.md"))).unwrap()
    }

    /// Passes until the lead's agent is there; its VM.
    async fn lead(&mut self, id: &str) -> String {
        self.write(id, "lead", "queued").await;
        self.r.pass().await;
        self.r.pass().await;
        let a = self
            .r
            .agents
            .values()
            .find(|a| a.ticket == id)
            .expect("an agent");
        a.vm.clone()
    }

    /// Hands regisseur what the runner reports, up to the end of a turn
    /// (or the budget's block).
    async fn until_turn(&mut self) {
        loop {
            let rep = tokio::time::timeout(Duration::from_secs(10), self.reports.recv())
                .await
                .expect("no report within 10 s")
                .expect("the runner ended");
            let end = matches!(rep, Report::Turn { .. } | Report::Blocked { .. });
            self.r.report(rep).await;
            if end {
                return;
            }
        }
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn propose(from: &str, id: &str, role: &str) -> Value {
    json!({"id": "01M00000000000000000000099", "from": from, "type": "propose-ticket",
        "body": {"id": id, "title": id, "text": "Do it.", "role": role}})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_ticket_is_written_queued_and_started_with_read_only_clones_and_no_branch() {
    let mut lab = Lab::new("start", 60, false).await;
    let vm = lab.lead("lead-1").await;

    // Written and queued: its file says so, with the role.
    let file = lab.file("lead-1");
    assert!(file.contains("role: \"lead\""), "{file}");
    assert_eq!(lab.state("lead-1"), State::InFlight);
    // In flight with its VM, and no branch.
    assert!(
        file.contains(&format!("agents: {{lead: {{vm: \"{vm}\"}}}}")),
        "{file}"
    );
    assert!(!file.contains("branch"), "{file}");
    assert!(!file.contains("pull_request"), "{file}");
    let a = &lab.r.agents[&vm];
    assert_eq!(a.role, "lead");
    assert!(a.branch.is_empty() && a.delivers_messages());
    assert_eq!(a.workspace, "/home/agent/repos");

    // Read-only clones of the repos its role lists, nothing else, by the
    // default branch: no checkout of a branch.
    let prepared = lab.fake("prepare.log");
    assert!(prepared.contains("prepare o/r o/s"), "{prepared}");
    assert!(!prepared.contains("checkout"), "{prepared}");
    // A token narrowed to those repos and the work repo, read only.
    let creds = lab.fake("creds.log");
    assert!(
        creds.contains(&format!(
            "{vm} --instance test --claude --read --github example-lead o/r o/s o/work"
        )),
        "{creds}"
    );
    // Its task: the repos, and no branch.
    let task = &lab.sent("task")[0];
    assert_eq!(task.0, vm);
    assert_eq!(task.2["repos"], json!(["o/r", "o/s"]));
    assert!(task.2.get("branch").is_none(), "{}", task.2);
    // It's valid against the task schema, as is a worker's.
    let schema: Value = serde_json::from_str(
        crate::instance::BUILTIN
            .iter()
            .find(|(n, _)| *n == "task")
            .unwrap()
            .1,
    )
    .unwrap();
    let v = jsonschema::validator_for(&schema).unwrap();
    assert!(v.is_valid(&task.2), "{}", task.2);
    // The runner starts a turn on it, with the lead's own preamble.
    lab.until_turn().await;
    let prompt = std::fs::read_to_string(lab.dir.join("fake/prompts/1")).unwrap();
    assert!(prompt.contains("in the lead role"), "{prompt}");
    assert!(prompt.contains("no branch and no pull request"), "{prompt}");
    assert!(prompt.contains("Read-only clones"), "{prompt}");
    assert!(prompt.contains("`propose-review`"), "{prompt}");
    assert!(
        prompt.contains("/home/agent/repos/o/r, /home/agent/repos/o/s"),
        "{prompt}"
    );
    assert!(prompt.contains("`propose-ticket`"), "{prompt}");
    assert!(!prompt.contains("ready-for-review to system"), "{prompt}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_without_ready_for_review_isnt_nudged_and_the_ticket_stays_in_flight() {
    let mut lab = Lab::new("nudge", 60, false).await;
    let vm = lab.lead("lead-1").await;
    // Two turns end without a question or a ready-for-review: a worker is
    // blocked after the second nudge.
    lab.until_turn().await;
    lab.r.pass().await;
    std::fs::write(
        lab.dir.join("fake/inbox/01N00000000000000000000001"),
        format!(
            "{}\n",
            json!({"id": "01N00000000000000000000001", "from": "human", "type": "note", "body": {"text": "hi"}})
        ),
    )
    .unwrap();
    lab.until_turn().await;
    lab.r.pass().await;
    lab.r.pass().await;
    assert!(lab.sent("not-ready").is_empty(), "{}", lab.fake("sent.log"));
    let a = &lab.r.agents[&vm];
    assert_eq!(
        (a.turns, a.nudges, a.status.clone()),
        (2, 0, Status::Active)
    );
    assert_eq!(lab.state("lead-1"), State::InFlight);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_lead_ticket_waits_while_one_runs_and_ls_says_why() {
    let mut lab = Lab::new("one", 60, false).await;
    let _vm = lab.lead("lead-1").await;
    lab.write("lead-2", "lead", "queued").await;
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.r.agents.len(), 1);
    assert_eq!(lab.state("lead-2"), State::Queued);
    let ls = lab.ask(json!({"op": "ls"})).await;
    // The instance's work repo, which the web app matches a ticket's file URL by.
    assert_eq!(ls["work"], "https://github.com/o/work");
    assert_eq!(
        lab.ask(json!({"op": "show", "ticket": "lead-2"})).await["work"],
        "https://github.com/o/work"
    );
    // The instance op answers from what was loaded, credentials by name.
    let i = lab.ask(json!({"op": "instance"})).await;
    assert_eq!(i["commit"]["short"], "abcdef0", "{i}");
    assert_eq!(i["roles"]["lead"]["delivers"], "messages", "{i}");
    assert_eq!(
        i["roles"]["lead"]["allow"][0]["credential"], "claude",
        "{i}"
    );
    assert!(
        !i.to_string().contains(&lab.dir.display().to_string()),
        "{i}"
    );
    let two = ls["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "lead-2")
        .unwrap();
    assert_eq!(
        two["waiting"],
        "waits for lead-1: one lead ticket runs at a time"
    );
    // The first one's not waiting.
    let one = ls["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "lead-1")
        .unwrap();
    assert!(one.get("waiting").is_none());
    // The role's choices say it delivers messages.
    let lead = ls["choices"]["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == "lead")
        .unwrap();
    assert_eq!(lead["delivers"], "messages");

    // When the first is stopped, the second starts.
    let a = lab
        .ask(json!({"op": "stop", "ticket": "lead-1", "via": "viewer"}))
        .await;
    assert_eq!(a["ok"], true, "{a}");
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("lead-1"), State::Cancelled);
    assert_eq!(lab.state("lead-2"), State::InFlight);
    assert_eq!(lab.r.agents.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_cancels_a_lead_and_ends_its_vm() {
    let mut lab = Lab::new("stop", 60, false).await;
    let vm = lab.lead("lead-1").await;
    assert!(lab.r.runners.contains_key(&vm));
    let a = lab
        .ask(json!({"op": "stop", "ticket": "lead-1", "via": "viewer"}))
        .await;
    assert_eq!(a["ok"], true, "{a}");
    assert_eq!(lab.state("lead-1"), State::Cancelled);
    lab.r.pass().await;
    assert!(lab.r.agents.is_empty());
    assert!(!lab.r.runners.contains_key(&vm));
    assert!(lab.fake("rm.log").contains(&vm), "its VM was removed");
    assert!(lab.fake("vms").trim().is_empty());
    assert!(lab.file("lead-1").contains("state: cancelled"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leads_proposal_is_a_draft_with_its_origin_under_its_cap() {
    let mut lab = Lab::new("propose", 60, false).await;
    let vm = lab.lead("lead-1").await;
    let from = format!("lead:{vm}");
    for id in ["p-1", "p-2"] {
        lab.r.propose(&propose(&from, id, "worker")).await;
    }
    let file = lab.file("p-1");
    assert!(file.contains("state: draft"), "{file}");
    assert!(file.contains(&format!("origin: \"lead:{vm}\"")), "{file}");
    assert_eq!(lab.state("p-1"), State::Draft);
    assert_eq!(
        lab.r.tickets["p-1"].as_ref().unwrap().origin.as_deref(),
        Some(from.as_str())
    );
    // The lead's cap is 2: the third is refused, and told why.
    lab.r.propose(&propose(&from, "p-3", "worker")).await;
    assert!(!lab.dir.join("work/tickets/p-3.md").exists());
    let told = lab.sent("proposed");
    assert_eq!(told.len(), 3);
    assert_eq!(told[0].2["outcome"], "draft");
    assert_eq!(told[2].2["outcome"], "refused");
    assert!(
        told[2].2["reason"]
            .as_str()
            .unwrap()
            .contains("2 open drafts"),
        "{}",
        told[2].2
    );
    assert!(told.iter().all(|t| t.0 == vm));
    // It may not propose another lead ticket: starting a lead is the human's.
    lab.ask(json!({"op": "discard", "via": "viewer", "ticket": "p-2"}))
        .await;
    lab.r.propose(&propose(&from, "p-4", "lead")).await;
    let last = lab.sent("proposed").pop().unwrap();
    assert_eq!(last.2["outcome"], "refused");
    assert!(
        last.2["reason"]
            .as_str()
            .unwrap()
            .contains("only the human starts it"),
        "{}",
        last.2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn notify_proposer_tells_a_running_proposer_what_became_of_its_ticket() {
    let mut lab = Lab::new("notify", 60, true).await;
    let vm = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(vm.clone());
    let from = format!("lead:{vm}");
    lab.r.propose(&propose(&from, "p-1", "worker")).await;
    // A draft written is not news: `proposed` said it.
    lab.r.notify().await;
    assert!(lab.sent("progress").is_empty());

    // The human queues it.
    let a = lab
        .ask(json!({"op": "queue", "via": "viewer", "ticket": "p-1"}))
        .await;
    assert_eq!(a["ok"], true, "{a}");
    lab.r.notify().await;
    // Then it reaches review.
    let t = lab.r.tickets["p-1"].as_ref().unwrap().clone();
    let pr = "https://github.com/o/r/pull/109";
    lab.r
        .set(&t, State::Review, Some(pr.into()), None, "ready for review")
        .await
        .unwrap();
    lab.r.notify().await;

    let url = "https://github.com/o/work/blob/HEAD/tickets/p-1.md";
    let told = lab.sent("progress");
    assert_eq!(told.len(), 2, "{}", lab.fake("sent.log"));
    assert_eq!(told[0].0, vm);
    assert_eq!(told[0].2["text"], "p-1 is queued");
    assert_eq!(told[0].1, vec![url.to_string()]);
    assert_eq!(told[1].2["text"], "p-1 is in review: pull request #109");
    assert_eq!(told[1].1, vec![url.to_string(), pr.to_string()]);

    // A ticket without an origin sends none.
    lab.write("h-1", "worker", "draft").await;
    lab.ask(json!({"op": "queue", "via": "viewer", "ticket": "h-1"}))
        .await;
    lab.r.notify().await;
    assert_eq!(lab.sent("progress").len(), 2);

    // A draft discarded is told, with no file to point at.
    lab.r.propose(&propose(&from, "p-2", "worker")).await;
    lab.ask(json!({"op": "discard", "via": "viewer", "ticket": "p-2"}))
        .await;
    lab.r.notify().await;
    let told = lab.sent("progress");
    assert_eq!(told.len(), 3);
    assert!(
        told[2].2["text"]
            .as_str()
            .unwrap()
            .starts_with("p-2 is discarded"),
        "{}",
        told[2].2
    );
    assert!(told[2].1.is_empty());

    // Neither does one whose proposer has ended.
    lab.r.propose(&propose(&from, "p-3", "worker")).await;
    lab.r.remove(&vm).await;
    lab.ask(json!({"op": "queue", "via": "viewer", "ticket": "p-3"}))
        .await;
    lab.r.notify().await;
    assert_eq!(lab.sent("progress").len(), 3);
}

const COPY: &str = r#"
[[regisseur.rules]]
on = "worker.message"
do = "copy-to-lead"
types = ["question", "progress"]

[[mime.channels]]
from = "worker"
to = "human"
types = ["progress", "reply"]
"#;

fn from_human(worker: &str, id: &str, ty: &str, text: &str) -> Value {
    json!({"id": id, "from": format!("worker:{worker}"), "to": "human", "type": ty,
        "body": {"text": text}, "outcome": "accepted"})
}

fn turn_of(vm: &str, to_human: Vec<Value>) -> Report {
    Report::Turn {
        vm: vm.into(),
        outcome: None,
        asked: None,
        ready: None,
        to_human: to_human.into(),
        seconds: 1,
        moved: true,
    }
}

/// A lead running, and a worker on `w-1` (in review, with a pull request).
async fn lead_and_worker(lab: &mut Lab) -> (String, String) {
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead.clone());
    lab.write("w-1", "worker", "queued").await;
    lab.r.pass().await;
    lab.r.pass().await;
    let worker = lab
        .r
        .agents
        .values()
        .find(|a| a.ticket == "w-1")
        .expect("the worker's agent")
        .vm
        .clone();
    let t = lab.r.tickets["w-1"].as_ref().unwrap().clone();
    let pr = "https://github.com/o/r/pull/7";
    lab.r
        .set(&t, State::Review, Some(pr.into()), None, "ready")
        .await
        .unwrap();
    (lead, worker)
}

#[tokio::test(flavor = "multi_thread")]
async fn copy_to_lead_sends_a_workers_message_to_the_running_lead() {
    let mut lab = Lab::with("copy", 60, false, COPY, 3).await;
    let (lead, worker) = lead_and_worker(&mut lab).await;
    let q = from_human(
        &worker,
        "01Q00000000000000000000001",
        "question",
        "Which flag?",
    );
    lab.r.report(turn_of(&worker, vec![q])).await;
    let told = lab.sent("progress");
    assert_eq!(told.len(), 1, "{}", lab.fake("sent.log"));
    assert_eq!(told[0].0, lead);
    assert_eq!(
        told[0].1,
        vec![
            "01Q00000000000000000000001".to_string(),
            "https://github.com/o/work/blob/HEAD/tickets/w-1.md".into(),
            "https://github.com/o/r/pull/7".into(),
        ]
    );
    let text = told[0].2["text"].as_str().unwrap();
    assert!(
        text.contains("w-1")
            && text.contains(&worker)
            && text.contains("question")
            && text.contains("Which flag?"),
        "{text}"
    );

    // A type the rule doesn't name isn't copied.
    let n = from_human(&worker, "01Q00000000000000000000002", "reply", "fyi");
    lab.r.report(turn_of(&worker, vec![n])).await;
    assert_eq!(lab.sent("progress").len(), 1);
    // Nor is the lead's own message.
    let own = from_human(&lead, "01Q00000000000000000000003", "progress", "mine");
    let own = json!({"id": own["id"], "from": format!("lead:{lead}"), "to": "human", "type": "progress", "body": {"text": "mine"}});
    lab.r.report(turn_of(&lead, vec![own])).await;
    assert_eq!(lab.sent("progress").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn copy_to_lead_with_no_lead_running_sends_nothing_and_fails_nothing() {
    let mut lab = Lab::with("copy-none", 60, false, COPY, 3).await;
    let (lead, worker) = lead_and_worker(&mut lab).await;
    let mut events = lab.r.events.subscribe();
    lab.r.remove(&lead).await;
    let q = from_human(
        &worker,
        "01Q00000000000000000000001",
        "question",
        "Which flag?",
    );
    lab.r.report(turn_of(&worker, vec![q.clone()])).await;
    assert!(lab.sent("progress").is_empty());
    // A lead that is blocked gets none either.
    let lead2 = lab.lead("lead-2").await;
    lab.r.hosts[0].vms.running.insert(lead2.clone());
    lab.r.block(&lead2, "turn-failed", "x".into());
    lab.r.report(turn_of(&worker, vec![q])).await;
    assert!(lab.sent("progress").is_empty());
    while let Ok(e) = events.try_recv() {
        assert_ne!(e["event"], "error", "{e}");
        assert_ne!(e["event"], "lead.copied", "{e}");
    }
}

/// One line of mime's record.
fn record(id: &str, from: &str, to: &str, ty: &str, outcome: &str, text: &str) -> String {
    format!(
        "{}\n",
        json!({"id": id, "from": from, "to": to, "type": ty, "outcome": outcome, "body": {"text": text}})
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_turn_copies_what_mimes_record_says_it_sent_the_human() {
    use std::io::Write;
    let mut lab = Lab::with("copy-record", 60, false, COPY, 3).await;
    std::fs::write(lab.dir.join("fake/deliver"), "").unwrap();
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    let (_lead, worker) = lead_and_worker(&mut lab).await;
    let w = format!("worker:{worker}");
    // Before the turn starts: an old question, and the record's last line
    // (the mark the runner takes at the turn's start).
    let log = lab.dir.join("fake/log.jsonl");
    std::fs::write(
        &log,
        record(
            "01L00000000000000000000010",
            &w,
            "human",
            "question",
            "accepted",
            "old",
        ) + &record(
            "01L00000000000000000000050",
            "system",
            &w,
            "task",
            "accepted",
            "t",
        ),
    )
    .unwrap();
    // Pump until the worker's turn is running (held).
    for _ in 0..100 {
        let n = std::fs::read_dir(lab.dir.join("fake/prompts"))
            .unwrap()
            .count();
        if n >= 2 {
            break;
        }
        if let Ok(Some(rep)) =
            tokio::time::timeout(Duration::from_millis(100), lab.reports.recv()).await
        {
            lab.r.report(rep).await;
        }
    }
    // What it sends during the turn.
    let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    for line in [
        record(
            "01L00000000000000000000060",
            &w,
            "human",
            "question",
            "accepted",
            "first",
        ),
        record(
            "01L00000000000000000000061",
            &w,
            "human",
            "question",
            "refused",
            "refused",
        ),
        record(
            "01L00000000000000000000062",
            &w,
            "system",
            "propose-ticket",
            "accepted",
            "p",
        ),
    ] {
        f.write_all(line.as_bytes()).unwrap();
    }
    drop(f);
    std::fs::remove_file(lab.dir.join("fake/hold")).unwrap();
    for _ in 0..60 {
        if let Ok(Some(rep)) =
            tokio::time::timeout(Duration::from_millis(100), lab.reports.recv()).await
        {
            lab.r.report(rep).await;
        }
    }
    let told = lab.sent("progress");
    assert_eq!(told.len(), 1, "{}", lab.fake("sent.log"));
    assert_eq!(told[0].1[0], "01L00000000000000000000060");
    assert!(told[0].2["text"].as_str().unwrap().ends_with("first"));
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_sent_during_a_lead_turn_wake_it_once() {
    let mut lab = Lab::with("copy-batch", 60, false, COPY, 3).await;
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    std::fs::write(lab.dir.join("fake/deliver"), "").unwrap();
    let (_lead, worker) = lead_and_worker(&mut lab).await;
    // The lead is in its first turn, held.
    for _ in 0..100 {
        if lab.dir.join("fake/prompts/1").exists() {
            break;
        }
        if let Ok(Some(rep)) =
            tokio::time::timeout(Duration::from_millis(100), lab.reports.recv()).await
        {
            lab.r.report(rep).await;
        }
    }
    assert!(lab.dir.join("fake/prompts/1").exists(), "no first turn");
    let msgs: Vec<Value> = (1..=3)
        .map(|i| {
            from_human(
                &worker,
                &format!("01Q0000000000000000000000{i}"),
                "question",
                &format!("q{i}"),
            )
        })
        .collect();
    lab.r.report(turn_of(&worker, msgs)).await;
    assert_eq!(lab.sent("progress").len(), 3);
    // They reach regisseur's inbox for the lead while it's still in its turn.
    for _ in 0..30 {
        if let Ok(Some(rep)) =
            tokio::time::timeout(Duration::from_millis(100), lab.reports.recv()).await
        {
            lab.r.report(rep).await;
        }
    }
    std::fs::remove_file(lab.dir.join("fake/hold")).unwrap();
    // The turn ends, and the next one takes all three.
    // The lead's turn on the task ends, and its next takes all three (the
    // worker's own first turn is in the same directory).
    let mut copies: Vec<String> = Vec::new();
    for _ in 0..100 {
        if let Ok(Some(rep)) =
            tokio::time::timeout(Duration::from_millis(100), lab.reports.recv()).await
        {
            lab.r.report(rep).await;
        }
        copies = std::fs::read_dir(lab.dir.join("fake/prompts"))
            .unwrap()
            .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
            .filter(|p| p.contains("sent the human a question"))
            .collect();
        if !copies.is_empty() {
            break;
        }
    }
    assert_eq!(copies.len(), 1, "one turn on the three copies");
    assert_eq!(
        copies[0].matches("From system, progress").count(),
        3,
        "{}",
        copies[0]
    );
    // And no turn after it.
    for _ in 0..10 {
        if let Ok(Some(rep)) =
            tokio::time::timeout(Duration::from_millis(100), lab.reports.recv()).await
        {
            lab.r.report(rep).await;
        }
    }
    let after = std::fs::read_dir(lab.dir.join("fake/prompts"))
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
        .filter(|p| p.contains("sent the human a question"))
        .count();
    assert_eq!(after, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_rule_nobody_is_told() {
    let mut lab = Lab::new("norule", 60, false).await;
    let vm = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(vm.clone());
    lab.r
        .propose(&propose(&format!("lead:{vm}"), "p-1", "worker"))
        .await;
    lab.ask(json!({"op": "queue", "via": "viewer", "ticket": "p-1"}))
        .await;
    lab.r.notify().await;
    assert!(lab.sent("progress").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn with_its_budget_spent_the_ticket_is_blocked_and_a_note_is_refused() {
    let mut lab = Lab::new("budget", 1, false).await;
    let vm = lab.lead("lead-1").await;
    // Its one turn, on the task. The budget's spent: notes are closed.
    lab.until_turn().await;
    let reason = "a note costs a turn, and this ticket's budget of 1 turns is spent";
    let attached: Vec<Value> = (0..40)
        .filter_map(|i| std::fs::read_to_string(lab.dir.join(format!("fake/attach/{i}"))).ok())
        .map(|t| serde_json::from_str(&t).unwrap())
        .collect();
    let last = attached.last().unwrap();
    assert_eq!(last["closed"]["note"], reason, "{last}");
    // The next message finds no turn left: blocked.
    std::fs::write(
        lab.dir.join("fake/inbox/01N00000000000000000000001"),
        format!(
            "{}\n",
            json!({"id": "01N00000000000000000000001", "from": "human", "type": "progress", "body": {"text": "hi"}})
        ),
    )
    .unwrap();
    lab.until_turn().await;
    lab.r.pass().await;
    assert_eq!(lab.state("lead-1"), State::Blocked);
    let t = lab.r.tickets["lead-1"].as_ref().unwrap();
    assert_eq!(t.reason.as_deref(), Some("its budget of 1 turns is spent"));
    assert!(matches!(lab.r.agents[&vm].status, Status::Blocked { .. }));
}

mod host_tests;
#[cfg(test)]
mod parking_tests;
mod pool_tests;

fn skill_files(lab: &Lab, vm: &str) -> Vec<String> {
    let root = lab.dir.join("fake/skills").join(vm);
    let mut out = vec![];
    let mut todo = vec![root.clone()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                todo.push(e.path());
            } else {
                out.push(
                    e.path()
                        .strip_prefix(&root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spawned_agent_gets_the_tool_skill_and_exactly_its_roles_skills() {
    let mut lab = Lab::new("skills-worker", 5, false).await;
    lab.write("t1", "worker", "queued").await;
    lab.r.pass().await;
    lab.r.pass().await;
    let vm = lab.r.agents.values().next().unwrap().vm.clone();
    assert_eq!(
        skill_files(&lab, &vm),
        ["alpha/SKILL.md", "alpha/refs/more.txt", "mime/SKILL.md"]
    );
    let root = lab.dir.join("fake/skills").join(&vm);
    assert_eq!(
        std::fs::read_to_string(root.join("alpha/refs/more.txt")).unwrap(),
        "more alpha"
    );
    assert!(
        std::fs::read_to_string(root.join("alpha/SKILL.md"))
            .unwrap()
            .contains("Do alpha.")
    );
    assert_eq!(
        std::fs::read_to_string(root.join("mime/SKILL.md")).unwrap(),
        crate::skills::TOOL.1
    );
    // Under the harness's directory, as its user, named by folder.
    let log = lab.fake("skills.log");
    assert!(log.contains("runuser -u agent"), "{log}");
    assert!(
        log.contains("skills /home/agent/.claude/skills mime alpha"),
        "{log}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_with_no_skills_gets_only_the_tool_skill() {
    let mut lab = Lab::new("skills-lead", 5, false).await;
    lab.write("t1", "lead", "queued").await;
    lab.r.pass().await;
    lab.r.pass().await;
    let vm = lab.r.agents.values().next().unwrap().vm.clone();
    assert_eq!(skill_files(&lab, &vm), ["mime/SKILL.md"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_skill_blocks_the_spawn_before_a_vm_starts() {
    let mut lab = Lab::new("skills-gone", 5, false).await;
    std::fs::remove_dir_all(lab.dir.join("instance/skills/alpha")).unwrap();
    lab.write("t1", "worker", "queued").await;
    lab.r.pass().await;
    assert!(lab.r.agents.is_empty());
    assert!(lab.fake("vms").trim().is_empty());
}

fn load_with(name: &str, edit: impl Fn(&Path)) -> Result<Instance, String> {
    let dir = std::env::temp_dir().join(format!("regisseur-skills-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    instance(&dir, 5, false, "", 3).unwrap();
    edit(&dir);
    Instance::load(&dir)
}

fn skill_md(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join("skills").join(name).join("SKILL.md"), text).unwrap();
}

#[test]
fn check_refuses_a_skill_that_is_missing_has_no_front_matter_or_the_wrong_name() {
    let err = |n: &str, f: &dyn Fn(&Path)| load_with(n, f).expect_err("an error");
    let e = err("missing", &|d| {
        std::fs::remove_dir_all(d.join("skills/alpha")).unwrap()
    });
    assert!(e.contains("skill alpha") && e.contains("SKILL.md"), "{e}");
    let e = err("nofm", &|d| skill_md(d, "alpha", "just text"));
    assert!(e.contains("name and a description"), "{e}");
    let e = err("nodesc", &|d| {
        skill_md(d, "alpha", "---\nname: alpha\n---\n")
    });
    assert!(e.contains("name and a description"), "{e}");
    let e = err("name", &|d| {
        skill_md(d, "alpha", "---\nname: beta\ndescription: x\n---\n")
    });
    assert!(e.contains("not the folder's"), "{e}");
    let bad = |n: &str| {
        let n = n.to_string();
        load_with(&format!("bad{}", n.len()), move |d| {
            let t = std::fs::read_to_string(d.join("instance.toml")).unwrap();
            std::fs::write(
                d.join("instance.toml"),
                t.replace("[\"alpha\"]", &format!("[\"{n}\"]")),
            )
            .unwrap();
        })
        .expect_err("an error")
    };
    assert!(bad("Alpha").contains("isn't a name"));
    assert!(bad("../x").contains("isn't a name"));
    assert!(bad("mime").contains("regisseur's"));
    // Well-formed skills load, one per role or several.
    assert!(load_with("ok", |_| {}).is_ok());
}

#[test]
fn check_warns_when_a_roles_skills_pass_a_megabyte() {
    let i = load_with("big", |d| {
        std::fs::write(d.join("skills/alpha/big.bin"), vec![0u8; 1_100_000]).unwrap()
    })
    .unwrap();
    let w = crate::skills::check_role(&i, "worker").1;
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("copied at every spawn"), "{w:?}");
    let i = load_with("small", |_| {}).unwrap();
    assert!(crate::skills::check_role(&i, "worker").1.is_empty());
}
