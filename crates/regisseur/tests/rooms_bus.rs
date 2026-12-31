//! regisseur's own attach configurations and room memberships, on a real
//! mime bus: what an instance with conversations in rooms needs to work end
//! to end. The bug this guards against: the attach config carried only the
//! types on a role's channels, so a lead's `propose-review` in its room, a
//! worker's room `question` and the human's room `answer` were refused.

use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mime::proto::{Config, Request};
use regisseur::instance::Instance;
use regisseur::rooms::{Facts, members};
use serde_json::{Value, json};

const WORKER: &str = "aaaa1111";
const LEAD: &str = "bbbb2222";

const INSTANCE: &str = r#"
name = "example"

[roles.worker]
github_app = "example-worker"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]

[roles.lead]
delivers = "messages"
github_app = "example-lead"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]

[[repos]]
url = "https://github.com/o/r"
roles = ["worker", "lead"]

[regisseur]
work = "https://github.com/o/work"
github_app = "example-regisseur"

[mime]
wait_after = ["question"]

[[mime.rooms]]
for = ["worker"]
members = [
  { who = "agent",    post = ["question", "progress", "reply"], wake = ["answer", "note"] },
  { who = "human",    post = ["answer", "note"] },
  { who = "proposer", read = true, wake = ["question"] },
]

[[mime.rooms]]
for = ["lead"]
members = [
  { who = "agent", post = ["question", "reply", "progress", "propose-review"], wake = ["answer", "note"] },
  { who = "human", post = ["answer", "note"] },
]

[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready", "review", "conflict", "proposed", "progress"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review", "progress", "propose-ticket"]

[[mime.channels]]
from = "lead"
to = "system"
types = ["propose-ticket"]

[[mime.channels]]
from = "system"
to = "lead"
types = ["task", "proposed", "progress"]
"#;

struct Bus {
    dir: PathBuf,
    control: PathBuf,
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn call_with(path: &Path, req: &Value, fd: Option<std::os::fd::BorrowedFd<'_>>) -> Value {
    let stream = UnixStream::connect(path).unwrap();
    let mut line = serde_json::to_vec(req).unwrap();
    line.push(b'\n');
    mime::fd::send_with_fd(&stream, &line, fd).unwrap();
    let mut response = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut response).unwrap();
    serde_json::from_str(&response).unwrap()
}

async fn call(path: &Path, req: Value) -> Value {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || call_with(&path, &req, None))
        .await
        .unwrap()
}

/// Attaches `vm` as `role` with regisseur's own config for the role, as
/// `mime attach VM --as ROLE` takes it; returns the VM's socket.
fn attach(bus: &Bus, inst: &Instance, vm: &str, role: &str) -> PathBuf {
    let mut c = inst.mime_config(role).unwrap();
    c["role"] = json!(role);
    let config: Config = serde_json::from_value(c).unwrap();
    let sock = bus.dir.join(format!("{vm}.sock_1025"));
    let listener = UnixListener::bind(&sock).unwrap();
    let req = serde_json::to_value(Request::Attach {
        vm: vm.into(),
        config,
    })
    .unwrap();
    assert_eq!(
        call_with(&bus.control, &req, Some(listener.as_fd())),
        json!({"ok": true})
    );
    // The bus holds the listener now; ours can go.
    sock
}

