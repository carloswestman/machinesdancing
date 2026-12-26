//! The web app against two hosts' barre (docs/design/pool.md, "barre, the
//! images and the web app"): the home host's viewer socket and another
//! host's, which is a socket too: the forwarder's (`barre-remote@.socket`).
//! Here a stand-in for the forwarder listens on it and passes each
//! connection to a second test barre's socket through the real
//! `barre viewer-proxy` code. The host test at the end runs the forwarder's
//! own `ssh` under `systemd-run`, with the unit's sandbox, to a test sshd.
//! The test binary is the proxy when `MD_FAKE_SSH_PROXY` is set (see
//! `proxy_main`), so nothing here names a path from the machine that built it.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use barre::record::Record;
use barre::serve::Log;
use barre::viewer::{self, Viewer};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use webapp::App;
use webapp::barres::Barres;
use webapp::guard::Guard;
use webapp::session::Sessions;
use webapp::upstream::Upstream;

// ---- The test binary as `barre viewer-proxy` ----

/// Runs before `main`: with `MD_FAKE_SSH_PROXY=SOCKET`, this process is the
/// proxy for that viewer socket, on its standard input and output, and the
/// test harness never starts (its own output would be in the way).
#[used]
#[unsafe(link_section = ".init_array")]
static PROXY_INIT: extern "C" fn() = proxy_main;

extern "C" fn proxy_main() {
    let Ok(socket) = std::env::var("MD_FAKE_SSH_PROXY") else {
        return;
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let r = rt.block_on(barre::viewer_proxy::proxy(
        Path::new(&socket),
        tokio::io::stdin(),
        tokio::io::stdout(),
    ));
    std::process::exit(i32::from(r.is_err()));
}

// ---- Two barres ----

fn lab(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("webapp-pool-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A barre's viewer on `dir/viewer.sock`, and the log that feeds it.
async fn barre(dir: &Path) -> (Log, PathBuf) {
    std::fs::create_dir_all(dir).unwrap();
    let v: Arc<Viewer> = Viewer::new(Record::open(&dir.join("record")));
    let log = v.log(Arc::new(|_| {}));
    let path = dir.join("viewer.sock");
    let group = rustix::process::getgid().as_raw();
    {
        let path = path.clone();
        tokio::spawn(async move { viewer::serve(v, &path, Some(group)).await });
    }
    while !path.exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    (log, path)
}

/// A stand-in for the forwarder: a socket at `path` whose every connection
/// is passed to the viewer socket `to`, as the forwarder's ssh passes it to
/// `barre viewer-proxy` on the far host. Stopping it removes the socket and
/// ends the connections, as the forwarder's socket going does.
struct Forwarder {
    path: PathBuf,
    to: PathBuf,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Forwarder {
    fn start(path: PathBuf, to: PathBuf) -> Forwarder {
        let mut f = Forwarder {
            path,
            to,
            task: None,
        };
        f.up();
        f
    }

    fn up(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let listener = UnixListener::bind(&self.path).unwrap();
        let to = self.to.clone();
        self.task = Some(tokio::spawn(async move {
            // Dropped with the task: the connections end when it is aborted.
            let mut conns = tokio::task::JoinSet::new();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let to = to.clone();
                conns.spawn(async move {
                    let (r, w) = stream.into_split();
                    let _ = barre::viewer_proxy::proxy(&to, r, w).await;
                });
            }
        }));
    }

    fn down(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A regisseur that lists two tickets' agents, one on each host, and holds
/// every stream open; mime holds streams open and has no records.
fn fake_tools(dir: &Path) -> (PathBuf, PathBuf) {
    let (reg, mime) = (dir.join("regisseur.sock"), dir.join("mime.sock"));
    for (path, is_reg) in [(&reg, true), (&mime, false)] {
        let listener = UnixListener::bind(path).unwrap();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let (r, mut w) = stream.into_split();
                    let mut r = BufReader::new(r);
                    let mut line = String::new();
                    r.read_line(&mut line).await.unwrap();
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let reply = match (is_reg, req["op"].as_str()) {
                        (true, Some("ls")) => json!({
                            "ok": true,
                            "tickets": [{"ticket": "t-a", "state": "in-flight", "agents": [
                                {"vm": "aaaaaaa1", "host": "home"}, {"vm": "bbbbbbb2", "host": "far"}]}],
                            "slots": {"max": null, "used": 2, "hosts": [
                                {"name": "home", "max": 4, "used": 1, "reachable": true},
                                {"name": "far", "max": 2, "used": 1, "reachable": true}]},
                        }),
                        // What names the VMs the instance owns.
                        (true, Some("events")) => json!({"ok": true, "events": [
                            {"id": "7ZZZZZZZZZZZZZZZZZZZZZZZZ1", "at": webapp::metrics::iso(webapp::metrics::now_ms()), "event": "agent.started", "ticket": "t-a", "vm": "aaaaaaa1"},
                            {"id": "7ZZZZZZZZZZZZZZZZZZZZZZZZ2", "at": webapp::metrics::iso(webapp::metrics::now_ms()), "event": "agent.started", "ticket": "t-a", "vm": "bbbbbbb2"}]}),
                        _ => json!({"ok": true, "events": [], "lines": []}),
                    };
                    w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
                    if req["op"] == "follow" {
                        let _ = r.read_line(&mut String::new()).await;
                    }
                });
            }
        });
    }
    (reg, mime)
}

