//! regisseur's remote `Host` (docs/design/pool.md, "regisseur reaches a host
//! the way it reaches its own"): the quoting of the far side's shell line,
//! standard input, exit 255 as "unreachable", the call timeout, the
//! multiplexed connection, and `agent-credentials --to`.
//!
//! Two kinds of test:
//! - against a fake `ssh` (a script that runs the command line through `sh
//!   -c` as sshd does): always run;
//! - against a real, unprivileged `sshd` on a high port, run as the current
//!   user with a fake `sudo` that records its argv: run where `sshd`,
//!   `ssh` and `ssh-keygen` exist (the host). Where they don't they say so
//!   and pass, unless MD_REQUIRE_SSHD=1, which makes missing ones fail.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use regisseur::host::{self, Host, Ssh};

fn lab(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rgs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("calls")).unwrap();
    d
}

fn script(path: &Path, text: &str) {
    // Written aside and renamed: a script exec'd right after being written can
    // meet ETXTBSY while another test thread forks.
    let aside = path.with_extension("new");
    std::fs::write(&aside, text).unwrap();
    std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(&aside, path).unwrap();
}

/// The far side's `sudo -n CMD...`: records what it was given, one file per
/// call (the connection it came over, then each argument ended by a NUL), and
/// answers the few commands the tests make.
fn fake_sudo(dir: &Path) -> PathBuf {
    let path = dir.join("sudo");
    script(
        &path,
        &format!(
            r#"#!/bin/bash
d={}
shift
f=$(mktemp "$d/calls/XXXXXX")
{{ printf '%s\n' "$SSH_CLIENT"; for a in "$@"; do printf '%s\0' "$a"; done; }} > "$f"
case "$1" in
  */jete)
    if [ "$2" = exec ]; then
      # Really runs what it was given, with the turn's pid file moved to the lab.
      args=()
      for a in "${{@:5}}"; do args+=("${{a//\/run\/agent-turn.pid/$d/agent-turn.pid}}"); done
      exec "${{args[@]}}"
    fi
    echo '{{"max_vms":3,"running":1,"vms":[{{"id":"aaaa0000","state":"running"}}]}}' ;;
  cat-it) cat ;;
  hang) sleep 60 ;;
  exit-7) exit 7 ;;
esac
"#,
            dir.display()
        ),
    );
    path
}

/// What the fake sudo was given, call by call, oldest first: the connection
/// and the argv.
fn calls(dir: &Path) -> Vec<(String, Vec<String>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir.join("calls"))
        .unwrap()
        .map(|e| e.unwrap())
        .collect();
    files.sort_by_key(|e| e.metadata().unwrap().modified().unwrap());
    files
        .iter()
        .map(|e| {
            let text = std::fs::read(e.path()).unwrap();
            let text = String::from_utf8(text).unwrap();
            let (client, rest) = text.split_once('\n').unwrap();
            let args = rest
                .split('\0')
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            (client.to_string(), args)
        })
        .collect()
}

/// The awkward words: spaces, quotes, `;`, `$`, a backslash, a newline, an
/// empty one, a glob, and a leading dash.
fn awkward() -> Vec<&'static str> {
    vec![
        "plain",
        "two words",
        "it's",
        "say \"hi\"",
        "a;b && c | d",
        "$HOME `id` $(id)",
        "back\\slash",
        "line one\nline two",
        "",
        "*",
        "-n",
        "'",
        "µ",
    ]
}

fn host_over(ssh: &Path, sudo: &Path, dest: &str, run: &Path, timeout: Duration) -> Host {
    let home = Host::named("home", "test");
    Host::remote(
        "second",
        "test",
        Ssh {
            program: ssh.to_string_lossy().into_owned(),
            dest: dest.into(),
            run_dir: run.to_path_buf(),
            key: None,
            known_hosts: None,
            timeout,
            sudo: sudo.to_string_lossy().into_owned(),
        },
        &home,
    )
}

// ---- against a fake ssh ----