async fn bus(dir: &Path) -> Bus {
    let (state, run) = (dir.join("state"), dir.join("run"));
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    let control = run.join(mime::CONTROL);
    tokio::spawn(mime::serve::serve(mime::serve::Paths {
        state,
        run,
        viewer_group: None,
    }));
    for _ in 0..200 {
        if control.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Bus {
        dir: dir.to_path_buf(),
        control,
    }
}

/// Makes `room` with the members regisseur's template gives it.
async fn room(bus: &Bus, inst: &Instance, role: &str, name: &str, facts: &Facts) {
    let r = call(&bus.control, json!({"op": "room-create", "name": name})).await;
    assert_eq!(r["ok"], true, "{r}");
    let t = inst.room_template(role).unwrap();
    for (member, rights) in members(t, facts) {
        let r = call(
            &bus.control,
            json!({"op": "room-join", "name": name, "member": member,
                   "post": rights.post, "read": rights.read, "wake": rights.wake}),
        )
        .await;
        assert_eq!(r["ok"], true, "{member}: {r}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn conversations_in_rooms_work_with_regisseurs_own_configs() {
    let dir = std::env::temp_dir().join(format!("regisseur-rooms-bus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("instance.toml"), INSTANCE).unwrap();
    let inst = Instance::load(&dir).unwrap();
    let bus = bus(&dir.join("bus")).await;
    let worker = attach(&bus, &inst, WORKER, "worker");
    let lead = attach(&bus, &inst, LEAD, "lead");
    let (w, l) = (format!("worker:{WORKER}"), format!("lead:{LEAD}"));
    room(
        &bus,
        &inst,
        "worker",
        "ticket:t1",
        &Facts {
            agents: vec![w.clone()],
            proposer: Some(l.clone()),
            ..Default::default()
        },
    )
    .await;
    room(
        &bus,
        &inst,
        "lead",
        "ticket:lead-1",
        &Facts {
            agents: vec![l.clone()],
            ..Default::default()
        },
    )
    .await;

    // The worker asks in its room; the human answers there, naming it, and
    // sends a note.
    let q = call(
        &worker,
        json!({"op": "send", "type": "question", "to": "room:ticket:t1",
        "body": {"text": "Which file?"}}),
    )
    .await;
    assert_eq!(q["ok"], true, "worker's question: {q}");
    let a = call(
        &bus.control,
        json!({"op": "send", "type": "answer", "to": "room:ticket:t1",
        "re": q["id"], "body": {"text": "README.md"}}),
    )
    .await;
    assert_eq!(a["ok"], true, "human's answer: {a}");
    let n = call(
        &bus.control,
        json!({"op": "send", "type": "note", "to": "room:ticket:t1",
        "body": {"text": "Also the guides."}}),
    )
    .await;
    assert_eq!(n["ok"], true, "human's note: {n}");
    let r = call(
        &worker,
        json!({"op": "send", "type": "reply", "to": "room:ticket:t1",
        "body": {"text": "Will do.", "note": n["id"]}}),
    )
    .await;
    assert_eq!(r["ok"], true, "worker's reply: {r}");

    // The lead reads the worker's room and can't post there.
    let refused = call(
        &lead,
        json!({"op": "send", "type": "progress", "to": "room:ticket:t1",
        "body": {"text": "I'd answer README.md"}}),
    )
    .await;
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("may not post")),
        "{refused}"
    );
    let inbox = call(&bus.control, json!({"op": "inbox", "for": LEAD})).await;
    let got: Vec<&str> = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["type"].as_str())
        .collect();
    assert!(
        got.contains(&"question") && got.contains(&"answer"),
        "{inbox}"
    );

    // The lead posts its proposed review in its own room.
    let pr = call(
        &lead,
        json!({"op": "send", "type": "propose-review", "to": "room:ticket:lead-1",
        "body": {"pull_request": "https://github.com/o/r/pull/1", "verdict": "approve",
                 "text": "Reviewed commit abc1234: tests pass."}}),
    )
    .await;
    assert_eq!(pr["ok"], true, "lead's propose-review: {pr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lead the human attached to a worker's ticket (`follower`) is a member of
/// its room with the template's rights: it reads the worker's posts and the
/// human's, and its own post is refused. Attached with regisseur's own config.
#[tokio::test(flavor = "multi_thread")]
async fn a_follower_reads_the_workers_room_and_is_refused_when_it_posts() {
    let dir = std::env::temp_dir().join(format!("regisseur-rooms-bus-f-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = INSTANCE.replace(
        "  { who = \"proposer\", read = true, wake = [\"question\"] },\n",
        "  { who = \"follower\", read = true, wake = [\"question\"] },\n",
    );
    assert!(text.contains("who = \"follower\""));
    std::fs::write(dir.join("instance.toml"), text).unwrap();
    let inst = Instance::load(&dir).unwrap();
    let bus = bus(&dir.join("bus")).await;
    let worker = attach(&bus, &inst, WORKER, "worker");
    let follower = attach(&bus, &inst, LEAD, "lead");
    let (w, l) = (format!("worker:{WORKER}"), format!("lead:{LEAD}"));
    room(
        &bus,
        &inst,
        "worker",
        "ticket:t1",
        &Facts {
            agents: vec![w.clone()],
            followers: vec![l.clone()],
            ..Default::default()
        },
    )
    .await;

    let q = call(
        &worker,
        json!({"op": "send", "type": "question", "to": "room:ticket:t1",
        "body": {"text": "Which file?"}}),
    )
    .await;
    assert_eq!(q["ok"], true, "worker's question: {q}");
    let a = call(
        &bus.control,
        json!({"op": "send", "type": "answer", "to": "room:ticket:t1",
        "re": q["id"], "body": {"text": "README.md"}}),
    )
    .await;
    assert_eq!(a["ok"], true, "human's answer: {a}");

    let refused = call(
        &follower,
        json!({"op": "send", "type": "progress", "to": "room:ticket:t1",
        "body": {"text": "I'd answer README.md"}}),
    )
    .await;
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("may not post")),
        "{refused}"
    );
    let inbox = call(&bus.control, json!({"op": "inbox", "for": LEAD})).await;
    let got: Vec<&str> = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["type"].as_str())
        .collect();
    assert!(
        got.contains(&"question") && got.contains(&"answer"),
        "{inbox}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
