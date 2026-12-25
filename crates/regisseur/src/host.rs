//! The other tools, through their commands, run as root with sudo: what
//! regisseur's sudoers file allows, and nothing else
//! (docs/design/regisseur.md#running-it). Arguments are passed as they are,
//! never through a shell, and secrets only ever on standard input.

use std::collections::BTreeSet;
use std::process::Stdio;

use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

pub const BARRE_VM: &str = "/usr/local/bin/barre-vm";
pub const JETE: &str = "/usr/local/bin/jete";
pub const MIME: &str = "/usr/local/bin/mime";
pub const GITHUB_TOKEN: &str = "/usr/local/sbin/github-token";
pub const AGENT_CREDENTIALS: &str = "/usr/local/sbin/agent-credentials";

async fn read_all<R: tokio::io::AsyncRead + Unpin>(r: Option<R>) -> Vec<u8> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    if let Some(mut r) = r {
        let _ = r.read_to_end(&mut buf).await;
    }
    buf
}

/// A command still running when its future is dropped: it's sent SIGTERM,
/// which sudo passes on (SIGKILL it can't: the command would run on,
/// orphaned), and given a few seconds to end before `kill_on_drop` has its
/// way.
struct Ending(Option<tokio::process::Child>);

impl Drop for Ending {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        let Some(pid) = child
            .id()
            .and_then(|p| rustix::process::Pid::from_raw(p as i32))
        else {
            return;
        };
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
            });
        }
    }
}

#[derive(Clone)]
pub struct Host {
    /// The host's name, as the configuration gives it.
    pub name: String,
    /// What each command runs under: sudo, non-interactive. This is the one
    /// place a remote host's prefix goes (`ssh -T regisseur@HOST sudo -n`, pool-ssh).
    pub sudo: Vec<String>,
    /// The instance's name: which mime it uses (`mime@NAME`), through
    /// `--instance` on every call. The sudoers file names it too.
    pub instance: String,
}

impl Host {
    pub fn new(instance: &str) -> Host {
        Host::named("home", instance)
    }

    /// The home host, as `name`: commands run under `sudo -n`.
    pub fn named(name: &str, instance: &str) -> Host {
        Host {
            name: name.to_string(),
            sudo: vec!["/usr/bin/sudo".into(), "-n".into()],
            instance: instance.to_string(),
        }
    }

    /// `mime SUBCOMMAND --instance NAME`: the instance right after the
    /// subcommand, as the sudoers lines have it.
    fn mime<'a>(&'a self, sub: &'a str) -> Vec<&'a str> {
        vec![MIME, sub, "--instance", &self.instance]
    }
}

impl Default for Host {
    fn default() -> Self {
        Host::new("test")
    }
}

/// The VMs jete has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vms {
    pub running: BTreeSet<String>,
    /// Stopped, with their disks: parked, or after a reboot.
    pub stopped: BTreeSet<String>,
    /// The host's slots, as jete reports them: its `max_vms` (none: no limit)
    /// and how many VMs run, whoever's they are.
    pub host_max: Option<usize>,
    pub host_running: usize,
}

/// What jete (through barre-vm) exits with when the host runs its `max_vms`:
/// no slot, not a failure.
pub const NO_SLOT: i32 = 75;

/// Whether an error from `run` is a refusal for want of a slot.
pub fn no_slot(error: &str) -> bool {
    error.contains(&format!("exit code {NO_SLOT}"))
}

impl Vms {
    /// Whether the VM is running: it holds a slot, and a turn can run in it.
    pub fn vm_alive(&self, vm: &str) -> bool {
        self.running.contains(vm)
    }

    /// Whether jete has the VM at all, running or stopped.
    pub fn has(&self, vm: &str) -> bool {
        self.running.contains(vm) || self.stopped.contains(vm)
    }
}

