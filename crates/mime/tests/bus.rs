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
        viewer_group: None,
    }));
    for _ in 0..100 {
        if control.exists() {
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
