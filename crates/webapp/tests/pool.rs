//! The web app against two hosts' barre (docs/design/pool.md, "barre, the
//! images and the web app"): the home host's viewer socket and another
//! host's, reached through `ssh`, which here is a script that runs the real
//! `barre viewer-proxy` code against a second test barre's socket. The test
//! binary is the proxy when `MD_FAKE_SSH_PROXY` is set (see `proxy_main`), so
//! nothing here names a path from the machine that built it.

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
use webapp::upstream::{Ssh, Upstream};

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

fn script(path: &Path, text: &str) {
    let aside = path.with_extension("new");
    std::fs::write(&aside, text).unwrap();
    std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(&aside, path).unwrap();
}

/// An `ssh` that ignores its options and runs the proxy for `socket`. It
/// notes its pid in `dir/pids`, and fails to connect (exit 255, as ssh does)
/// while `dir/down` exists.
fn fake_ssh(dir: &Path, socket: &Path) -> PathBuf {
    let path = dir.join("ssh");
    script(
        &path,
        &format!(
            r#"#!/bin/sh
if [ -e {d}/down ]; then
  echo "ssh: connect to host far port 22: Connection refused" >&2
  exit 255
fi
echo $$ >> {d}/pids
MD_FAKE_SSH_PROXY={s} exec {exe}
"#,
            d = dir.display(),
            s = socket.display(),
            exe = std::env::current_exe().unwrap().display()
        ),
    );
    path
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
    dir: PathBuf,
    home: Log,
    far: Log,
}

