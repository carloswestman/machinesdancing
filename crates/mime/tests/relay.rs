//! The relay, on one machine standing in for two hosts, all in the test
//! process (so the tests run on the host runner, with no binary beside them):
//! `mime serve` is the home host; `relay-serve` runs on one end of an
//! in-memory stream standing in for the SSH link; `mime relay` runs on the
//! other, as the VM's host; the VMs' vsock is a Unix socket.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mime::proto::{Channel, Config, Request};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

const B_VM: &str = "b0b0b0b0";
const NAME: &str = "inst";

struct Home {
    dir: PathBuf,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Drop for Home {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn spawn_serve(dir: &Path) -> tokio::task::JoinHandle<std::io::Result<()>> {
    let (state, run) = (dir.join("state"), dir.join("run").join(NAME));
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    tokio::spawn(mime::serve::serve_with(
        mime::serve::Paths {
            state,
            run,
            viewer_group: None,
        },
        mime::serve::Options {
            relay_group: None,
            home_host: Some("home".into()),
        },
    ))
}

impl Home {
    fn run(&self) -> PathBuf {
        self.dir.join("run")
    }
    fn control(&self) -> PathBuf {
        self.run().join(NAME).join(mime::CONTROL)
    }
    fn relay_sock(&self) -> PathBuf {
        self.run().join(NAME).join(mime::RELAY)
    }
    async fn ready(&self) {
        for _ in 0..500 {
            if self.control().exists() && self.relay_sock().exists() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("mime serve didn't start");
    }
    /// Stops the service and starts it again on the same directories.
    async fn restart(&mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
        let _ = std::fs::remove_file(self.control());
        let _ = std::fs::remove_file(self.relay_sock());
        self.task = spawn_serve(&self.dir);
        self.ready().await;
    }
    fn records(&self) -> Vec<Value> {
        let mut lines = Vec::new();
        let Ok(dir) = std::fs::read_dir(self.dir.join("state/record")) else {
            return lines;
        };
        for e in dir {
            for l in std::fs::read_to_string(e.unwrap().path()).unwrap().lines() {
                lines.push(serde_json::from_str(l).unwrap());
            }
        }
        lines
    }
}

async fn home(name: &str) -> Home {
    let dir = std::env::temp_dir().join(format!("mime-relay-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let h = Home {
        task: spawn_serve(&dir),
        dir,
    };
    h.ready().await;
    h
}

fn config() -> Config {
    let t = json!({"type": "object", "required": ["text"]});
    Config {
        role: "worker".into(),
        closed: Default::default(),
        types: [
            ("question".to_string(), t.clone()),
            ("answer".to_string(), t),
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
                types: vec!["answer".into()],
            },
        ],
    }
}

/// One request line and the response line, if one came, on a Unix socket.
fn call_with(path: &Path, req: &Value, fd: Option<std::os::fd::BorrowedFd<'_>>) -> Option<Value> {
    let stream = UnixStream::connect(path).ok()?;
    let mut line = serde_json::to_vec(req).unwrap();
    line.push(b'\n');
    mime::fd::send_with_fd(&stream, &line, fd).ok()?;
    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response).ok()?;
    serde_json::from_str(&response).ok()
}

fn control(h: &Home, req: Value) -> Value {
    call_with(&h.control(), &req, None).unwrap()
}

fn attach_remote(h: &Home, vm: &str, host: &str) -> Value {
    let req = serde_json::to_value(Request::AttachRemote {
        vm: vm.into(),
        host: host.into(),
        config: config(),
    })
    .unwrap();
    control(h, req)
}

/// A relay for `host`, in this process, whose link is an in-memory stream to
/// a `relay-serve` for that host.
struct Remote {
    dir: PathBuf,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    /// The `relay-serve` at the other end of the current link.
    serve: Arc<Mutex<Option<tokio::task::AbortHandle>>>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(s) = self.serve.lock().unwrap().take() {
            s.abort();
        }
    }
}

impl Remote {
    fn control(&self) -> PathBuf {
        self.dir.join("run").join(NAME).join(mime::CONTROL)
    }
    fn vm_sock(&self, vm: &str) -> PathBuf {
        self.dir.join(format!("{vm}.sock"))
    }
    /// Kills the link: its far end goes, as if ssh had died.
    fn kill_link(&self) {
        self.serve.lock().unwrap().take().unwrap().abort();
    }
}

async fn remote(h: &Home, host: &str) -> Remote {
    let dir = h.dir.join(format!("remote-{host}"));
    std::fs::create_dir_all(&dir).unwrap();
    let serve: Arc<Mutex<Option<tokio::task::AbortHandle>>> = Arc::default();
    let connect: mime::relay::Connect = {
        let (serve, host, sock) = (serve.clone(), host.to_string(), h.relay_sock());
        Arc::new(move || {
            let (serve, host, sock) = (serve.clone(), host.clone(), sock.clone());
            Box::pin(async move {
                let (near, far) = tokio::io::duplex(1 << 20);
                let (read, write) = tokio::io::split(near);
                let (far_read, far_write) = tokio::io::split(far);
                let task = tokio::spawn(mime::relay::relay_serve(far_read, far_write, sock, host));
                *serve.lock().unwrap() = Some(task.abort_handle());
                Ok(mime::relay::Transport {
                    read: Box::new(read),
                    write: Box::new(write),
                    guard: Box::new(()),
                })
            })
        })
    };
    let opts = mime::relay::Options {
        connect: Some(connect),
        instance: NAME.into(),
        to: "mime-relay@home".into(),
        key: None,
        ssh: String::new(),
        ssh_options: Vec::new(),
        run: dir.join("run").join(NAME),
    };
    let task = tokio::spawn(mime::relay::relay(opts));
    let r = Remote { dir, task, serve };
    for _ in 0..500 {
        if r.control().exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    r
}

/// Binds a VM's socket and hands it to the relay, as `mime attach --relay`.
fn attach_to_relay(r: &Remote, vm: &str) {
    let path = r.vm_sock(vm);
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let req = serde_json::to_value(Request::Attach {
        vm: vm.into(),
        config: config(),
    })
    .unwrap();
    let r = call_with(&r.control(), &req, Some(listener.as_fd())).unwrap();
    assert_eq!(r, json!({"ok": true}));
}

async fn vm(path: &Path, req: Value) -> Option<Value> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || call_with(&path, &req, None))
        .await
        .unwrap()
}

