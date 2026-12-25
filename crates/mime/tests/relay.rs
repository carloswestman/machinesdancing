//! The relay, on one machine standing in for two hosts: `mime serve` (a child
//! process) is the home host; `mime relay-serve` runs as a child of a fake
//! `ssh`, so its standard input and output are the link; `mime relay` runs in
//! the test process as the VM's host; the VMs' vsock is a Unix socket.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use mime::proto::{Channel, Config, Request};
use serde_json::{Value, json};

const B_VM: &str = "b0b0b0b0";
const NAME: &str = "inst";

struct Home {
    dir: PathBuf,
    child: Child,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Ok(pid) = std::fs::read_to_string(self.dir.join("ssh.pid")) {
            let _ = Command::new("kill").arg(pid.trim()).status();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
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
    fn start(&mut self) {
        let (state, run) = (self.dir.join("state"), self.run().join(NAME));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(&run).unwrap();
        self.child = Command::new(env!("CARGO_BIN_EXE_mime"))
            .args(["serve", "--home-host", "home", "--state"])
            .arg(&state)
            .arg("--run")
            .arg(&run)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..500 {
            if self.control().exists() && self.relay_sock().exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("mime serve didn't start");
    }
    fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(self.control());
        let _ = std::fs::remove_file(self.relay_sock());
        self.start();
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

fn home(name: &str) -> Home {
    let dir = std::env::temp_dir().join(format!("mime-relay-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let child = Command::new("true").spawn().unwrap();
    let mut h = Home { dir, child };
    h.start();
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

/// A relay for `host`, in this process, whose "ssh" runs `relay-serve` here.
struct Remote {
    dir: PathBuf,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Remote {
    fn control(&self) -> PathBuf {
        self.dir.join("run").join(NAME).join(mime::CONTROL)
    }
    fn vm_sock(&self, vm: &str) -> PathBuf {
        self.dir.join(format!("{vm}.sock"))
    }
}

async fn remote(h: &Home, host: &str) -> Remote {
    let dir = h.dir.join(format!("remote-{host}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ssh = dir.join("ssh");
    std::fs::write(
        &ssh,
        format!(
            "#!/bin/sh\necho $$ > {pid}\nexec {mime} relay-serve --instance {NAME} --host {host} --run {run}\n",
            pid = h.dir.join("ssh.pid").display(),
            mime = env!("CARGO_BIN_EXE_mime"),
            run = h.run().display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let opts = mime::relay::Options {
        instance: NAME.into(),
        to: "mime-relay@home".into(),
        key: None,
        ssh: ssh.to_string_lossy().into_owned(),
        ssh_options: Vec::new(),
        run: dir.join("run").join(NAME),
    };
    let task = tokio::spawn(mime::relay::relay(opts));
    let r = Remote { dir, task };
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
    let h = home("ok");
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
    let h = home("wrong");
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
    let h = home("none");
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
    let h = home("sock");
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
    let h = home("kill");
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
    let pid = std::fs::read_to_string(h.dir.join("ssh.pid")).unwrap();
    assert!(
        Command::new("kill")
            .arg(pid.trim())
            .status()
            .unwrap()
            .success()
    );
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
    let mut h = home("restart");
    attach_remote(&h, B_VM, "b");
    attach_remote(&h, "b0b0b0b1", "b");
    h.restart();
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
    h.restart();
    let ls = control(&h, json!({"op": "ls"}));
    assert_eq!(ls["vms"].as_array().unwrap().len(), 1, "{ls}");
}

#[tokio::test(flavor = "multi_thread")]
async fn line_and_connection_limits_hold_over_the_relay() {
    let h = home("limits");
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

    // relay-serve on its own, as a child: a long data frame, and the cap.
    let mut child = tokio_child(&h);
    let long = "x".repeat(mime::proto::VM_LINE_LIMIT + 1);
    child.send(json!({"op": "open", "conn": 1, "vm": B_VM}));
    child.send(json!({"op": "data", "conn": 1, "line": long}));
    let f = child.recv();
    assert_eq!(f["op"], "data");
    assert!(f["line"].as_str().unwrap().contains("too long"), "{f}");
    assert_eq!(child.recv()["op"], "close");

    for conn in 10..10 + mime::RELAY_CONNS_PER_VM as u64 {
        child.send(json!({"op": "open", "conn": conn, "vm": B_VM}));
        child.send(json!({"op": "data", "conn": conn, "line": json!({"op": "wait"}).to_string()}));
    }
    std::thread::sleep(Duration::from_millis(500));
    child.send(json!({"op": "open", "conn": 99, "vm": B_VM}));
    let f = child.recv();
    assert_eq!(
        (f["op"].as_str(), f["conn"].as_u64()),
        (Some("data"), Some(99)),
        "{f}"
    );
    assert!(f["line"].as_str().unwrap().contains("most"), "{f}");
    assert_eq!(child.recv()["op"], "close");
    // Closing one makes room.
    child.send(json!({"op": "close", "conn": 10}));
    std::thread::sleep(Duration::from_millis(300));
    child.send(json!({"op": "open", "conn": 100, "vm": B_VM}));
    child.send(json!({"op": "data", "conn": 100, "line": json!({"op": "types"}).to_string()}));
    let f = child.recv();
    assert_eq!(f["conn"], 100, "{f}");
    assert!(f["line"].as_str().unwrap().contains("\"ok\":true"), "{f}");
}

struct Serve {
    child: Child,
    out: BufReader<std::process::ChildStdout>,
}

impl Serve {
    fn send(&mut self, v: Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }
    fn recv(&mut self) -> Value {
        let mut l = String::new();
        self.out.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("{e}: {l:?}"))
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn tokio_child(h: &Home) -> Serve {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mime"))
        .args(["relay-serve", "--instance", NAME, "--host", "b", "--run"])
        .arg(h.run())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    Serve { child, out }
}

#[tokio::test(flavor = "multi_thread")]
async fn relay_serve_exits_when_its_input_closes() {
    let h = home("exit");
    let mut s = tokio_child(&h);
    s.child.stdin.take();
    for _ in 0..100 {
        if s.child.try_wait().unwrap().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("relay-serve didn't exit");
}