pub struct Output {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// A command that failed, with what it said.
fn failed(argv: &[&str], out: &Output) -> String {
    let what = argv.iter().take(2).copied().collect::<Vec<_>>().join(" ");
    let said = out.stderr.trim();
    match out.code {
        Some(c) if said.is_empty() => format!("{what}: exit code {c}"),
        Some(c) => format!("{what}: exit code {c}: {said}"),
        None => format!("{what}: killed"),
    }
}

fn lines(out: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(out)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

impl Host {
    /// Runs `argv` as root, with `stdin` if given, and returns what it did.
    pub async fn raw(&self, argv: &[&str], stdin: Option<&[u8]>) -> Result<Output, String> {
        let all: Vec<&str> = self
            .sudo
            .iter()
            .map(String::as_str)
            .chain(argv.iter().copied())
            .collect();
        let mut cmd = Command::new(all[0]);
        cmd.args(&all[1..])
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", argv[0]))?;
        if let Some(input) = stdin {
            let mut pipe = child.stdin.take().unwrap();
            pipe.write_all(input)
                .await
                .map_err(|e| format!("{}: {e}", argv[0]))?;
        }
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let mut guard = Ending(Some(child));
        let (status, out, err) = tokio::join!(
            guard.0.as_mut().unwrap().wait(),
            read_all(stdout),
            read_all(stderr)
        );
        guard.0 = None;
        let status = status.map_err(|e| format!("{}: {e}", argv[0]))?;
        Ok(Output {
            code: status.code(),
            stdout: out,
            stderr: String::from_utf8_lossy(&err).into_owned(),
        })
    }

    /// Runs `argv`, and returns its standard output if it succeeded.
    pub async fn run(&self, argv: &[&str], stdin: Option<&[u8]>) -> Result<Vec<u8>, String> {
        let out = self.raw(argv, stdin).await?;
        if out.code == Some(0) {
            Ok(out.stdout)
        } else {
            Err(failed(argv, &out))
        }
    }

    /// Boots a VM allowed to reach `rules`, behind barre; its id.
    pub async fn vm_run(&self, rules: &[String]) -> Result<String, String> {
        let mut argv = vec![BARRE_VM, "run"];
        argv.extend(rules.iter().map(String::as_str));
        let id = String::from_utf8_lossy(&self.run(&argv, None).await?)
            .trim()
            .to_string();
        if id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(id)
        } else {
            Err(format!("barre-vm run printed {id:?}, not a VM id"))
        }
    }

    /// Removes a VM, its policy and credentials, and detaches it from mime.
    pub async fn vm_rm(&self, vm: &str) -> Result<(), String> {
        self.run(&[BARRE_VM, "rm", vm], None).await.map(drop)
    }

    /// Stops a VM, keeping its disk: its policy and, with it, its barre
    /// credentials go (`barre-vm stop`). It stays attached to mime, so its
    /// messages are still accepted.
    pub async fn vm_stop(&self, vm: &str) -> Result<(), String> {
        self.run(&[BARRE_VM, "stop", vm], None).await.map(drop)
    }

    /// Boots a stopped VM again, allowed to reach `rules` (`barre-vm start`).
    /// If that fails the VM is stopped again.
    pub async fn vm_start(&self, vm: &str, rules: &[String]) -> Result<(), String> {
        let mut argv = vec![BARRE_VM, "start", vm];
        argv.extend(rules.iter().map(String::as_str));
        self.run(&argv, None).await.map(drop)
    }

    /// The VMs jete has, running and stopped apart (`jete ls --json`).
    pub async fn vms(&self) -> Result<Vms, String> {
        let out = self.run(&[JETE, "ls", "--json"], None).await?;
        let said: Value = serde_json::from_slice(&out)
            .map_err(|e| format!("jete ls --json printed something else: {e}"))?;
        let mut vms = Vms::default();
        // An older jete printed the list alone.
        let list = match said.get("vms").unwrap_or(&said) {
            Value::Array(list) => list.clone(),
            _ => return Err("jete ls --json printed something else".into()),
        };
        vms.host_max = said["max_vms"].as_u64().map(|n| n as usize);
        for v in list {
            let Some(id) = v["id"].as_str() else { continue };
            match v["state"].as_str() {
                Some("stopped") => vms.stopped.insert(id.to_string()),
                _ => vms.running.insert(id.to_string()),
            };
        }
        vms.host_running = said["running"]
            .as_u64()
            .map_or(vms.running.len(), |n| n as usize);
        Ok(vms)
    }

    /// Gives barre the VM's credentials, from the host's credentials
    /// directory: they never pass through regisseur. GitHub's is the App's
    /// (by name), narrowed to `repos`, read only if `read`.
    pub async fn credentials(
        &self,
        vm: &str,
        claude: bool,
        github: Option<(&str, &[String], bool)>,
    ) -> Result<(), String> {
        let mut argv = vec![AGENT_CREDENTIALS, vm, "--instance", &self.instance];
        if claude {
            argv.push("--claude");
        }
        if let Some((app, repos, read)) = github {
            if read {
                argv.push("--read");
            }
            argv.extend(["--github", app]);
            argv.extend(repos.iter().map(String::as_str));
        }
        self.run(&argv, None).await.map(drop)
    }

    /// A token for regisseur's own App, narrowed to `repo`: read only, or
    /// contents write, for the work repo.
    pub async fn github_token(&self, app: &str, repo: &str, read: bool) -> Result<String, String> {
        let mut argv = vec![GITHUB_TOKEN, if read { "--read" } else { "--contents" }];
        argv.extend([app, repo]);
        let t = String::from_utf8_lossy(&self.run(&argv, None).await?)
            .trim()
            .to_string();
        if t.is_empty() {
            return Err("github-token printed nothing".into());
        }
        Ok(t)
    }

    pub async fn attach(&self, vm: &str, role: &str, config: &Value) -> Result<(), String> {
        let config = serde_json::to_vec(config).unwrap();
        let mut argv = self.mime("attach");
        argv.extend([vm, "--as", role]);
        self.run(&argv, Some(&config)).await.map(drop)
    }

    /// The VMs attached to this instance's mime.
    pub async fn attached(&self) -> Result<BTreeSet<String>, String> {
        let out = self.run(&self.mime("ls"), None).await?;
        // `VM  ROLE`, a heading first.
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .skip(1)
            .filter_map(|l| l.split_whitespace().next())
            .map(String::from)
            .collect())
    }