async fn wait_link(r: &Remote, vm_id: &str) {
    let sock = r.vm_sock(vm_id);
    for _ in 0..200 {
        let resp = vm(&sock, json!({"op": "types"})).await;
        if resp.is_some_and(|v| {
            v["ok"] == true || v["error"].as_str().is_some_and(|e| !e.contains("link"))
        }) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the link never came up");
}

fn question() -> Value {
    json!({"op": "send", "type": "question", "to": "human", "body": {"text": "Which?"}})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vm_on_another_host_sends_and_receives_through_its_relay() {
    let h = home("ok").await;
    assert_eq!(attach_remote(&h, B_VM, "b")["ok"], true);
    let ls = control(&h, json!({"op": "ls"}));
    assert_eq!(ls["vms"][0]["host"], "b", "{ls}");
    assert_eq!(ls["home"], "home");
    let r = remote(&h, "b").await;
    attach_to_relay(&r, B_VM);
    wait_link(&r, B_VM).await;

    let sent = vm(&r.vm_sock(B_VM), question()).await.unwrap();
    assert_eq!(sent["ok"], true, "{sent}");
    let inbox = control(&h, json!({"op": "inbox"}));
    assert_eq!(inbox["messages"][0]["from"], format!("worker:{B_VM}"));
    assert_eq!(inbox["messages"][0]["body"]["text"], "Which?");
    let rec: Vec<_> = h
        .records()
        .into_iter()
        .filter(|l| l["type"] == "question")
        .collect();
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0]["outcome"], "accepted");

    // The answer comes back to it, over the relay.
    let a = control(
        &h,
        json!({"op": "send", "type": "answer", "to": B_VM, "body": {"text": "This"}}),
    );
    assert_eq!(a["ok"], true, "{a}");
    let got = vm(&r.vm_sock(B_VM), json!({"op": "inbox"})).await.unwrap();
    assert_eq!(got["messages"][0]["body"]["text"], "This", "{got}");

    // What a VM may not do, it still may not: speak for another, or admin.
    let r2 = vm(&r.vm_sock(B_VM), json!({"op": "log"})).await.unwrap();
    assert_eq!(r2["ok"], false);
    // A refused send is recorded, as for a local VM.
    let bad = vm(
        &r.vm_sock(B_VM),
        json!({"op": "send", "type": "answer", "to": "human", "body": {"text": "x"}}),
    )
    .await
    .unwrap();
    assert_eq!(bad["ok"], false);
    assert!(h.records().iter().any(|l| l["outcome"] == "refused"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relay_for_another_host_is_refused_and_recorded() {
    let h = home("wrong").await;
    attach_remote(&h, B_VM, "b");
    let c = remote(&h, "c").await;
    attach_to_relay(&c, B_VM);
    wait_link(&c, B_VM).await;
    let r = vm(&c.vm_sock(B_VM), question()).await.unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(control(&h, json!({"op": "inbox"}))["messages"], json!([]));
    let rec = h.records();
    // The link check's `types` was refused too, and recorded the same.
    assert!(
        !rec.is_empty() && rec.iter().all(|l| l["type"] == "open"),
        "{rec:?}"
    );
    for l in &rec {
        assert_eq!(l["outcome"], "refused");
        assert_eq!(l["host"], "c");
        assert_eq!(l["body"]["vm"], B_VM);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vm_not_attached_is_refused() {
    let h = home("none").await;
    let b = remote(&h, "b").await;
    attach_to_relay(&b, "dead0000");
    wait_link(&b, "dead0000").await;
    let r = vm(&b.vm_sock("dead0000"), question()).await.unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(control(&h, json!({"op": "inbox"}))["messages"], json!([]));
    assert!(h.records().iter().all(|l| l["outcome"] == "refused"));
    // A VM attached here, not on the host, isn't the host's to speak for.
    let local = h.dir.join("local.sock");
    let l = UnixListener::bind(&local).unwrap();
    let req = serde_json::to_value(Request::Attach {
        vm: "10ca1000".into(),
        config: config(),
    })
    .unwrap();
    assert_eq!(
        call_with(&h.control(), &req, Some(l.as_fd())).unwrap()["ok"],
        true
    );
    attach_to_relay(&b, "10ca1000");
    let r = vm(&b.vm_sock("10ca1000"), question()).await.unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(control(&h, json!({"op": "inbox"}))["messages"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_relay_socket_takes_open_and_nothing_else() {
    let h = home("sock").await;
    attach_remote(&h, B_VM, "b");
    for req in [
        json!({"op": "log"}),
        json!({"op": "ls"}),
        json!({"op": "types"}),
        json!({"op": "inbox", "for": "human"}),
        json!({"op": "follow"}),
        json!({"op": "ack", "upto": "x"}),
        json!({"op": "detach", "vm": B_VM}),
        question(),
        json!({"op": "attach", "vm": "aaaa", "config": {"role": "w", "types": {}, "channels": []}}),
        json!({"op": "attach-remote", "vm": "aaaa", "host": "b", "config": {"role": "w", "types": {}, "channels": []}}),
        json!({"op": "send", "type": "answer", "to": "human", "as": "human", "body": {"text": "x"}}),
        json!({"op": "open", "vm": "nothere", "host": "b"}),
        json!({"op": "open", "vm": B_VM, "host": "nope"}),
    ] {
        let r = call_with(&h.relay_sock(), &req, None).unwrap();
        assert_eq!(r["ok"], false, "{req} -> {r}");
    }
    // Still attached, nothing sent.
    assert_eq!(
        control(&h, json!({"op": "ls"}))["vms"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(control(&h, json!({"op": "inbox"}))["messages"], json!([]));
    // Open itself is refused on the control socket and the VM's.
    let r = control(&h, json!({"op": "open", "vm": B_VM, "host": "b"}));
    assert_eq!(r["ok"], false);

    // The per-VM cap holds at mime, whoever opens.
    let mut held = Vec::new();
    for _ in 0..mime::RELAY_CONNS_PER_VM {
        let s = UnixStream::connect(h.relay_sock()).unwrap();
        let mut line = serde_json::to_vec(&json!({"op": "open", "vm": B_VM, "host": "b"})).unwrap();
        line.push(b'\n');
        (&s).write_all(&line).unwrap();
        let mut rd = BufReader::new(s);
        let mut ack = String::new();
        rd.read_line(&mut ack).unwrap();
        assert!(ack.contains("true"), "{ack}");
        held.push(rd);
    }
    let r = call_with(
        &h.relay_sock(),
        &json!({"op": "open", "vm": B_VM, "host": "b"}),
        None,
    )
    .unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("most"), "{r}");
    drop(held);
}

#[tokio::test(flavor = "multi_thread")]
async fn killing_the_link_drops_connections_and_the_relay_reconnects() {
    let h = home("kill").await;
    attach_remote(&h, B_VM, "b");
    let r = remote(&h, "b").await;
    attach_to_relay(&r, B_VM);
    wait_link(&r, B_VM).await;
    assert_eq!(vm(&r.vm_sock(B_VM), question()).await.unwrap()["ok"], true);

    // A connection waiting for a message, when the link goes.
    let sock = r.vm_sock(B_VM);
    let waiting = tokio::task::spawn_blocking(move || {
        call_with(&sock, &json!({"op": "wait", "after": "zzzz"}), None)
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    r.kill_link();
    assert_eq!(waiting.await.unwrap(), None, "dropped, with no answer");

    // The next send goes through, once it's back.
    let mut ok = false;
    for _ in 0..100 {
        if vm(&r.vm_sock(B_VM), question())
            .await
            .is_some_and(|v| v["ok"] == true)
        {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ok, "never reconnected");
    let n = control(&h, json!({"op": "inbox"}))["messages"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(n, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_attachments_survive_a_restart_and_detach_removes_them() {
    let mut h = home("restart").await;
    attach_remote(&h, B_VM, "b");
    attach_remote(&h, "b0b0b0b1", "b");
    h.restart().await;
    let ls = control(&h, json!({"op": "ls"}));
    assert_eq!(ls["vms"].as_array().unwrap().len(), 2, "{ls}");
    assert_eq!(ls["vms"][0]["host"], "b");
    let r = remote(&h, "b").await;
    attach_to_relay(&r, B_VM);
    wait_link(&r, B_VM).await;
    assert_eq!(vm(&r.vm_sock(B_VM), question()).await.unwrap()["ok"], true);
    assert_eq!(
        control(&h, json!({"op": "detach", "vm": B_VM}))["attached"],
        true
    );
    h.restart().await;
    let ls = control(&h, json!({"op": "ls"}));
    assert_eq!(ls["vms"].as_array().unwrap().len(), 1, "{ls}");
}

#[tokio::test(flavor = "multi_thread")]
async fn line_and_connection_limits_hold_over_the_relay() {
    let h = home("limits").await;
    attach_remote(&h, B_VM, "b");
    let r = remote(&h, "b").await;
    attach_to_relay(&r, B_VM);
    wait_link(&r, B_VM).await;
    // A line past the limit: refused with a reason, not delivered.
    let big = json!({"op": "send", "type": "question", "to": "human",
        "body": {"text": "x".repeat(mime::proto::VM_LINE_LIMIT)}});
    let resp = vm(&r.vm_sock(B_VM), big).await;
    assert!(resp.is_none_or(|v| v["ok"] == false));
    assert_eq!(control(&h, json!({"op": "inbox"}))["messages"], json!([]));

    // relay-serve on its own, over a stream: a long data frame, and the cap.
    let mut f = Frames::new(&h);
    let long = "x".repeat(mime::proto::VM_LINE_LIMIT + 1);
    f.send(json!({"op": "open", "conn": 1, "vm": B_VM})).await;
    f.send(json!({"op": "data", "conn": 1, "line": long})).await;
    let got = f.recv().await;
    assert_eq!(got["op"], "data");
    assert!(got["line"].as_str().unwrap().contains("too long"), "{got}");
    assert_eq!(f.recv().await["op"], "close");

    // One request line per connection: a second ends it.
    f.send(json!({"op": "open", "conn": 2, "vm": B_VM})).await;
    let wait = json!({"op": "wait"}).to_string();
    f.send(json!({"op": "data", "conn": 2, "line": wait})).await;
    f.send(json!({"op": "data", "conn": 2, "line": wait})).await;
    let got = f.recv().await;
    assert_eq!(got["conn"], 2);
    assert!(
        got["line"].as_str().unwrap().contains("one request"),
        "{got}"
    );
    assert_eq!(f.recv().await["op"], "close");

    for conn in 10..10 + mime::RELAY_CONNS_PER_VM as u64 {
        f.send(json!({"op": "open", "conn": conn, "vm": B_VM}))
            .await;
        f.send(json!({"op": "data", "conn": conn, "line": wait}))
            .await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    f.send(json!({"op": "open", "conn": 99, "vm": B_VM})).await;
    let got = f.recv().await;
    assert_eq!(
        (got["op"].as_str(), got["conn"].as_u64()),
        (Some("data"), Some(99)),
        "{got}"
    );
    assert!(got["line"].as_str().unwrap().contains("most"), "{got}");
    assert_eq!(f.recv().await["op"], "close");
    // Closing one makes room.
    f.send(json!({"op": "close", "conn": 10})).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    f.send(json!({"op": "open", "conn": 100, "vm": B_VM})).await;
    f.send(json!({"op": "data", "conn": 100, "line": json!({"op": "types"}).to_string()}))
        .await;
    let got = f.recv().await;
    assert_eq!(got["conn"], 100, "{got}");
    assert!(
        got["line"].as_str().unwrap().contains("\"ok\":true"),
        "{got}"
    );
}

/// The frames of a `relay-serve` for host b, over a stream.
struct Frames {
    w: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    r: tokio::io::BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Frames {
    fn new(h: &Home) -> Frames {
        let (near, far) = tokio::io::duplex(1 << 20);
        let (r, w) = tokio::io::split(near);
        let (fr, fw) = tokio::io::split(far);
        let task = tokio::spawn(mime::relay::relay_serve(fr, fw, h.relay_sock(), "b".into()));
        Frames {
            w,
            r: tokio::io::BufReader::new(r),
            task,
        }
    }
    async fn send(&mut self, v: Value) {
        self.w.write_all(format!("{v}\n").as_bytes()).await.unwrap();
    }
    async fn recv(&mut self) -> Value {
        let mut l = String::new();
        tokio::time::timeout(Duration::from_secs(10), self.r.read_line(&mut l))
            .await
            .expect("no frame")
            .unwrap();
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("{e}: {l:?}"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn relay_serve_ends_its_connections_when_its_input_closes() {
    let h = home("exit").await;
    attach_remote(&h, B_VM, "b");
    let mut f = Frames::new(&h);
    f.send(json!({"op": "open", "conn": 1, "vm": B_VM})).await;
    f.send(json!({"op": "data", "conn": 1, "line": json!({"op": "wait"}).to_string()}))
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    f.w.shutdown().await.unwrap();
    let r = tokio::time::timeout(Duration::from_secs(5), f.task).await;
    assert!(r.is_ok(), "relay-serve didn't end");
}

/// `--home-host` and an attach naming the same host: the VM is the service's
/// own, bound here, not remote.
#[tokio::test(flavor = "multi_thread")]
async fn the_home_hosts_name_makes_an_attach_local() {
    let h = home("homename").await;
    let control = h.control();
    let (is_home, other) = tokio::task::spawn_blocking(move || {
        (
            mime::client::is_home(&control, "home").unwrap(),
            mime::client::is_home(&control, "b").unwrap(),
        )
    })
    .await
    .unwrap();
    assert!(is_home && !other);
}

/// The VM is the untrusted party at the relay: past the cap, it's refused
/// there, before anything crosses the link.
#[tokio::test(flavor = "multi_thread")]
async fn the_relay_caps_a_vms_connections_itself() {
    let h = home("relaycap").await;
    attach_remote(&h, B_VM, "b");
    let r = remote(&h, "b").await;
    attach_to_relay(&r, B_VM);
    wait_link(&r, B_VM).await;
    let mut held = Vec::new();
    for _ in 0..mime::RELAY_CONNS_PER_VM {
        let s = UnixStream::connect(r.vm_sock(B_VM)).unwrap();
        (&s).write_all(b"{\"op\":\"wait\"}\n").unwrap();
        held.push(s);
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let resp = vm(&r.vm_sock(B_VM), json!({"op": "types"})).await.unwrap();
    assert_eq!(resp["ok"], false, "{resp}");
    assert!(resp["error"].as_str().unwrap().contains("most"), "{resp}");
    drop(held);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        vm(&r.vm_sock(B_VM), json!({"op": "types"})).await.unwrap()["ok"],
        true
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_to_a_room_from_a_relayed_vm_arrives() {
    let h = home("room").await;
    assert_eq!(attach_remote(&h, B_VM, "b")["ok"], true);
    let r = remote(&h, "b").await;
    attach_to_relay(&r, B_VM);
    wait_link(&r, B_VM).await;
    for req in [
        json!({"op": "room-create", "name": "ticket:x"}),
        json!({"op": "room-join", "name": "ticket:x", "member": format!("worker:{B_VM}"), "post": ["question"]}),
        json!({"op": "room-join", "name": "ticket:x", "member": "human", "read": true, "wake": ["question"]}),
    ] {
        assert_eq!(control(&h, req)["ok"], true);
    }
    let sent = vm(
        &r.vm_sock(B_VM),
        json!({"op": "send", "type": "question", "to": "room:ticket:x", "body": {"text": "Which?"}}),
    )
    .await
    .unwrap();
    assert_eq!(sent["ok"], true, "{sent}");
    let inbox = control(&h, json!({"op": "inbox"}));
    assert_eq!(inbox["messages"][0]["to"], "room:ticket:x", "{inbox}");
    assert_eq!(inbox["messages"][0]["wake"], true);
    assert_eq!(inbox["messages"][0]["from"], format!("worker:{B_VM}"));
}