/// The app over a home barre and a far one behind the fake ssh, with the
/// metrics' readers running, as `webapp serve` has them.
async fn start(name: &str) -> Pool {
    let dir = lab(name);
    let (home, home_sock) = barre(&dir.join("home")).await;
    let (far, far_sock) = barre(&dir.join("far")).await;
    let (reg, mime) = fake_tools(&dir);
    let ssh = fake_ssh(&dir, &far_sock);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Arc::new(App {
        guard: Guard::new(addr, &["webapp.test".to_string()]),
        instances: vec![webapp::Instance::new("main", reg, mime)],
        barres: Barres::new(vec![
            ("home".into(), Upstream::new("barre", home_sock)),
            (
                "far".into(),
                Upstream::over_ssh(
                    "barre",
                    Ssh {
                        program: ssh.display().to_string(),
                        dest: "webapp@far".into(),
                        key: None,
                        known_hosts: None,
                        control_dir: None,
                    },
                ),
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
        dir,
        home,
        far,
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

    fn kill_ssh(&self) {
        let pids = std::fs::read_to_string(self.dir.join("pids")).unwrap_or_default();
        for pid in pids.lines().filter_map(|p| p.parse::<i32>().ok()) {
            if let Some(pid) = rustix::process::Pid::from_raw(pid) {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
            }
        }
        std::fs::write(self.dir.join("pids"), "").unwrap();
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
async fn losing_the_far_host_marks_it_and_the_home_hosts_lines_go_on() {
    let p = start("kill").await;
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

    // The link goes, and the host can't be reached again.
    std::fs::write(p.dir.join("down"), "").unwrap();
    p.kill_ssh();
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
    std::fs::remove_file(p.dir.join("down")).unwrap();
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
        dir,
        home,
        far: Arc::new(|_| {}),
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

// ---- Against a real sshd ----
//
// An unprivileged `sshd` on a high port, as the current user, whose one
// authorized key forces the command `barre viewer-proxy` (here this test
// binary, which is the proxy when `MD_FAKE_SSH_PROXY` is set), with `restrict`
// as the pool role writes it. Run where sshd, ssh and ssh-keygen are (the
// host); elsewhere it says so and passes, unless MD_REQUIRE_SSHD=1.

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
    let missing: Vec<&str> = ["sshd", "ssh", "ssh-keygen"]
        .into_iter()
        .filter(|t| tool(t).is_none())
        .collect();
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
    /// Marks the sessions this sshd's forced command starts, so they can be
    /// found by it among the host's other processes.
    marker: String,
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
        // A marker unique to this run, in the proxy's environment, for
        // finding its processes.
        let marker = format!("md-pool-test-{}-{name}", std::process::id());
        let exe = std::env::current_exe().unwrap();
        let public = std::fs::read_to_string(dir.join("client.pub")).unwrap();
        std::fs::write(
            dir.join("authorized_keys"),
            format!(
                "restrict,command=\"MD_POOL_MARKER={marker} MD_FAKE_SSH_PROXY={} {}\" {public}",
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
        Sshd {
            dir,
            port,
            child,
            marker,
        }
    }

    /// Pinned: this sshd's own host key, or `other`'s to see a refusal.
    fn upstream(&self, pinned: &str) -> Upstream {
        let key = std::fs::read_to_string(self.dir.join(format!("{pinned}.pub"))).unwrap();
        let known = self.dir.join(format!("known_hosts_{pinned}"));
        std::fs::write(
            &known,
            format!("[127.0.0.1]:{} {}\n", self.port, key.trim()),
        )
        .unwrap();
        // A control socket each: a connection pinned to one host key must not serve the other.
        let control = self.dir.join(format!("ctl-{pinned}"));
        std::fs::create_dir_all(&control).unwrap();
        let user = String::from_utf8(
            std::process::Command::new("id")
                .arg("-un")
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap();
        Upstream::over_ssh(
            "barre",
            Ssh {
                program: tool("ssh").unwrap().display().to_string(),
                dest: format!("ssh://{}@127.0.0.1:{}", user.trim(), self.port),
                key: Some(self.dir.join("client")),
                known_hosts: Some(known),
                control_dir: Some(control),
            },
        )
        .tagged("far")
    }

    /// The proxies this run's sshd started that are still there.
    fn proxies(&self) -> usize {
        // The marker is in each proxy's environment.
        let mut n = 0;
        if let Ok(rd) = std::fs::read_dir("/proc") {
            for e in rd.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .bytes()
                    .all(|b| b.is_ascii_digit())
                    && let Ok(env) = std::fs::read(e.path().join("environ"))
                    && env
                        .split(|b| *b == 0)
                        .any(|kv| kv == format!("MD_POOL_MARKER={}", self.marker).as_bytes())
                {
                    n += 1;
                }
            }
        }
        n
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
async fn over_a_real_sshd_the_forced_proxy_serves_the_viewer_and_a_wrong_host_key_is_refused() {
    if !have_sshd() {
        return;
    }
    let dir = lab("sshd-barre");
    let (log, socket) = barre(&dir).await;
    log(connect_line("bbbbbbb2", "two.io"));
    let sshd = Sshd::start("sshd-viewer", &socket);
    let up = sshd.upstream("host");

    // A request and its reply, tagged.
    let r = up
        .call(&json!({"op": "recent"}))
        .await
        .expect("recent over ssh");
    assert_eq!(r["lines"][0]["name"], "two.io");
    assert_eq!(r["lines"][0]["pool_host"], "far");
    // What the socket refuses stays refused, and is no outage.
    let e = up.call(&json!({"op": "allow"})).await.unwrap_err();
    assert!(matches!(e, webapp::upstream::Error::Refused(_)), "{e:?}");
    assert!(up.health.unreachable().is_none());

    // A follow is a session that stays: it gets the next line, and goes with
    // the connection's drop.
    let mut open = up.open(&json!({"op": "follow"})).await.unwrap();
    assert!(sshd.proxies() >= 1, "the session's proxy runs");
    log(connect_line("bbbbbbb2", "three.io"));
    let line = tokio::time::timeout(Duration::from_secs(10), open.lines.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(line["name"], "three.io");
    drop(open);
    for _ in 0..100 {
        if sshd.proxies() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(sshd.proxies(), 0, "dropping the follow ends its proxy");

    // The pinned key is another host's: no trust on first use, no connection.
    let wrong = sshd.upstream("other");
    let e = wrong.call(&json!({"op": "recent"})).await.unwrap_err();
    assert!(
        matches!(e, webapp::upstream::Error::Unavailable(_)),
        "{e:?}"
    );
    assert!(wrong.health.unreachable().is_some());
}