struct Pool {
    addr: String,
    home: Log,
    far: Log,
    forwarder: Option<Forwarder>,
}

/// The app over a home barre and a far one behind a stand-in forwarder, with the
/// metrics' readers running, as `webapp serve` has them.
async fn start(name: &str) -> Pool {
    let dir = lab(name);
    let (home, home_sock) = barre(&dir.join("home")).await;
    let (far, far_sock) = barre(&dir.join("far")).await;
    let (reg, mime) = fake_tools(&dir);
    let forwarder = Forwarder::start(dir.join("far-forwarder.sock"), far_sock);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Arc::new(App {
        guard: Guard::new(addr, &["webapp.test".to_string()]),
        instances: vec![webapp::Instance::new("main", reg, mime)],
        barres: Barres::new(vec![
            ("home".into(), Upstream::new("barre", home_sock)),
            (
                "far".into(),
                Upstream::remote("barre", forwarder.path.clone()),
            ),
        ]),
        sessions: Sessions::new(webapp::session::TTL),
        assets: &[],
        retry: Duration::from_millis(50),
    });
    tokio::spawn(webapp::metrics::run(app.clone()));
    tokio::spawn(webapp::serve(listener, app));
    let p = Pool {
        addr: addr.to_string(),
        home,
        far,
        forwarder: Some(forwarder),
    };
    // A stream shows a VM's lines once the metrics have folded regisseur's
    // record of it (web-app.md, "The gap"): wait for that.
    for _ in 0..200 {
        let (_, m) = p.get("/api/metrics").await;
        if m["sources"]["regisseur"]["loaded"] == true {
            return p;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the metrics never read regisseur's record");
}

fn connect_line(vm: &str, name: &str) -> Value {
    json!({"event": "connect", "vm": vm, "name": name, "port": 443, "decision": "allow"})
}

impl Pool {
    async fn get(&self, path: &str) -> (u16, Value) {
        let mut s = TcpStream::connect(&self.addr).await.unwrap();
        s.write_all(
            format!(
                "GET {path} HTTP/1.1\r\nConnection: close\r\nHost: {}\r\n\r\n",
                self.addr
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).await.unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        // Not chunked: the app sends a length.
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// The `barre` events of the stream, as they come.
    async fn stream(&self, path: &str) -> BufReader<TcpStream> {
        let mut s = TcpStream::connect(&self.addr).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n", self.addr).as_bytes())
            .await
            .unwrap();
        BufReader::new(s)
    }

    /// The far host's line in the Dashboard's list.
    async fn far_barre(&self) -> Value {
        let (_, ls) = self.get("/api/tickets").await;
        let hosts = ls["slots"]["hosts"].as_array().unwrap().clone();
        hosts.into_iter().find(|h| h["name"] == "far").unwrap()["barre"].clone()
    }

    async fn far_barre_is(&self, reachable: bool) -> Value {
        for _ in 0..200 {
            let b = self.far_barre().await;
            if b["reachable"] == reachable {
                return b;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the far host never became reachable={reachable}");
    }
}

/// The next `barre` event of a stream: its data.
async fn next_barre(r: &mut BufReader<TcpStream>, what: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (mut name, mut data) = (String::new(), String::new());
        loop {
            let mut line = String::new();
            assert!(
                r.read_line(&mut line).await.unwrap() > 0,
                "the stream ended"
            );
            let line = line.trim_end();
            if let Some(n) = line.strip_prefix("event: ") {
                name = n.to_string();
            } else if let Some(d) = line.strip_prefix("data: ") {
                data = d.to_string();
            } else if line.is_empty() {
                if name == "barre" {
                    return serde_json::from_str::<Value>(&data).unwrap();
                }
                (name, data) = (String::new(), String::new());
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("a barre event in time: {what}"))
}

async fn pause() {
    tokio::time::sleep(Duration::from_millis(25)).await;
}

// ---- Tests ----

#[tokio::test(flavor = "multi_thread")]
async fn egress_merges_both_hosts_in_time_order_each_tagged() {
    let p = start("merge").await;
    for (log, vm, name) in [
        (&p.home, "aaaaaaa1", "one.io"),
        (&p.far, "bbbbbbb2", "two.io"),
        (&p.home, "aaaaaaa1", "three.io"),
        (&p.far, "bbbbbbb2", "four.io"),
    ] {
        log(connect_line(vm, name));
        pause().await;
    }
    let (status, r) = p.get("/api/egress").await;
    assert_eq!(status, 200);
    let lines = r["lines"].as_array().unwrap();
    let got: Vec<(&str, &str)> = lines
        .iter()
        .map(|l| {
            (
                l["name"].as_str().unwrap(),
                l["pool_host"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("one.io", "home"),
            ("two.io", "far"),
            ("three.io", "home"),
            ("four.io", "far")
        ]
    );
    // Barre's own `host` (what a VM asked for) is left alone.
    p.far.as_ref()(
        json!({"event": "connect", "vm": "bbbbbbb2", "dest": "1.2.3.4:80", "host": "asked.example", "decision": "allow"}),
    );
    let (_, r) = p.get("/api/egress?n=1").await;
    assert_eq!(r["lines"][0]["host"], "asked.example");
    assert_eq!(r["lines"][0]["pool_host"], "far");
}

#[tokio::test(flavor = "multi_thread")]
async fn egress_per_vm_finds_a_vm_on_the_second_host() {
    let p = start("per-vm").await;
    (p.home)(connect_line("aaaaaaa1", "one.io"));
    (p.far)(connect_line("bbbbbbb2", "two.io"));
    (p.far)(connect_line("bbbbbbb2", "two.io"));
    let (status, r) = p.get("/api/egress?vm=bbbbbbb2").await;
    assert_eq!(status, 200);
    let lines = r["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    assert!(
        lines
            .iter()
            .all(|l| l["pool_host"] == "far" && l["vm"] == "bbbbbbb2")
    );
    // Counted by endpoint, with the host each endpoint was reached from.
    let until = webapp::metrics::now_ms() + 60_000;
    let (status, c) = p
        .get(&format!(
            "/api/egress?since={}&until={until}&bucket=60000",
            until - 3_600_000
        ))
        .await;
    assert_eq!(status, 200);
    let hosts: Vec<(String, Value)> = c["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["key"].as_str().unwrap().to_string(), e["hosts"].clone()))
        .collect();
    assert_eq!(
        hosts,
        [
            ("one.io".to_string(), json!(["home"])),
            ("two.io".to_string(), json!(["far"]))
        ]
    );
    assert!(c["through"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_forwarder_marks_the_far_host_and_starting_it_brings_it_back() {
    let mut p = start("kill").await;
    (p.home)(connect_line("aaaaaaa1", "one.io"));
    (p.far)(connect_line("bbbbbbb2", "two.io"));
    let mut ev = p.stream("/api/stream").await;
    let mut seen = Vec::new();
    while seen.len() < 2 {
        let e = next_barre(&mut ev, "first two").await;
        seen.push(e["event"]["pool_host"].as_str().unwrap().to_string());
    }
    seen.sort();
    assert_eq!(seen, ["far", "home"]);
    let up = p.far_barre_is(true).await;
    assert!(up["since"].is_null());

    // The forwarder goes (its ssh would fail the same way), and the host
    // can't be reached.
    p.forwarder.as_mut().unwrap().down();
    let down = p.far_barre_is(false).await;
    assert!(
        down["since"].is_string(),
        "unreachable since a time: {down}"
    );
    let (_, ls) = p.get("/api/tickets").await;
    let home = &ls["slots"]["hosts"][0];
    assert_eq!(
        (home["name"].as_str(), home["barre"]["reachable"].as_bool()),
        (Some("home"), Some(true))
    );

    // The home host's lines go on; egress has what it has, with no error.
    (p.home)(connect_line("aaaaaaa1", "three.io"));
    let e = next_barre(&mut ev, "home line while far is down").await;
    assert_eq!(
        (
            e["event"]["name"].as_str(),
            e["event"]["pool_host"].as_str()
        ),
        (Some("three.io"), Some("home"))
    );
    let (status, r) = p.get("/api/egress").await;
    assert_eq!(status, 200);
    assert!(
        r["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["pool_host"] == "home")
    );
    let (status, _) = p.get("/api/metrics").await;
    assert_eq!(status, 200);

    // It comes back: the lines it made meanwhile arrive, and it is reachable.
    (p.far)(connect_line("bbbbbbb2", "four.io"));
    p.forwarder.as_mut().unwrap().up();
    let e = next_barre(&mut ev, "far line after reconnect").await;
    assert_eq!(
        (
            e["event"]["name"].as_str(),
            e["event"]["pool_host"].as_str()
        ),
        (Some("four.io"), Some("far"))
    );
    let back = p.far_barre_is(true).await;
    assert!(back["since"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_host_is_as_it_was() {
    let dir = lab("one");
    let (home, sock) = barre(&dir.join("home")).await;
    let (reg, mime) = fake_tools(&dir);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Arc::new(App {
        guard: Guard::new(addr, &[]),
        instances: vec![webapp::Instance::new("main", reg, mime)],
        barres: Barres::home_only(Upstream::new("barre", sock)),
        sessions: Sessions::new(webapp::session::TTL),
        assets: &[],
        retry: Duration::from_millis(50),
    });
    tokio::spawn(webapp::serve(listener, app));
    home(connect_line("aaaaaaa1", "one.io"));
    let p = Pool {
        addr: addr.to_string(),
        home,
        far: Arc::new(|_| {}),
        forwarder: None,
    };
    let (_, r) = p.get("/api/egress").await;
    assert_eq!(r["lines"].as_array().unwrap().len(), 1);
    assert!(
        r["lines"][0].get("pool_host").is_none(),
        "no tag with one host"
    );
    let (_, ls) = p.get("/api/tickets").await;
    assert!(ls["slots"]["hosts"][0].get("barre").is_none());
}

// ---- The forwarder's ssh, against a real sshd ----
//
// An unprivileged `sshd` on a high port, as the current user, whose one
// authorized key forces the command `barre viewer-proxy` (here this test
// binary, which is the proxy when `MD_FAKE_SSH_PROXY` is set), with `restrict`
// as the pool role writes it. The forwarder's `ssh` (the options of
// `barre-remote-HOST@.service`) runs under `systemd-run` with that unit's
// sandbox properties, to the host by *name* (`localhost`, resolved by ssh
// when it connects, as the sandbox has no IP filter). Run where sshd, ssh,
// ssh-keygen and a running systemd are (the host); elsewhere it says so and
// passes, unless MD_REQUIRE_SSHD=1.

/// The unit's sandbox, the file the pool role's service template includes.
const SANDBOX: &str = include_str!("../../../ansible/roles/pool/files/barre-remote-sandbox.conf");

fn tool(name: &str) -> Option<PathBuf> {
    [
        "/usr/sbin",
        "/usr/bin",
        "/usr/local/sbin",
        "/usr/local/bin",
        "/sbin",
        "/bin",
    ]
    .iter()
    .map(|d| Path::new(d).join(name))
    .find(|p| p.exists())
}

fn have_sshd() -> bool {
    let mut missing: Vec<&str> = ["sshd", "ssh", "ssh-keygen", "systemd-run"]
        .into_iter()
        .filter(|t| tool(t).is_none())
        .collect();
    if !Path::new("/run/systemd/system").exists() {
        missing.push("a running systemd");
    }
    if missing.is_empty() {
        return true;
    }
    assert!(
        std::env::var("MD_REQUIRE_SSHD").is_err(),
        "MD_REQUIRE_SSHD is set, and {missing:?} isn't here"
    );
    eprintln!("skipped: needs {missing:?}, which this machine doesn't have");
    false
}

struct Sshd {
    dir: PathBuf,
    port: u16,
    child: std::process::Child,
}

impl Sshd {
    fn start(name: &str, socket: &Path) -> Sshd {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let dir = lab(name);
        for f in ["host", "client", "other"] {
            let s = Command::new(tool("ssh-keygen").unwrap())
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(dir.join(f))
                .status()
                .unwrap();
            assert!(s.success());
        }
        let exe = std::env::current_exe().unwrap();
        let public = std::fs::read_to_string(dir.join("client.pub")).unwrap();
        std::fs::write(
            dir.join("authorized_keys"),
            format!(
                "restrict,command=\"MD_FAKE_SSH_PROXY={} {}\" {public}",
                socket.display(),
                exe.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(
            dir.join("authorized_keys"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(
            dir.join("sshd_config"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/host\nPidFile {d}/pid\n\
                 AuthorizedKeysFile {d}/authorized_keys\nStrictModes no\nUsePAM no\n\
                 PasswordAuthentication no\nKbdInteractiveAuthentication no\n\
                 PubkeyAuthentication yes\nLogLevel ERROR\nClientAliveInterval 1\nClientAliveCountMax 3\n",
                d = dir.display()
            ),
        )
        .unwrap();
        let child = Command::new(tool("sshd").unwrap())
            .arg("-D")
            .arg("-f")
            .arg(dir.join("sshd_config"))
            .process_group(0)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(std::time::Instant::now() < until, "sshd didn't listen");
            std::thread::sleep(Duration::from_millis(50));
        }
        Sshd { dir, port, child }
    }

    /// The forwarder's ssh, to `name`, with `pinned`'s host key (this sshd's
    /// own, or `other`'s to see a refusal), under systemd-run with the unit's
    /// sandbox. It sends `request` and returns the first line of the reply
    /// (`None` if there was none), with what systemd-run and ssh said on
    /// standard error.
    fn forward(&self, name: &str, pinned: &str, request: &Value) -> (Option<Value>, String) {
        use std::io::{BufRead, Write};
        use std::process::{Command, Stdio};
        let key = std::fs::read_to_string(self.dir.join(format!("{pinned}.pub"))).unwrap();
        let known = self.dir.join(format!("known_hosts_{pinned}"));
        // By name, as the pool role writes known_hosts (a port makes the [name]:port form).
        std::fs::write(&known, format!("[{name}]:{} {}\n", self.port, key.trim())).unwrap();
        let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout)
            .unwrap()
            .trim()
            .to_string();
        // The unit's own manager is the system's: root's, or through
        // `sudo -n` if that works. Otherwise the user's, which can't set the
        // capability properties (it has none to drop; the system unit applies them).
        let root = rustix::process::getuid().as_raw() == 0;
        let sudo = !root
            && Command::new("sudo")
                .args(["-n", "true"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
        let mut cmd = if sudo {
            let mut c = Command::new("sudo");
            c.args(["-n"]).arg(tool("systemd-run").unwrap());
            c
        } else {
            Command::new(tool("systemd-run").unwrap())
        };
        if !root && !sudo {
            cmd.arg("--user");
        }
        cmd.args(["--pipe", "--wait", "--collect"]);
        if sudo {
            cmd.arg("-p").arg(format!("User={user}"));
        }
        let user_manager = !root && !sudo;
        for line in SANDBOX.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if user_manager
                && (line.starts_with("CapabilityBoundingSet=")
                    || line.starts_with("AmbientCapabilities="))
            {
                continue;
            }
            cmd.arg("-p").arg(line);
        }
        let ssh = tool("ssh").unwrap();
        cmd.arg(ssh)
            .args(["-T", "-F", "/dev/null"])
            .args(["-o", "BatchMode=yes"])
            .arg("-o")
            .arg(format!("UserKnownHostsFile={}", known.display()))
            .args(["-o", "GlobalKnownHostsFile=/dev/null"])
            .args(["-o", "StrictHostKeyChecking=yes"])
            .args(["-o", "IdentitiesOnly=yes"])
            .arg("-i")
            .arg(self.dir.join("client"))
            .args(["-o", "ConnectTimeout=5"])
            .args(["-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3"])
            .args(["-p", &self.port.to_string()])
            .arg(format!("{user}@{name}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let _ = writeln!(stdin, "{request}");
        let mut reply = String::new();
        let n = std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut reply)
            .unwrap_or(0);
        drop(stdin);
        let _ = child.kill();
        let mut said = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut said);
        }
        let _ = child.wait();
        ((n > 0).then(|| serde_json::from_str(&reply).unwrap()), said)
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &format!("-{}", self.child.id())])
            .status();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_forwarders_ssh_under_its_sandbox_reaches_the_viewer_by_name_and_pins_the_host_key() {
    if !have_sshd() {
        return;
    }
    let dir = lab("sshd-barre");
    let (log, socket) = barre(&dir).await;
    log(connect_line("bbbbbbb2", "two.io"));
    let sshd = Sshd::start("sshd-viewer", &socket);

    // By name, resolved when ssh connects: a viewer answer.
    let name = "localhost";
    let (r, said) =
        tokio::task::block_in_place(|| sshd.forward(name, "host", &json!({"op": "recent"})));
    let r = r.unwrap_or_else(|| panic!("a reply through the forwarder's ssh; it said: {said}"));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["lines"][0]["name"], "two.io");

    // What the viewer refuses stays refused, through the same path.
    let (r, said) =
        tokio::task::block_in_place(|| sshd.forward(name, "host", &json!({"op": "allow"})));
    let r = r.unwrap_or_else(|| panic!("a refusal is still a reply; ssh said: {said}"));
    assert_eq!(r["ok"], false, "{r}");

    // The pinned key is another's: no trust on first use, no reply.
    let wrong =
        tokio::task::block_in_place(|| sshd.forward(name, "other", &json!({"op": "recent"})));
    assert!(wrong.0.is_none(), "a wrong host key is refused: {wrong:?}");
}