    /// Sends a message as `system`: its id, or why mime refused it.
    pub async fn send(
        &self,
        ty: &str,
        to: &str,
        refs: &[String],
        body: &Value,
    ) -> Result<String, String> {
        // First: the sudoers file allows `mime send --instance NAME --as
        // system *` only.
        let mut argv = self.mime("send");
        argv.extend(["--as", "system", ty, "--to", to]);
        for r in refs {
            argv.extend(["--ref", r]);
        }
        let body = serde_json::to_vec(body).unwrap();
        let out = self.run(&argv, Some(&body)).await?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    /// Removes the messages in `endpoint`'s inbox up to and including `upto`:
    /// to say they're saved.
    pub async fn ack(&self, endpoint: &str, upto: &str) -> Result<(), String> {
        let mut argv = self.mime("ack");
        argv.extend(["--for", endpoint, "--upto", upto]);
        self.run(&argv, None).await.map(drop)
    }

    /// Waits up to `timeout` seconds for messages in `endpoint`'s inbox after
    /// `after` (any, without it). They stay there until acknowledged.
    pub async fn wait(
        &self,
        endpoint: &str,
        after: Option<&str>,
        timeout: u64,
    ) -> Result<Vec<Value>, String> {
        let t = timeout.to_string();
        let mut argv = self.mime("wait");
        argv.extend(["--for", endpoint, "--timeout", &t]);
        if let Some(a) = after {
            argv.extend(["--after", a]);
        }
        let argv = &argv[..];
        let out = self.raw(argv, None).await?;
        match out.code {
            Some(0) => Ok(lines(&out.stdout)),
            // Nothing came in time.
            Some(1) if out.stderr.contains("no message within") => Ok(Vec::new()),
            _ => Err(failed(argv, &out)),
        }
    }

    /// Everything `vm` sent, accepted or refused, from mime's record.
    pub async fn sent_by(&self, vm: &str) -> Result<Vec<Value>, String> {
        let mut argv = self.mime("log");
        argv.extend(["--from", vm]);
        Ok(lines(&self.run(&argv, None).await?))
    }

    /// The last message id in mime's record.
    pub async fn last_id(&self) -> Result<Option<String>, String> {
        let mut argv = self.mime("log");
        argv.extend(["-n", "1"]);
        let out = lines(&self.run(&argv, None).await?);
        Ok(out.last().and_then(|m| m["id"].as_str()).map(String::from))
    }

    /// Runs `argv` in `vm`, as root there; standard input is empty.
    pub async fn exec(&self, vm: &str, argv: &[String]) -> Result<Output, String> {
        self.exec_with(vm, argv, None).await
    }

    /// Like `exec`, with `stdin` passed through to the command (jete does).
    pub async fn exec_with(
        &self,
        vm: &str,
        argv: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<Output, String> {
        let mut all = vec![JETE, "exec", vm, "--"];
        all.extend(argv.iter().map(String::as_str));
        self.raw(&all, stdin).await
    }

    /// Starts `argv` in `vm`, for the caller to wait on or stop: SIGTERM to
    /// it reaches jete through sudo, and jete-agent then kills what it runs.
    pub fn spawn_exec(&self, vm: &str, argv: &[String]) -> Result<tokio::process::Child, String> {
        let all: Vec<&str> = self
            .sudo
            .iter()
            .map(String::as_str)
            .chain([JETE, "exec", vm, "--"])
            .chain(argv.iter().map(String::as_str))
            .collect();
        Command::new(all[0])
            .args(&all[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("jete exec: {e}"))
    }
}