/// ssh's way: skips its options, then the destination, and gives the rest,
/// joined by spaces, to a shell. `$dir/down` makes it fail to connect.
fn fake_ssh(dir: &Path) -> PathBuf {
    let path = dir.join("ssh");
    script(
        &path,
        &format!(
            r#"#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in -T) shift ;; -o|-i) shift 2 ;; *) break ;; esac; done
shift
if [ -e {0}/down ]; then echo "ssh: connect to host second port 22: Connection refused" >&2; exit 255; fi
exec sh -c "$*"
"#,
            dir.display()
        ),
    );
    path
}

#[tokio::test]
async fn a_remote_hosts_argv_arrives_whole_whatever_its_quoting() {
    let d = lab("quote");
    let h = host_over(
        &fake_ssh(&d),
        &fake_sudo(&d),
        "u@h",
        &d,
        Duration::from_secs(20),
    );
    let mut argv = vec!["/usr/local/bin/tool"];
    argv.extend(awkward());
    h.run(&argv, None).await.unwrap();
    let got = calls(&d);
    assert_eq!(got.len(), 1);
    // The empty word is kept (the fake's record drops empty entries: count it).
    let want: Vec<String> = argv
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    assert_eq!(got[0].1, want);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn quoting_is_posix_shell_quoting() {
    assert_eq!(
        host::shell_quote("abc-1_2.3/x:y=z,@%+"),
        "abc-1_2.3/x:y=z,@%+"
    );
    assert_eq!(host::shell_quote(""), "''");
    assert_eq!(host::shell_quote("a b"), "'a b'");
    assert_eq!(host::shell_quote("it's"), "'it'\\''s'");
    // A shell reads each back as it was.
    for w in awkward() {
        let out = Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s {}", host::shell_quote(w)))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), w);
    }
}

#[tokio::test]
async fn standard_input_passes_through_and_the_commands_own_exit_is_its_own() {
    let d = lab("stdin");
    let h = host_over(
        &fake_ssh(&d),
        &fake_sudo(&d),
        "u@h",
        &d,
        Duration::from_secs(20),
    );
    let big = vec![b'x'; 300_000];
    let out = h.run(&["cat-it"], Some(&big)).await.unwrap();
    assert_eq!(out, big);
    let out = h.raw(&["exit-7"], None).await.unwrap();
    assert_eq!(out.code, Some(7));
    let _ = std::fs::remove_dir_all(d);
}

#[tokio::test]
async fn exit_255_is_unreachable_and_not_the_commands_failure() {
    let d = lab("255");
    let h = host_over(
        &fake_ssh(&d),
        &fake_sudo(&d),
        "u@h",
        &d,
        Duration::from_secs(20),
    );
    std::fs::write(d.join("down"), "").unwrap();
    let e = h
        .run(&["/usr/local/bin/jete", "ls", "--json"], None)
        .await
        .unwrap_err();
    assert!(host::unreachable(&e), "{e}");
    assert!(e.contains("Connection refused"), "{e}");
    let e = h.vms().await.unwrap_err();
    assert!(host::unreachable(&e), "{e}");
    let e = h.raw(&["x"], None).await.unwrap_err();
    assert!(host::unreachable(&e), "{e}");
    std::fs::remove_file(d.join("down")).unwrap();
    assert_eq!(h.vms().await.unwrap().host_max, Some(3));
    let _ = std::fs::remove_dir_all(d);
}

#[tokio::test]
async fn a_hung_call_hits_its_timeout_and_the_host_is_unreachable() {
    let d = lab("hang");
    let h = host_over(
        &fake_ssh(&d),
        &fake_sudo(&d),
        "u@h",
        &d,
        Duration::from_secs(1),
    );
    let began = Instant::now();
    let e = h.run(&["hang"], None).await.unwrap_err();
    assert!(host::unreachable(&e), "{e}");
    assert!(e.contains("took more than 1 s"), "{e}");
    assert!(began.elapsed() < Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(d);
}

// ---- against a real sshd ----

/// A TCP proxy in front of sshd, which the tests can cut or freeze: sshd's
/// own sessions outlive its listener (each is in its own session and
/// process group), so killing sshd doesn't cut a link; this does.
struct Proxy {
    port: u16,
    target: u16,
    frozen: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
    conns: std::sync::Arc<std::sync::Mutex<Vec<std::net::TcpStream>>>,
    accepting: Option<(
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )>,
}

impl Proxy {
    fn start(target: u16) -> Proxy {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut p = Proxy {
            port,
            target,
            frozen: Default::default(),
            cut: Default::default(),
            conns: Default::default(),
            accepting: None,
        };
        p.up();
        p
    }

    /// Listens (again) on the same port.
    fn up(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.cut.store(false, SeqCst);
        let listener = loop {
            match std::net::TcpListener::bind(("127.0.0.1", self.port)) {
                Ok(l) => break l,
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        listener.set_nonblocking(true).unwrap();
        let quit: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        let (q, frozen, cut, conns, target) = (
            quit.clone(),
            self.frozen.clone(),
            self.cut.clone(),
            self.conns.clone(),
            self.target,
        );
        let handle = std::thread::spawn(move || {
            while !q.load(SeqCst) {
                match listener.accept() {
                    Ok((client, _)) => {
                        let Ok(server) = std::net::TcpStream::connect(("127.0.0.1", target)) else {
                            continue;
                        };
                        let _ = client.set_nonblocking(false);
                        for (from, to) in [
                            (client.try_clone().unwrap(), server.try_clone().unwrap()),
                            (server.try_clone().unwrap(), client.try_clone().unwrap()),
                        ] {
                            let (frozen, cut) = (frozen.clone(), cut.clone());
                            std::thread::spawn(move || pump(from, to, frozen, cut));
                        }
                        conns.lock().unwrap().extend([client, server]);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        self.accepting = Some((quit, handle));
    }

    /// Stops listening and drops every connection: the link is gone.
    fn down(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.cut.store(true, SeqCst);
        if let Some((quit, handle)) = self.accepting.take() {
            quit.store(true, SeqCst);
            let _ = handle.join();
        }
        for c in self.conns.lock().unwrap().drain(..) {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Carries nothing either way, and drops nothing: the link hangs.
    fn freeze(&self, on: bool) {
        self.frozen.store(on, std::sync::atomic::Ordering::SeqCst);
    }
}

fn pump(
    mut from: std::net::TcpStream,
    mut to: std::net::TcpStream,
    frozen: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering::SeqCst;
    let _ = from.set_read_timeout(Some(Duration::from_millis(50)));
    let mut buf = [0u8; 16384];
    while !cut.load(SeqCst) {
        if frozen.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Both);
}

struct Sshd {
    dir: PathBuf,
    /// sshd's own port, and the proxy's, which the clients use.
    port: u16,
    proxy: Proxy,
    child: Option<Child>,
}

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

/// Whether the real-sshd tests can run here; says why not.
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

impl Sshd {
    /// Starts an sshd as this user, on a free port of 127.0.0.1. Its
    /// authorized key is `authorized` with the client's public key after it
    /// (`restrict,command="..."` for a forced command).
    fn start(tag: &str, forced: Option<&str>) -> Sshd {
        let dir = lab(tag);
        let keygen = |file: &str| {
            let s = Command::new(tool("ssh-keygen").unwrap())
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(dir.join(file))
                .status()
                .unwrap();
            assert!(s.success());
        };
        keygen("host");
        keygen("client");
        let public = std::fs::read_to_string(dir.join("client.pub")).unwrap();
        let line = match forced {
            Some(cmd) => format!("restrict,command=\"{cmd}\" {public}"),
            None => public,
        };
        std::fs::write(dir.join("authorized_keys"), line).unwrap();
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
        let host_pub = std::fs::read_to_string(dir.join("host.pub")).unwrap();
        let proxy = Proxy::start(port);
        let known = format!("[127.0.0.1]:{} {}", proxy.port, host_pub.trim());
        std::fs::write(dir.join("known_hosts"), format!("{known}\n")).unwrap();
        std::fs::write(
            dir.join("sshd_config"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/host\nPidFile {d}/pid\n\
                 AuthorizedKeysFile {d}/authorized_keys\nStrictModes no\nUsePAM no\n\
                 PasswordAuthentication no\nKbdInteractiveAuthentication no\n\
                 PubkeyAuthentication yes\nLogLevel ERROR\n\
                 ClientAliveInterval 1\nClientAliveCountMax 3\n",
                d = dir.display()
            ),
        )
        .unwrap();
        let mut s = Sshd {
            dir,
            port,
            proxy,
            child: None,
        };
        s.up();
        s
    }

    fn up(&mut self) {
        use std::os::unix::process::CommandExt;
        if self.child.is_none() && self.proxy.accepting.is_none() {
            self.proxy.up();
        }
        // Its own process group: stopping it takes its connections too.
        let child = Command::new(tool("sshd").unwrap())
            .arg("-D")
            .arg("-f")
            .arg(self.dir.join("sshd_config"))
            .process_group(0)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        self.child = Some(child);
        let until = Instant::now() + Duration::from_secs(10);
        while std::net::TcpStream::connect(("127.0.0.1", self.port)).is_err() {
            assert!(Instant::now() < until, "sshd didn't listen");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn signal(&self, sig: &str) {
        if let Some(c) = &self.child {
            let _ = Command::new("kill")
                .args([&format!("-{sig}"), &format!("-{}", c.id())])
                .status();
        }
    }

    /// Takes sshd and the link away: the proxy drops every connection, which
    /// ends the sessions at both ends, as a dead link does.
    fn down(&mut self) {
        self.proxy.down();
        self.signal("KILL");
        if let Some(mut c) = self.child.take() {
            let _ = c.wait();
        }
    }

    fn dest(&self) -> String {
        format!("ssh://{}@127.0.0.1:{}", whoami(), self.proxy.port)
    }

    /// A remote host reached through this sshd, with the pinned key.
    fn host(&self, sudo: &Path, timeout: Duration) -> Host {
        let home = Host::named("home", "test");
        let run = self.dir.join("run");
        std::fs::create_dir_all(&run).unwrap();
        let host = Host::remote(
            "second",
            "test",
            Ssh {
                program: tool("ssh").unwrap().to_string_lossy().into_owned(),
                dest: self.dest(),
                run_dir: run,
                key: Some(self.dir.join("client")),
                known_hosts: Some(self.dir.join("known_hosts")),
                timeout,
                sudo: sudo.to_string_lossy().into_owned(),
            },
            &home,
        );
        self.ready(&host);
        host
    }

    /// Waits until the whole path works: one cheap command through the
    /// client's own destination (the proxy) and key, retried for a few
    /// seconds. A TCP accept on sshd's port isn't an SSH handshake, so
    /// `up` alone can leave the first call to meet a link that isn't ready.
    /// The probe's record is removed, so it isn't counted among the calls
    /// the test asserts on; its connection is the one the test then reuses.
    fn ready(&self, host: &Host) {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            // A thread of its own: the test's runtime can't be blocked.
            let ok = std::thread::scope(|s| {
                s.spawn(|| {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap()
                        .block_on(host.raw(&["true"], None))
                        .is_ok_and(|o| o.code == Some(0))
                })
                .join()
                .unwrap()
            });
            if ok {
                break;
            }
            assert!(Instant::now() < until, "the ssh link never became ready");
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Ok(rd) = std::fs::read_dir(self.dir.join("calls")) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        self.down();
        // The multiplexed connections' masters.
        let _ = Command::new("pkill")
            .args(["-f", &format!("ControlPath={}", self.dir.display())])
            .status();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn whoami() -> String {
    let out = Command::new("id").arg("-un").output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[tokio::test]
async fn over_a_real_sshd_calls_arrive_whole_share_one_connection_and_a_dead_sshd_is_255() {
    if !have_sshd() {
        return;
    }
    let sshd_dir = "sshd-calls";
    let mut sshd = Sshd::start(sshd_dir, None);
    let sudo = fake_sudo(&sshd.dir);
    let h = sshd.host(&sudo, Duration::from_secs(20));

    // The argv, awkward words and all.
    let mut argv = vec!["/usr/local/bin/tool"];
    argv.extend(awkward());
    h.run(&argv, None).await.unwrap();
    // Standard input.
    let input = vec![b'y'; 200_000];
    assert_eq!(h.run(&["cat-it"], Some(&input)).await.unwrap(), input);
    // The command's own exit.
    assert_eq!(h.raw(&["exit-7"], None).await.unwrap().code, Some(7));
    // Several calls, one connection: the same client port at the far end.
    for _ in 0..3 {
        h.vms().await.unwrap();
    }
    let got = calls(&sshd.dir);
    let want: Vec<String> = argv
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    assert_eq!(got[0].1, want);
    let clients: std::collections::BTreeSet<&String> = got.iter().map(|c| &c.0).collect();
    assert_eq!(clients.len(), 1, "one connection expected: {got:?}");

    // sshd stops: the next call is a 255, which is "unreachable".
    sshd.down();
    let e = h.vms().await.unwrap_err();
    assert!(host::unreachable(&e), "{e}");
    // And it answers again once sshd does.
    sshd.up();
    assert_eq!(h.vms().await.unwrap().host_max, Some(3));
}

#[tokio::test]
async fn over_a_real_sshd_a_frozen_link_hits_the_timeout() {
    if !have_sshd() {
        return;
    }
    let sshd = Sshd::start("sshd-hang", None);
    let sudo = fake_sudo(&sshd.dir);
    let h = sshd.host(&sudo, Duration::from_secs(3));
    h.vms().await.unwrap();
    // The link hangs with the connection up: nothing arrives, nothing drops.
    sshd.proxy.freeze(true);
    let began = Instant::now();
    let e = h.vms().await.unwrap_err();
    sshd.proxy.freeze(false);
    assert!(host::unreachable(&e), "{e}");
    assert!(
        began.elapsed() < Duration::from_secs(15),
        "{:?}",
        began.elapsed()
    );
}

// ---- agent-credentials --to ----

/// The script, embedded: the tests run on a host that has only their binary.
const AGENT_CREDENTIALS: &str =
    include_str!("../../../ansible/roles/credentials/files/agent-credentials");

fn agent_credentials(dir: &Path) -> PathBuf {
    let path = dir.join("agent-credentials-under-test");
    script(&path, AGENT_CREDENTIALS);
    path
}

#[test]
fn agent_credentials_to_a_host_delivers_the_value_on_stdin_only() {
    if !have_sshd() {
        return;
    }
    // The far side's forced command, standing in for `barre credential-serve`:
    // takes VM NAME from SSH_ORIGINAL_COMMAND, refuses a VM that isn't in
    // `running`, and keeps the value, and what it was started with.
    let probe = std::env::temp_dir().join(format!("rgs-cred-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&probe);
    std::fs::create_dir_all(&probe).unwrap();
    let serve = probe.join("credential-serve");
    script(
        &serve,
        &format!(
            r#"#!/bin/bash
d={0}
set -- $SSH_ORIGINAL_COMMAND
grep -qx "$1" "$d/running" || {{ echo "credential-serve: $1 isn't running here" >&2; exit 1; }}
cat > "$d/value-$2"
echo "$SSH_ORIGINAL_COMMAND" >> "$d/asked"
sleep 1
"#,
            probe.display()
        ),
    );
    std::fs::write(probe.join("running"), "aaaa0000\n").unwrap();
    let sshd = Sshd::start("sshd-cred", Some(&serve.to_string_lossy()));
    // root's identity and pinned keys, as the script finds them.
    let keys = sshd.dir.join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::copy(sshd.dir.join("client"), keys.join("agent-credentials")).unwrap();
    std::fs::copy(sshd.dir.join("known_hosts"), keys.join("known_hosts")).unwrap();
    // The Claude token, and a github-token that mints a secret.
    let creds = sshd.dir.join("creds/alpha/claude");
    std::fs::create_dir_all(&creds).unwrap();
    std::fs::write(creds.join("token"), "claude-secret-1234\n").unwrap();
    let bin = sshd.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(
        &bin.join("github-token"),
        "#!/bin/sh\necho gh-secret-5678\n",
    );
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());

    let run = |vm: &str| {
        Command::new("bash")
            .arg(agent_credentials(&sshd.dir))
            .args([vm, "--instance", "alpha", "--to"])
            .arg(format!("127.0.0.1:{}", sshd.proxy.port))
            .args(["--claude", "--github", "app", "o/r"])
            .env("MD_CREDENTIALS", sshd.dir.join("creds"))
            .env("MD_SSH_DIR", &keys)
            .env("MD_SSH_USER", whoami())
            .env("PATH", &path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };

    // While it runs, nothing in /proc has a value in its argv or environment.
    let secrets = ["claude-secret-1234", "gh-secret-5678"];
    let mut child = run("aaaa0000");
    let mut leaks = Vec::new();
    loop {
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            for file in ["cmdline", "environ"] {
                if let Ok(bytes) = std::fs::read(entry.path().join(file)) {
                    let text = String::from_utf8_lossy(&bytes);
                    // The tests' own process holds the strings as constants.
                    if entry.file_name().to_string_lossy() != std::process::id().to_string()
                        && secrets.iter().any(|s| text.contains(s))
                    {
                        leaks.push(format!("{:?} {file}", entry.path()));
                    }
                }
            }
        }
        if child.try_wait().unwrap().is_some() {
            break;
        }
    }
    assert!(leaks.is_empty(), "{leaks:?}");
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The values arrived on stdin, named by VM and credential.
    let claude = std::fs::read_to_string(probe.join("value-claude")).unwrap();
    assert_eq!(claude, "Authorization: Bearer claude-secret-1234\n");
    let api = std::fs::read_to_string(probe.join("value-github-api")).unwrap();
    assert_eq!(api, "Authorization: Bearer gh-secret-5678\n");
    assert!(probe.join("value-github-git").exists());
    let asked = std::fs::read_to_string(probe.join("asked")).unwrap();
    assert_eq!(asked.lines().next(), Some("aaaa0000 claude"));

    // A VM that isn't running is refused.
    let out = run("bbbb1111").wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("isn't running here"));
    assert!(!probe.join("value-claude-bbbb1111").exists());
    let _ = std::fs::remove_dir_all(&probe);
}

#[tokio::test]
async fn over_a_real_sshd_a_turn_cut_by_a_dead_link_is_ended_by_the_redos_kill_step() {
    if !have_sshd() {
        return;
    }
    let sshd = Sshd::start("sshd-cut", None);
    let sudo = fake_sudo(&sshd.dir);
    let h = sshd.host(&sudo, Duration::from_secs(20));
    // A turn as the runner starts it (its wrapper records the pid), running a
    // program that never writes to its output: sshd's ending of the session
    // alone doesn't stop it.
    let turn: Vec<String> = [
        "sh",
        "-c",
        "echo $$ > /run/agent-turn.pid && exec \"$@\"",
        "turn",
        "sh",
        "-c",
        "while :; do sleep 1; done",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut child = h.spawn_exec("aaaa0000", &turn).unwrap();
    let pidfile = sshd.dir.join("agent-turn.pid");
    let until = Instant::now() + Duration::from_secs(10);
    while !pidfile.exists() {
        assert!(Instant::now() < until, "the turn didn't start");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let pid = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .to_string();
    // The link goes silent, with the connection up: ssh's keepalives end the
    // call with 255 on this side.
    sshd.proxy.freeze(true);
    let status = tokio::time::timeout(Duration::from_secs(40), child.wait())
        .await
        .expect("ssh didn't give up on the dead link")
        .unwrap();
    assert_eq!(status.code(), Some(host::SSH_FAILED));
    sshd.proxy.freeze(false);
    // Whether sshd's own keepalives ended the session or not, the turn may
    // still run there. The redo's first step ends it, and waits until it's gone.
    let end: Vec<String> = ["sh", "-c", regisseur::runner::END_TURN, "end-turn", ""]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let out = h.exec("aaaa0000", &end).await.unwrap();
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert!(
        !Path::new(&format!("/proc/{pid}")).exists(),
        "the turn (pid {pid}) is still running there"
    );
    // Nothing of it is left, so a second harness would run alone.
    let left = Command::new("pgrep")
        .args(["-f", "while :; do sleep 1; done"])
        .output()
        .unwrap();
    assert!(
        left.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&left.stdout)
    );
}
