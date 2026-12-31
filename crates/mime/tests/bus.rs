//! The service, in the test process, with a Unix socket standing in for a
//! VM's vsock: what a VM may send, what's refused and why, inboxes, waiting,
//! and the record. Needs no root and no VM; jete's tests check that a guest's
//! connections reach such a socket.

use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mime::proto::{Channel, Config, Request};
use serde_json::{Value, json};

const VM: &str = "abcd1234";

struct Bus {
    dir: PathBuf,
    control: PathBuf,
    vm: PathBuf,
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn config() -> Config {
    Config {
        role: "worker".into(),
        closed: Default::default(),
        types: [
            (
                "question".to_string(),
                json!({"type": "object", "required": ["text"], "additionalProperties": false,
                       "properties": {"text": {"type": "string", "minLength": 1}}}),
            ),
            (
                "answer".to_string(),
                json!({"type": "object", "required": ["text"]}),
            ),
            (
                "note".to_string(),
                json!({"type": "object", "required": ["text"]}),
            ),
        ]
        .into(),
        channels: vec![
            Channel {
                from: "worker".into(),
                to: "human".into(),
                types: vec!["question".into()],
            },
            Channel {
                from: "human".into(),
                to: "worker".into(),
                types: vec!["answer".into(), "note".into()],
            },
        ],
    }
}

/// Sends one request on the socket at `path`, with `fd` alongside, and
/// returns the response.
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

/// The service, on fresh directories, with VM attached as a worker.
async fn bus(name: &str) -> Bus {
    let dir = std::env::temp_dir().join(format!("mime-bus-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (state, run) = (dir.join("state"), dir.join("run"));
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    let control = run.join(mime::CONTROL);
    tokio::spawn(mime::serve::serve(mime::serve::Paths {
        state,
        run,
        viewer_group: Some(rustix::process::getgid().as_raw()),
    }));
    for _ in 0..100 {
        if control.exists() && control.with_file_name(mime::VIEWER).exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let vm = dir.join("v.sock_1025");
    attach(&control, &vm);
    Bus { dir, control, vm }
}

fn attach(control: &Path, vm: &Path) {
    attach_as(control, vm, VM);
}

fn attach_as(control: &Path, vm: &Path, id: &str) {
    let _ = std::fs::remove_file(vm);
    let listener = UnixListener::bind(vm).unwrap();
    let req = serde_json::to_value(Request::Attach {
        vm: id.into(),
        config: config(),
    })
    .unwrap();
    let r = call_with(control, &req, Some(listener.as_fd()));
    assert_eq!(r, json!({"ok": true}));
}

fn records(bus: &Bus) -> Vec<Value> {
    let dir = bus.dir.join("state/record");
    let mut lines = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        for l in std::fs::read_to_string(e.unwrap().path()).unwrap().lines() {
            lines.push(serde_json::from_str(l).unwrap());
        }
    }
    lines
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vm_asks_and_the_human_answers() {
    let bus = bus("ask").await;

    let t = call(&bus.vm, json!({"op": "types"})).await;
    assert_eq!(t["as"], "worker:abcd1234");
    assert_eq!(t["send"][0]["type"], "question");
    assert_eq!(t["send"][0]["to"], "human");
    assert_eq!(t["receive"][0], json!({"type": "answer", "from": "human"}));

    let sent = call(
        &bus.vm,
        json!({"op": "send", "type": "question", "to": "human",
        "refs": ["https://github.com/o/r/pull/1"], "body": {"text": "Merge them?"}}),
    )
    .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let id = sent["id"].as_str().unwrap().to_string();

    let inbox = call(&bus.control, json!({"op": "inbox"})).await;
    let m = &inbox["messages"][0];
    assert_eq!(m["id"], id.as_str());
    assert_eq!(m["from"], "worker:abcd1234");
    assert_eq!(m["to"], "human");
    assert_eq!(m["refs"], json!(["https://github.com/o/r/pull/1"]));
    assert_eq!(m["body"], json!({"text": "Merge them?"}));
    // Reading takes nothing; with `after` it's skipped; ack removes it.
    let again = call(&bus.control, json!({"op": "inbox"})).await;
    assert_eq!(again["messages"][0]["id"], id.as_str());
    let after = call(&bus.control, json!({"op": "inbox", "after": id})).await;
    assert_eq!(after["messages"], json!([]));
    let r = call(&bus.control, json!({"op": "ack", "upto": id})).await;
    assert_eq!(r["ok"], true, "{r}");
    let r = call(&bus.control, json!({"op": "ack", "upto": id})).await;
    assert_eq!(r["ok"], true, "{r}");
    let gone = call(&bus.control, json!({"op": "inbox"})).await;
    assert_eq!(gone["messages"], json!([]));

    // The VM waits; the human answers, by the VM's id.
    let vm = bus.vm.clone();
    let waiting =
        tokio::spawn(async move { call(&vm, json!({"op": "wait", "timeout_s": 10})).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting.is_finished());
    let answered = call(
        &bus.control,
        json!({"op": "send", "type": "answer", "to": VM,
        "body": {"text": "Merge them."}}),
    )
    .await;
    assert_eq!(answered["ok"], true, "{answered}");
    let got = waiting.await.unwrap();
    assert_eq!(got["messages"][0]["from"], "human");
    assert_eq!(got["messages"][0]["to"], "worker:abcd1234");
    assert_eq!(got["messages"][0]["body"]["text"], "Merge them.");

    // Everything is in the record, in order.
    let r = records(&bus);
    assert_eq!(r.len(), 2);
    assert_eq!(r[0]["id"], id.as_str());
    assert!(r.iter().all(|l| l["outcome"] == "accepted"));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_isnt_declared_is_refused_with_a_reason() {
    let bus = bus("refuse").await;
    let send = |body: Value| {
        let vm = bus.vm.clone();
        async move { call(&vm, body).await }
    };

    // A type the channel to human doesn't carry.
    let r =
        send(json!({"op": "send", "type": "answer", "to": "human", "body": {"text": "x"}})).await;
    assert_eq!(r["ok"], false);
    let e = r["error"].as_str().unwrap();
    assert!(
        e.contains("no channel lets worker send answer to human"),
        "{e}"
    );
    assert!(e.contains("question to human"), "{e}");

    // A recipient there's no channel to.
    let r = send(json!({"op": "send", "type": "question", "to": "system", "body": {"text": "x"}}))
        .await;
    assert!(r["error"].as_str().unwrap().contains("no channel"), "{r}");
    let r =
        send(json!({"op": "send", "type": "question", "to": "ffff0000", "body": {"text": "x"}}))
            .await;
    assert!(r["error"].as_str().unwrap().contains("no recipient"), "{r}");

    // A body breaking the schema, with where.
    let r =
        send(json!({"op": "send", "type": "question", "to": "human", "body": {"text": ""}})).await;
    assert!(r["error"].as_str().unwrap().contains("at /text"), "{r}");
    let r = send(
        json!({"op": "send", "type": "question", "to": "human", "body": {"text": "x", "extra": 1}}),
    )
    .await;
    assert!(r["error"].as_str().unwrap().contains("schema"), "{r}");

    // A VM can't speak for anyone else, or use the control requests.
    let r = send(json!({"op": "send", "type": "question", "to": "human", "as": "human", "body": {"text": "x"}})).await;
    assert!(
        r["error"].as_str().unwrap().contains("only for itself"),
        "{r}"
    );
    let r = send(json!({"op": "inbox", "for": "human"})).await;
    assert_eq!(r["ok"], false);
    let r = send(json!({"op": "ls"})).await;
    assert_eq!(r["ok"], false);
    let r = send(json!({"op": "detach", "vm": VM})).await;
    assert_eq!(r["ok"], false);

    // The human can't send the VM a question either.
    let r = call(
        &bus.control,
        json!({"op": "send", "type": "question", "to": VM, "body": {"text": "x"}}),
    )
    .await;
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("no channel lets human send question to worker"),
        "{r}"
    );

    // Nothing reached an inbox; every refusal is recorded, with its reason.
    assert_eq!(
        call(&bus.control, json!({"op": "inbox"})).await["messages"],
        json!([])
    );
    let r = records(&bus);
    assert_eq!(r.len(), 7);
    assert!(
        r.iter()
            .all(|l| l["outcome"] == "refused" && l["reason"].is_string())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_waiter_that_leaves_loses_nothing() {
    let bus = bus("leave").await;
    // Starts waiting, then goes away.
    let stream = UnixStream::connect(&bus.vm).unwrap();
    mime::fd::send_with_fd(&stream, b"{\"op\":\"wait\"}\n", None).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(stream);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let r = call(
        &bus.control,
        json!({"op": "send", "type": "answer", "to": format!("worker:{VM}"),
        "body": {"text": "Merge them."}}),
    )
    .await;
    assert_eq!(r["ok"], true, "{r}");
    let got = call(&bus.vm, json!({"op": "inbox"})).await;
    assert_eq!(got["messages"][0]["body"]["text"], "Merge them.");

    // A wait returns it again, and with `after` it doesn't.
    let id = got["messages"][0]["id"].as_str().unwrap().to_string();
    let got = call(&bus.vm, json!({"op": "wait", "timeout_s": 1})).await;
    assert_eq!(got["messages"][0]["id"], id.as_str());
    let got = call(&bus.vm, json!({"op": "wait", "after": id, "timeout_s": 1})).await;
    assert_eq!(got, json!({"ok": true, "messages": []}));
}

#[tokio::test(flavor = "multi_thread")]
async fn acks_remove_up_to_the_id_and_a_vm_cannot_ack() {
    let bus = bus("ack").await;
    let mut ids = vec![];
    for t in ["one", "two", "three"] {
        let r = call(
            &bus.control,
            json!({"op": "send", "type": "answer", "to": format!("worker:{VM}"),
            "body": {"text": t}}),
        )
        .await;
        ids.push(r["id"].as_str().unwrap().to_string());
    }
    // A VM can't acknowledge, and looking leaves the messages.
    let r = call(&bus.vm, json!({"op": "ack", "upto": ids[2]})).await;
    assert_eq!(r["ok"], false, "{r}");
    let r = call(&bus.vm, json!({"op": "inbox"})).await;
    assert_eq!(r["messages"].as_array().unwrap().len(), 3);
    let r = call(&bus.vm, json!({"op": "inbox"})).await;
    assert_eq!(r["messages"].as_array().unwrap().len(), 3);
    // Control acks up to the second, no further.
    let r = call(
        &bus.control,
        json!({"op": "ack", "for": VM, "upto": ids[1]}),
    )
    .await;
    assert_eq!(r["ok"], true, "{r}");
    let r = call(&bus.vm, json!({"op": "inbox"})).await;
    assert_eq!(r["messages"].as_array().unwrap().len(), 1);
    assert_eq!(r["messages"][0]["id"], ids[2].as_str());
}

#[tokio::test(flavor = "multi_thread")]
async fn detached_vms_are_gone_and_attaching_again_works() {
    let bus = bus("detach").await;
    let ls = call(&bus.control, json!({"op": "ls"})).await;
    assert_eq!(ls["vms"], json!([{"vm": VM, "role": "worker"}]));
    let r = call(&bus.control, json!({"op": "detach", "vm": VM})).await;
    assert_eq!(r, json!({"ok": true, "attached": true}));
    assert_eq!(
        call(&bus.control, json!({"op": "ls"})).await["vms"],
        json!([])
    );
    // The service closed its listener: connecting is refused, not left hanging.
    let mut tries = 0;
    while UnixStream::connect(&bus.vm).is_ok() {
        tries += 1;
        assert!(tries < 50, "still accepting after detach");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let r = call(
        &bus.control,
        json!({"op": "send", "type": "answer", "to": VM, "body": {"text": "x"}}),
    )
    .await;
    assert!(r["error"].as_str().unwrap().contains("no recipient"), "{r}");

    attach(&bus.control, &bus.vm);
    let t = call(&bus.vm, json!({"op": "types"})).await;
    assert_eq!(t["as"], "worker:abcd1234");

    // Bad configurations are refused at attach.
    let listener = UnixListener::bind(bus.dir.join("other")).unwrap();
    let mut bad = config();
    bad.channels[0].types.push("missing".into());
    let req = serde_json::to_value(Request::Attach {
        vm: "0000aaaa".into(),
        config: bad,
    })
    .unwrap();
    let r = call_with(&bus.control, &req, Some(listener.as_fd()));
    assert!(
        r["error"].as_str().unwrap().contains("no type missing"),
        "{r}"
    );
    let req = serde_json::to_value(Request::Attach {
        vm: "0000aaaa".into(),
        config: config(),
    })
    .unwrap();
    let r = call_with(&bus.control, &req, None);
    assert!(
        r["error"].as_str().unwrap().contains("listening socket"),
        "{r}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_viewer_reads_and_sends_answers_and_notes_only() {
    let dir = std::env::temp_dir().join(format!("mime-bus-viewer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (state, run) = (dir.join("state"), dir.join("run"));
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    let control = run.join(mime::CONTROL);
    let viewer = run.join(mime::VIEWER);
    let group = rustix::process::getgid().as_raw();
    tokio::spawn(mime::serve::serve(mime::serve::Paths {
        state,
        run,
        viewer_group: Some(group),
    }));
    for _ in 0..100 {
        if control.exists() && viewer.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = std::fs::metadata(&viewer).unwrap();
    assert_eq!(
        (meta.gid(), meta.permissions().mode() & 0o777),
        (group, 0o660)
    );
    let vm = dir.join("v.sock_1025");
    attach(&control, &vm);
    let bus = Bus {
        dir: dir.clone(),
        control: control.clone(),
        vm: vm.clone(),
    };

    // A question from the VM, then the record from the viewer.
    let q = call(
        &vm,
        json!({"op": "send", "type": "question", "to": "human", "body": {"text": "Merge?"}}),
    )
    .await;
    let qid = q["id"].as_str().unwrap().to_string();
    let log = call(&viewer, json!({"op": "log"})).await;
    assert_eq!(log["lines"][0]["id"], qid.as_str(), "{log}");
    assert_eq!(call(&viewer, json!({"op": "ls"})).await["vms"][0]["vm"], VM);

    // Following: the backlog, then what's recorded as it is.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let v = viewer.clone();
    std::thread::spawn(move || {
        let stream = UnixStream::connect(&v).unwrap();
        mime::fd::send_with_fd(&stream, b"{\"op\":\"follow\"}\n", None).unwrap();
        for line in std::io::BufRead::lines(std::io::BufReader::new(stream)) {
            let Ok(line) = line else { return };
            if tx.send(serde_json::from_str(&line).unwrap()).is_err() {
                return;
            }
        }
    });
    let mut next = async || {
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap()
    };
    assert_eq!(next().await, json!({"ok": true}));
    assert_eq!(next().await["id"], qid.as_str());

    // An answer, as the human whatever it says, marked as the viewer's.
    let a = call(
        &viewer,
        json!({"op": "send", "type": "answer", "to": VM, "refs": [qid], "body": {"text": "Yes."}}),
    )
    .await;
    assert_eq!(a["ok"], true, "{a}");
    let seen = next().await;
    assert_eq!(
        (seen["from"].as_str(), seen["via"].as_str()),
        (Some("human"), Some("viewer")),
        "{seen}"
    );
    let got = call(&vm, json!({"op": "inbox"})).await;
    assert_eq!(got["messages"][0]["body"]["text"], "Yes.");
    assert_eq!(got["messages"][0]["from"], "human");

    // A note too, as the human and from the viewer, recorded so; a VM
    // takes it from its inbox.
    let n = call(
        &viewer,
        json!({"op": "send", "type": "note", "to": VM, "as": "human", "body": {"text": "Use the old API."}}),
    )
    .await;
    assert_eq!(n["ok"], true, "{n}");
    let seen = next().await;
    assert_eq!(
        (
            seen["type"].as_str(),
            seen["from"].as_str(),
            seen["via"].as_str(),
            seen["outcome"].as_str()
        ),
        (
            Some("note"),
            Some("human"),
            Some("viewer"),
            Some("accepted")
        ),
        "{seen}"
    );
    let got = call(&vm, json!({"op": "inbox", "after": a["id"]})).await;
    assert_eq!(got["messages"][0]["type"], "note");
    assert_eq!(got["messages"][0]["id"], n["id"]);
    // As anyone else it isn't: not as the system through the viewer, and
    // not from the VM or from the system on the control socket, which no
    // channel lets send one.
    let r = call(
        &viewer,
        json!({"op": "send", "type": "note", "to": VM, "as": "system", "body": {"text": "x"}}),
    )
    .await;
    assert!(
        r["error"].as_str().unwrap().contains("as the human only"),
        "{r}"
    );
    assert_eq!(next().await["outcome"], "refused");
    let r = call(
        &vm,
        json!({"op": "send", "type": "note", "to": "human", "body": {"text": "x"}}),
    )
    .await;
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(next().await["outcome"], "refused");
    let r = call(
        &control,
        json!({"op": "send", "as": "system", "type": "note", "to": VM, "body": {"text": "x"}}),
    )
    .await;
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(next().await["outcome"], "refused");

    // Anything else is refused, and a refused send is recorded.
    let r = call(
        &viewer,
        json!({"op": "send", "type": "question", "to": VM, "body": {"text": "x"}}),
    )
    .await;
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("sends answer and note only"),
        "{r}"
    );
    assert_eq!(next().await["outcome"], "refused");
    let r = call(
        &viewer,
        json!({"op": "send", "type": "answer", "to": VM, "as": "system", "body": {"text": "x"}}),
    )
    .await;
    assert!(
        r["error"].as_str().unwrap().contains("as the human only"),
        "{r}"
    );
    for op in [
        json!({"op": "inbox"}),
        json!({"op": "detach", "vm": VM}),
        json!({"op": "types"}),
    ] {
        let r = call(&viewer, op.clone()).await;
        assert_eq!(r["ok"], false, "{op}: {r}");
    }
    assert_eq!(
        call(&control, json!({"op": "ls"})).await["vms"][0]["vm"],
        VM
    );
    drop(bus);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_type_is_refused_with_its_reason_until_attached_again() {
    let bus = bus("closed").await;
    let note = json!({"op": "send", "type": "note", "to": VM, "body": {"text": "Hi"}});
    assert_eq!(call(&bus.control, note.clone()).await["ok"], true);

    let mut closed = config();
    closed
        .closed
        .insert("note".into(), "its budget is spent".into());
    let req = serde_json::to_value(Request::Attach {
        vm: VM.into(),
        config: closed,
    })
    .unwrap();
    let listener = UnixListener::bind(bus.dir.join("again.sock_1025")).unwrap();
    assert_eq!(
        call_with(&bus.control, &req, Some(listener.as_fd())),
        json!({"ok": true})
    );
    let r = call(&bus.control, note.clone()).await;
    assert_eq!(r["error"], "its budget is spent", "{r}");
    // The reason is in the record, and an answer still goes.
    let refused: Vec<Value> = records(&bus)
        .into_iter()
        .filter(|m| m["outcome"] == "refused")
        .collect();
    assert_eq!(refused[0]["reason"], "its budget is spent");
    let answer = json!({"op": "send", "type": "answer", "to": VM, "body": {"text": "ok"}});
    assert_eq!(call(&bus.control, answer).await["ok"], true);

    attach(&bus.control, &bus.vm);
    assert_eq!(call(&bus.control, note).await["ok"], true);
}

/// Two services on their own state and run directories, one per instance:
/// each has its own VM, and a message to one never shows on the other.
#[tokio::test(flavor = "multi_thread")]
async fn two_services_keep_their_own_vms_and_messages() {
    let one = bus("inst-one").await;
    let two = bus("inst-two").await;
    // A VM only the second knows.
    let other = two.dir.join("w.sock_1025");
    attach_as(&two.control, &other, "ffff0000");

    let ids = |r: &Value| -> Vec<String> {
        r["vms"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["vm"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ids(&call(&one.control, json!({"op": "ls"})).await), [VM]);
    assert_eq!(
        ids(&call(&two.control, json!({"op": "ls"})).await),
        [VM, "ffff0000"]
    );
    // The first doesn't know the second's VM: nothing can be sent to it.
    let r = call(
        &one.control,
        json!({"op": "send", "type": "answer", "to": "ffff0000", "body": {"text": "x"}}),
    )
    .await;
    assert_eq!(r["ok"], false, "{r}");

    let sent = call(
        &one.vm,
        json!({"op": "send", "type": "question", "to": "human", "body": {"text": "Which?"}}),
    )
    .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let first = call(&one.control, json!({"op": "inbox"})).await;
    assert_eq!(first["messages"].as_array().unwrap().len(), 1);
    let second = call(&two.control, json!({"op": "inbox"})).await;
    assert_eq!(second["messages"], json!([]));
    // The refused send and the question; nothing on the second.
    assert_eq!(records(&one).len(), 2);
    assert_eq!(records(&two).len(), 0);
}

const LEAD: &str = "1ead1234";
const OTHER: &str = "0aa01234";

fn room_ok(r: &Value) {
    assert_eq!(r["ok"], true, "{r}");
}

async fn join(bus: &Bus, room: &str, member: &str, rights: Value) -> Value {
    let mut req = json!({"op": "room-join", "name": room, "member": member});
    req.as_object_mut()
        .unwrap()
        .extend(rights.as_object().unwrap().clone());
    call(&bus.control, req).await
}

/// A room `r` with the worker posting question and reply-ish types, a lead
/// that only reads (woken by question), and the human posting answer.
async fn room_bus(name: &str) -> (Bus, PathBuf) {
    let bus = bus(name).await;
    let lead = bus.dir.join("lead.sock_1025");
    attach_as(&bus.control, &lead, LEAD);
    room_ok(
        &call(
            &bus.control,
            json!({"op": "room-create", "name": "ticket:t1"}),
        )
        .await,
    );
    room_ok(
        &join(
            &bus,
            "ticket:t1",
            &format!("worker:{VM}"),
            json!({"post": ["question", "note"], "wake": ["answer"]}),
        )
        .await,
    );
    room_ok(
        &join(
            &bus,
            "ticket:t1",
            &format!("worker:{LEAD}"),
            json!({"read": true, "wake": ["question"]}),
        )
        .await,
    );
    room_ok(
        &join(
            &bus,
            "ticket:t1",
            "human",
            json!({"post": ["answer"], "wake": ["question"]}),
        )
        .await,
    );
    (bus, lead)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_reaches_each_reader_but_the_sender_with_its_wake() {
    let (bus, lead) = room_bus("room-post").await;
    let sent = call(
        &bus.vm,
        json!({"op": "send", "type": "question", "to": "room:ticket:t1",
               "body": {"text": "Which?"}}),
    )
    .await;
    room_ok(&sent);
    let id = sent["id"].as_str().unwrap();
    let h = call(&bus.control, json!({"op": "inbox"})).await;
    assert_eq!(h["messages"][0]["id"], id);
    assert_eq!(h["messages"][0]["to"], "room:ticket:t1");
    assert_eq!(h["messages"][0]["wake"], true);
    let l = call(&lead, json!({"op": "inbox"})).await;
    assert_eq!(l["messages"][0]["id"], id);
    assert_eq!(l["messages"][0]["wake"], true);
    let own = call(&bus.vm, json!({"op": "inbox"})).await;
    assert_eq!(own["messages"], json!([]));
    // Recorded once.
    let rec: Vec<_> = records(&bus)
        .into_iter()
        .filter(|l| l["to"] == "room:ticket:t1")
        .collect();
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0]["outcome"], "accepted");

    // The human's answer (checked against the members' schemas) wakes the
    // worker, not the lead; `re` is carried.
    let a = call(
        &bus.control,
        json!({"op": "send", "type": "answer", "to": "room:ticket:t1", "re": id,
               "body": {"text": "This"}}),
    )
    .await;
    room_ok(&a);
    let w = call(&bus.vm, json!({"op": "inbox"})).await;
    assert_eq!(w["messages"][0]["wake"], true);
    assert_eq!(w["messages"][0]["re"], id);
    let l = call(&lead, json!({"op": "inbox"})).await;
    assert_eq!(l["messages"][1]["type"], "answer");
    assert_eq!(l["messages"][1]["wake"], false);
    // A note isn't in anyone's wake.
    room_ok(
        &call(
            &bus.vm,
            json!({"op": "send", "type": "note", "to": "room:ticket:t1", "body": {"text": "x"}}),
        )
        .await,
    );
    let h = call(&bus.control, json!({"op": "inbox"})).await;
    assert_eq!(h["messages"][1]["wake"], false);
    // Not an id.
    let bad = call(
        &bus.vm,
        json!({"op": "send", "type": "note", "to": "room:ticket:t1", "re": "nope",
               "body": {"text": "x"}}),
    )
    .await;
    assert_eq!(bad["ok"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_type_closed_to_a_member_vm_is_refused_in_the_room() {
    let (bus, _lead) = room_bus("room-closed").await;
    room_ok(
        &join(
            &bus,
            "ticket:t1",
            "human",
            json!({"post": ["answer", "note"]}),
        )
        .await,
    );
    let post =
        |t: &str| json!({"op": "send", "type": t, "to": "room:ticket:t1", "body": {"text": "x"}});
    let mut closed = config();
    closed
        .closed
        .insert("note".into(), "its budget is spent".into());
    let attach_closed = |sock: &str, id: &str| {
        let req = serde_json::to_value(Request::Attach {
            vm: id.into(),
            config: closed.clone(),
        })
        .unwrap();
        let listener = UnixListener::bind(bus.dir.join(sock)).unwrap();
        assert_eq!(
            call_with(&bus.control, &req, Some(listener.as_fd())),
            json!({"ok": true})
        );
    };
    // The lead only reads and isn't woken by note: its closed note doesn't
    // refuse the post, and the worker gets it.
    attach_closed("lead2.sock_1025", LEAD);
    room_ok(&call(&bus.control, post("note")).await);
    let w = call(&bus.vm, json!({"op": "inbox"})).await;
    assert_eq!(w["messages"][0]["type"], "note", "{w}");
    // The worker is woken by note: closed for it, the post is refused.
    room_ok(
        &join(
            &bus,
            "ticket:t1",
            &format!("worker:{VM}"),
            json!({"post": ["question", "note"], "wake": ["answer", "note"]}),
        )
        .await,
    );
    attach_closed("again.sock_1025", VM);
    let r = call(&bus.control, post("note")).await;
    assert_eq!(r["error"], "its budget is spent", "{r}");
    let refused: Vec<Value> = records(&bus)
        .into_iter()
        .filter(|m| m["outcome"] == "refused" && m["to"] == "room:ticket:t1")
        .collect();
    assert_eq!(refused[0]["reason"], "its budget is spent");
    room_ok(&call(&bus.control, post("answer")).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_posts_are_recorded_with_the_reason() {
    let (bus, lead) = room_bus("room-refuse").await;
    let post = |sock: PathBuf, type_: &'static str, to: &'static str, body: Value| async move {
        call(
            &sock,
            json!({"op": "send", "type": type_, "to": to, "body": body}),
        )
        .await
    };
    // A read-only member.
    let r = post(
        lead.clone(),
        "question",
        "room:ticket:t1",
        json!({"text": "x"}),
    )
    .await;
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("nothing"), "{r}");
    // A non-member.
    let other = bus.dir.join("o.sock_1025");
    attach_as(&bus.control, &other, OTHER);
    let r = post(other, "question", "room:ticket:t1", json!({"text": "x"})).await;
    assert!(
        r["error"].as_str().unwrap().contains("isn't a member"),
        "{r}"
    );
    // A type it may not post.
    let r = post(
        bus.vm.clone(),
        "answer",
        "room:ticket:t1",
        json!({"text": "x"}),
    )
    .await;
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("may post: note, question"),
        "{r}"
    );
    // A schema failure, with the error.
    let r = post(
        bus.vm.clone(),
        "question",
        "room:ticket:t1",
        json!({"text": ""}),
    )
    .await;
    assert!(r["error"].as_str().unwrap().contains("schema"), "{r}");
    // Unknown room.
    let r = post(
        bus.vm.clone(),
        "question",
        "room:nope",
        json!({"text": "x"}),
    )
    .await;
    assert!(r["error"].as_str().unwrap().contains("no room"), "{r}");
    // Closed.
    room_ok(
        &call(
            &bus.control,
            json!({"op": "room-close", "name": "ticket:t1"}),
        )
        .await,
    );
    let r = post(
        bus.vm.clone(),
        "question",
        "room:ticket:t1",
        json!({"text": "x"}),
    )
    .await;
    assert!(r["error"].as_str().unwrap().contains("closed"), "{r}");
    // system can't be a member.
    let r = join(&bus, "ticket:t1", "system", json!({"read": true})).await;
    assert_eq!(r["ok"], false);

    let refused: Vec<_> = records(&bus)
        .into_iter()
        .filter(|l| l["outcome"] == "refused")
        .collect();
    assert_eq!(refused.len(), 6);
    assert!(refused.iter().all(|l| l["reason"].is_string()));
    // Nothing was delivered to anyone.
    assert_eq!(
        call(&bus.control, json!({"op": "inbox"})).await["messages"],
        json!([])
    );
    assert_eq!(
        call(&lead, json!({"op": "inbox"})).await["messages"],
        json!([])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn room_operations_are_idempotent_and_rights_are_replaced() {
    let bus = bus("room-idem").await;
    let ctl = |req: Value| call(&bus.control, req);
    for _ in 0..2 {
        room_ok(&ctl(json!({"op": "room-create", "name": "r1"})).await);
        room_ok(&join(&bus, "r1", "human", json!({"post": ["answer"]})).await);
    }
    let ls = ctl(json!({"op": "room-ls"})).await;
    assert_eq!(ls["rooms"].as_array().unwrap().len(), 1);
    assert_eq!(
        ls["rooms"][0]["members"]["human"]["post"],
        json!(["answer"])
    );
    assert_eq!(ls["rooms"][0]["members"]["human"]["read"], true);
    // Different rights replace.
    room_ok(&join(&bus, "r1", "human", json!({"read": true})).await);
    let ls = ctl(json!({"op": "room-ls"})).await;
    assert_eq!(ls["rooms"][0]["members"]["human"]["post"], json!([]));
    for _ in 0..2 {
        room_ok(&ctl(json!({"op": "room-leave", "name": "r1", "member": "human"})).await);
        room_ok(&ctl(json!({"op": "room-close", "name": "r1"})).await);
    }
    // Create again after close is no change; joins are refused.
    room_ok(&ctl(json!({"op": "room-create", "name": "r1"})).await);
    assert_eq!(
        join(&bus, "r1", "human", json!({"read": true})).await["ok"],
        false
    );
    let ls = ctl(json!({"op": "room-ls"})).await;
    assert_eq!(ls["rooms"][0]["closed"], true);
    assert_eq!(ls["rooms"][0]["members"], json!({}));
    // Bad names and unknown rooms.
    assert_eq!(
        ctl(json!({"op": "room-create", "name": "../x"})).await["ok"],
        false
    );
    assert_eq!(
        ctl(json!({"op": "room-close", "name": "none"})).await["ok"],
        false
    );
    // A VM can't run them.
    let r = call(&bus.vm, json!({"op": "room-create", "name": "r2"})).await;
    assert_eq!(r["ok"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vm_sees_its_rooms_and_rights_in_rooms_and_types() {
    let (bus, lead) = room_bus("room-vm").await;
    let r = call(&bus.vm, json!({"op": "rooms"})).await;
    assert_eq!(
        r["rooms"],
        json!([{"room": "ticket:t1", "closed": false, "post": ["note", "question"],
                "read": true, "wake": ["answer"]}])
    );
    let t = call(&bus.vm, json!({"op": "types"})).await;
    assert_eq!(t["rooms"], r["rooms"]);
    let sends: Vec<_> = t["send"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["to"] == "room:ticket:t1")
        .collect();
    assert_eq!(sends.len(), 2);
    assert!(
        sends
            .iter()
            .any(|s| s["type"] == "question" && s["schema"].is_object())
    );
    let t = call(&lead, json!({"op": "types"})).await;
    assert_eq!(t["rooms"][0]["post"], json!([]));
    assert_eq!(t["rooms"][0]["wake"], json!(["question"]));
    // The human's.
    let t = call(&bus.control, json!({"op": "types"})).await;
    assert_eq!(t["rooms"][0]["post"], json!(["answer"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_detached_member_gets_no_copies_and_stays_a_member() {
    let (bus, lead) = room_bus("room-detach").await;
    call(&bus.control, json!({"op": "detach", "vm": LEAD})).await;
    room_ok(
        &call(
            &bus.vm,
            json!({"op": "send", "type": "question", "to": "room:ticket:t1", "body": {"text": "x"}}),
        )
        .await,
    );
    assert!(!bus.dir.join("state/inbox").join(LEAD).exists());
    let ls = call(&bus.control, json!({"op": "room-ls"})).await;
    assert!(
        ls["rooms"][0]["members"]
            .get(format!("worker:{LEAD}"))
            .is_some()
    );
    drop(lead);
}

#[tokio::test(flavor = "multi_thread")]
async fn rooms_survive_a_restart() {
    let dir = std::env::temp_dir().join(format!("mime-bus-room-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (state, run) = (dir.join("state"), dir.join("run"));
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    let control = run.join(mime::CONTROL);
    let start = || {
        let _ = std::fs::remove_file(run.join(mime::CONTROL));
        tokio::spawn(mime::serve::serve(mime::serve::Paths {
            state: state.clone(),
            run: run.clone(),
            viewer_group: None,
        }))
    };
    let task = start();
    for _ in 0..100 {
        if control.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    room_ok(&call(&control, json!({"op": "room-create", "name": "keep"})).await);
    let m = format!("worker:{VM}");
    room_ok(
        &call(
            &control,
            json!({"op": "room-join", "name": "keep", "member": m, "post": ["question"], "wake": ["answer"]}),
        )
        .await,
    );
    room_ok(&call(&control, json!({"op": "room-create", "name": "gone"})).await);
    room_ok(&call(&control, json!({"op": "room-close", "name": "gone"})).await);
    let before = call(&control, json!({"op": "room-ls"})).await;
    task.abort();
    let _ = task.await;
    let task = start();
    for _ in 0..100 {
        if control.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let after = call(&control, json!({"op": "room-ls"})).await;
    assert_eq!(before, after);
    assert_eq!(after["rooms"].as_array().unwrap().len(), 2);
    assert_eq!(after["rooms"][0]["closed"], true);
    task.abort();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_viewer_lists_rooms_and_posts_in_them_as_the_human() {
    let (bus, lead) = room_bus("room-viewer").await;
    let viewer = bus.control.with_file_name(mime::VIEWER);
    let r = call(&viewer, json!({"op": "rooms"})).await;
    room_ok(&r);
    assert_eq!(r["rooms"][0]["name"], "ticket:t1");
    assert_eq!(r["rooms"][0]["closed"], false);
    assert_eq!(r["rooms"][0]["members"]["human"]["post"], json!(["answer"]));
    assert_eq!(
        r["rooms"],
        call(&bus.control, json!({"op": "room-ls"})).await["rooms"]
    );

    // A question from the worker, then the human's answer through the viewer,
    // claiming to be someone else, with `re`.
    let q = call(
        &bus.vm,
        json!({"op": "send", "type": "question", "to": "room:ticket:t1", "body": {"text": "q"}}),
    )
    .await;
    room_ok(&q);
    let sent = call(
        &viewer,
        json!({"op": "send", "type": "answer", "to": "room:ticket:t1", "as": "human",
               "re": q["id"], "body": {"text": "a"}}),
    )
    .await;
    room_ok(&sent);
    let line = records(&bus)
        .into_iter()
        .find(|l| l["id"] == sent["id"])
        .unwrap();
    assert_eq!(line["from"], "human");
    assert_eq!(line["via"], "viewer");
    assert_eq!(line["outcome"], "accepted");
    assert_eq!(line["re"], q["id"]);
    for sock in [&bus.vm, &lead] {
        let inbox = call(sock, json!({"op": "inbox"})).await;
        let got = inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == sent["id"])
            .unwrap_or_else(|| panic!("{inbox}"));
        assert_eq!(got["from"], "human");
        assert_eq!(got["re"], q["id"]);
    }
    // Another sender is refused, not taken.
    let r = call(
        &viewer,
        json!({"op": "send", "type": "answer", "to": "room:ticket:t1", "as": "system",
               "body": {"text": "a"}}),
    )
    .await;
    assert!(
        r["error"].as_str().unwrap().contains("as the human only"),
        "{r}"
    );

    // A type outside the human's post, a room it isn't in, a closed room.
    room_ok(&call(&bus.control, json!({"op": "room-create", "name": "other"})).await);
    let refused = |to: &'static str, type_: &'static str| {
        let viewer = viewer.clone();
        async move {
            call(
                &viewer,
                json!({"op": "send", "type": type_, "to": to, "body": {"text": "x"}}),
            )
            .await
        }
    };
    let r = refused("room:ticket:t1", "note").await;
    assert!(
        r["error"].as_str().unwrap().contains("may post: answer"),
        "{r}"
    );
    let r = refused("room:other", "answer").await;
    assert!(
        r["error"].as_str().unwrap().contains("isn't a member"),
        "{r}"
    );
    room_ok(
        &call(
            &bus.control,
            json!({"op": "room-close", "name": "ticket:t1"}),
        )
        .await,
    );
    let r = refused("room:ticket:t1", "answer").await;
    assert!(r["error"].as_str().unwrap().contains("closed"), "{r}");
    let n = records(&bus)
        .into_iter()
        .filter(|l| l["outcome"] == "refused" && l["via"] == "viewer")
        .count();
    assert_eq!(n, 4);

    // Direct sends still allow answer and note only, and `re` passes.
    let r = call(
        &viewer,
        json!({"op": "send", "type": "question", "to": VM, "body": {"text": "x"}}),
    )
    .await;
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("answer and note only"),
        "{r}"
    );
    let r = call(
        &viewer,
        json!({"op": "send", "type": "note", "to": VM, "re": q["id"], "body": {"text": "x"}}),
    )
    .await;
    room_ok(&r);
    let line = records(&bus)
        .into_iter()
        .find(|l| l["id"] == r["id"])
        .unwrap();
    assert_eq!(line["re"], q["id"]);
}
