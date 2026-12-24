//! The daemon: `jete serve`. It owns the host's VMs and serves the CLI, and
//! other clients, on a Unix socket ([`jete_protocol::SOCKET`]).
//!
//! One connection is one session: a [`Call`], then its frames, then a reply.
//! Allocations (ids, user ids, network slots) are held in memory, rebuilt at
//! start from the VMs' records; the records themselves are still written to
//! the state directory. VMs outlive the daemon: a restart finds them again
//! from their records and process ids.
//!
//! `run`, `stop`, `start` and `rm` finish even if the client goes. `exec` and
//! `shell` end with their connection: the daemon closes the agent's session
//! and jete-agent kills the process group.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jete_protocol::{
    self as proto, DAEMON_VERSION, DaemonOp, Event, EventKind, Exec, Frame, Op, PruneReply,
    PruneSpec, Request, RunSpec, StopReply,
};
use serde::{Deserialize, Serialize};
use tokio::io::unix::AsyncFd;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

use crate::agent::{self, AGENT_PORT};
use crate::images;
use crate::net::{Cidr, NetSpec};
use crate::vm::{self, Allocations, Host, Spec, Vm};

/// How long a client has to send its call.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// What `ls` answers: the VMs, and the host's slots.
#[derive(Debug, Serialize, Deserialize)]
pub struct Listing {
    /// The most VMs the host may run at once; none if it has no limit.
    pub max_vms: Option<usize>,
    /// How many run now.
    pub running: usize,
    pub vms: Vec<Vm>,
}

/// A slot taken for a VM that is booting. It counts against `max_vms` until
/// dropped, by when the VM's process counts for itself.
struct Slot<'a>(Option<&'a AtomicUsize>);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if let Some(pending) = self.0 {
            pending.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

pub struct Daemon {
    host: Host,
    alloc: Allocations,
    /// The most VMs the host runs at once, from jete's configuration.
    max_vms: Option<usize>,
    /// Serializes counting the running VMs and taking a slot, so two
    /// requests can't both take the last one.
    counting: tokio::sync::Mutex<()>,
    /// VMs that hold a slot and are still booting.
    booting: AtomicUsize,
    events: broadcast::Sender<Event>,
    /// One at a time per VM for stop, start and rm.
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Processes (VM id, pid) the daemon is about to end, so their exit isn't
    /// reported as unexpected.
    expected: Mutex<HashSet<(String, u32)>>,
}

impl Daemon {
    /// Rebuilds the allocations from the VMs' records and starts watching
    /// the running ones.
    pub fn new(host: Host) -> io::Result<Arc<Daemon>> {
        Daemon::with_limit(host, None)
    }

    /// [`Daemon::new`], refusing `run` and `start` while `max_vms` VMs run.
    pub fn with_limit(host: Host, max_vms: Option<usize>) -> io::Result<Arc<Daemon>> {
        let vms = vm::list(&host)?;
        let (events, _) = broadcast::channel(256);
        let daemon = Arc::new(Daemon {
            alloc: Allocations::from_records(&vms),
            max_vms,
            counting: tokio::sync::Mutex::new(()),
            booting: AtomicUsize::new(0),
            host,
            events,
            locks: Mutex::default(),
            expected: Mutex::default(),
        });
        for vm in &vms {
            daemon.watch(vm);
        }
        Ok(daemon)
    }

    /// Serves sessions on `listener` until it fails.
    pub async fn serve(self: Arc<Self>, listener: UnixListener) -> io::Result<()> {
        loop {
            let (stream, _) = listener.accept().await?;
            let daemon = self.clone();
            tokio::spawn(async move {
                let _ = daemon.session(stream).await;
            });
        }
    }

    async fn session(self: Arc<Self>, stream: UnixStream) -> io::Result<()> {
        let (mut reader, mut writer) = stream.into_split();
        let call = match tokio::time::timeout(CALL_TIMEOUT, proto::read_frame(&mut reader)).await {
            Ok(Ok(Some(Frame::Call(call)))) => call,
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(_))) => return fail(&mut writer, "expected a call".into()).await,
            Ok(Err(e)) => {
                let _ = fail(&mut writer, e.to_string()).await;
                return Err(e);
            }
            Err(_) => return fail(&mut writer, "no call received".into()).await,
        };
        if call.version != DAEMON_VERSION {
            let msg = format!(
                "unsupported protocol version {} (the daemon speaks {DAEMON_VERSION})",
                call.version
            );
            return fail(&mut writer, msg).await;
        }
        let result = match call.op {
            DaemonOp::Exec { id, exec } => self.exec(&id, exec, reader, &mut writer).await,
            DaemonOp::Shell { id, term, size } => {
                let exec = Exec {
                    argv: vec!["/bin/bash".into(), "--login".into()],
                    env: vec![("TERM".into(), term)],
                    cwd: None,
                    tty: Some(size),
                };
                self.exec(&id, exec, reader, &mut writer).await
            }
            DaemonOp::Events => return self.stream_events(reader, writer).await,
            op => match self.call(op).await {
                Ok(value) => proto::write_frame(&mut writer, &Frame::Reply(value)).await,
                Err(e) => fail(&mut writer, e.to_string()).await,
            },
        };
        match result {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
                let _ = fail(&mut writer, e.to_string()).await;
                Err(e)
            }
            other => other,
        }
    }

    /// The calls that answer once.
    async fn call(self: &Arc<Self>, op: DaemonOp) -> io::Result<serde_json::Value> {
        match op {
            DaemonOp::Run(spec) => {
                let spec = spec_of(spec)?;
                let _slot = self.take_slot().await?;
                let vm = Vm::start_in(&self.host, &spec, Some(&self.alloc)).await?;
                self.watch(&vm);
                self.emit(&vm.id, EventKind::Started);
                json(&vm)
            }
            DaemonOp::Ls => {
                let host = self.host.clone();
                let mut vms = blocking(move || vm::list(&host)).await?;
                // The record says what jete last did; the process says what is.
                for vm in &mut vms {
                    vm.state = vm.state();
                }
                let running = vms
                    .iter()
                    .filter(|vm| vm.state == vm::State::Running)
                    .count();
                json(&Listing {
                    max_vms: self.max_vms,
                    running,
                    vms,
                })
            }
            DaemonOp::Inspect { id } => {
                let mut vm = Vm::load(&self.host, &id)?;
                vm.state = vm.state();
                json(&vm)
            }
            DaemonOp::Stop { id } => {
                let _one = self.lock(&id).await;
                let mut vm = Vm::load(&self.host, &id)?;
                self.expect_exit(&vm);
                let out = vm.stop().await?;
                if !out.already_stopped {
                    self.emit(&id, EventKind::Stopped);
                }
                json(&StopReply {
                    already_stopped: out.already_stopped,
                    clean: out.clean,
                    warnings: out.warnings,
                    took_ms: out.took.as_millis() as u64,
                })
            }
            DaemonOp::Start { id } => {
                let _one = self.lock(&id).await;
                let mut vm = Vm::load(&self.host, &id)?;
                // One that runs is refused by the restart, as before, not
                // for want of a slot.
                let _slot = if vm.is_running() {
                    Slot(None)
                } else {
                    self.take_slot().await?
                };
                vm.restart_in(&self.host, Some(&self.alloc)).await?;
                self.watch(&vm);
                self.emit(&id, EventKind::Started);
                json(&vm)
            }
            DaemonOp::Rm { id } => {
                let one = self.lock(&id).await;
                let vm = Vm::load(&self.host, &id)?;
                self.expect_exit(&vm);
                let removed = vm.clone();
                blocking(move || vm.remove()).await?;
                self.alloc.release(&removed);
                self.emit(&id, EventKind::Removed);
                drop(one);
                self.locks.lock().unwrap().remove(&id);
                json(&id)
            }
            DaemonOp::ImagesPrune(PruneSpec { keep, dry_run, dir }) => {
                let host = self.host.clone();
                let dir = PathBuf::from(dir.unwrap_or_else(|| images::DEFAULT_DIR.into()));
                let lines = blocking(move || images::prune(&host, &dir, keep, dry_run)).await?;
                json(&PruneReply { lines })
            }
            DaemonOp::Exec { .. } | DaemonOp::Shell { .. } | DaemonOp::Events => {
                unreachable!("streamed by the session")
            }
        }
    }

    /// Takes a slot for a VM about to boot, or refuses if the host already
    /// runs `max_vms`. Counting and taking are one step.
    async fn take_slot(&self) -> io::Result<Slot<'_>> {
        let Some(max) = self.max_vms else {
            return Ok(Slot(None));
        };
        let _one = self.counting.lock().await;
        let host = self.host.clone();
        let running =
            blocking(move || Ok(vm::list(&host)?.iter().filter(|vm| vm.is_running()).count()))
                .await?;
        if running + self.booting.load(Ordering::SeqCst) >= max {
            return Err(io::Error::new(
                io::ErrorKind::QuotaExceeded,
                proto::host_full(max),
            ));
        }
        self.booting.fetch_add(1, Ordering::SeqCst);
        Ok(Slot(Some(&self.booting)))
    }

    /// Runs a process in a VM for a client, passing frames both ways. If the
    /// client goes, the agent's session is dropped, which ends the process.
    async fn exec(
        &self,
        id: &str,
        exec: Exec,
        mut from_client: OwnedReadHalf,
        to_client: &mut OwnedWriteHalf,
    ) -> io::Result<()> {
        let vm = Vm::load(&self.host, id)?;
        if !vm.is_running() {
            return Err(io::Error::other(format!("VM {id} is not running")));
        }
        let (mut from_agent, mut to_agent) =
            agent::connect(&vm.vsock, AGENT_PORT).await?.into_split();
        proto::write_frame(&mut to_agent, &Frame::Request(Request::new(Op::Exec(exec)))).await?;

        let up = async {
            loop {
                match proto::read_frame(&mut from_client).await {
                    Ok(Some(
                        frame @ (Frame::Stdin(_)
                        | Frame::StdinEof
                        | Frame::Resize(_)
                        | Frame::Signal(_)),
                    )) => {
                        if proto::write_frame(&mut to_agent, &frame).await.is_err() {
                            // The agent is gone; its end of the session
                            // follows from the other direction.
                            std::future::pending::<()>().await;
                        }
                    }
                    Ok(Some(_)) => return Some("unexpected frame from the client".to_string()),
                    // Gone, or broke the protocol: either ends the session.
                    Ok(None) | Err(_) => return None,
                }
            }
        };
        let down = async {
            loop {
                let frame = proto::read_frame(&mut from_agent).await?;
                match frame {
                    Some(f @ (Frame::Stdout(_) | Frame::Stderr(_))) => {
                        proto::write_frame(to_client, &f).await?;
                    }
                    Some(f @ (Frame::Exit(_) | Frame::Error(_))) => {
                        return proto::write_frame(to_client, &f).await;
                    }
                    other => return Err(agent::unexpected(other, "agent")),
                }
            }
        };
        tokio::select! {
            result = down => result,
            violation = up => match violation {
                Some(msg) => Err(io::Error::new(io::ErrorKind::InvalidData, msg)),
                None => Ok(()),
            },
        }
    }

    async fn stream_events(
        &self,
        mut from_client: OwnedReadHalf,
        mut to_client: OwnedWriteHalf,
    ) -> io::Result<()> {
        let mut events = self.events.subscribe();
        let gone = async {
            // Nothing is expected from the client; a read ends when it goes.
            let _ = proto::read_frame(&mut from_client).await;
        };
        tokio::pin!(gone);
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(event) => proto::write_frame(&mut to_client, &Frame::Event(event)).await?,
                    // A missed event costs time, not correctness: whoever
                    // reconciles lists the VMs anyway.
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                },
                () = &mut gone => return Ok(()),
            }
        }
    }

    fn emit(&self, id: &str, event: EventKind) {
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        // No receivers is fine.
        let _ = self.events.send(Event {
            id: id.to_string(),
            event,
            unix_ms,
        });
    }

    async fn lock(&self, id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = self
            .locks
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_default()
            .clone();
        lock.lock_owned().await
    }

    /// Says the VM's process is about to end by the daemon's doing.
    fn expect_exit(&self, vm: &Vm) {
        if let Some(pid) = vm.pid
            && vm.is_running()
        {
            self.expected.lock().unwrap().insert((vm.id.clone(), pid));
        }
    }

    /// Reports an `exited` event if the VM's process ends without the
    /// daemon's doing. Watches through a pidfd, so a reused pid is never
    /// mistaken for the VM.
    fn watch(self: &Arc<Self>, vm: &Vm) {
        use rustix::process::{Pid, PidfdFlags};
        let Some(pid) = vm.pid else { return };
        let Some(raw) = Pid::from_raw(pid as i32) else {
            return;
        };
        let Ok(pidfd) = rustix::process::pidfd_open(raw, PidfdFlags::empty()) else {
            return;
        };
        // The pidfd now pins one process. Make sure it is this VM's.
        if !vm.is_running() {
            return;
        }
        let pidfd: OwnedFd = pidfd;
        // SAFETY: an OwnedFd stays open, and keeps returning the same fd,
        // until it is dropped.
        let Ok(fd) = (unsafe { AsyncFd::register(pidfd) }) else {
            return;
        };
        let daemon = self.clone();
        let id = vm.id.clone();
        tokio::spawn(async move {
            // A pidfd becomes readable when its process exits.
            let _ = fd.readable().await;
            let ours = daemon.expected.lock().unwrap().remove(&(id.clone(), pid));
            if !ours {
                daemon.emit(&id, EventKind::Exited);
            }
        });
    }
}

async fn fail(writer: &mut OwnedWriteHalf, msg: String) -> io::Result<()> {
    proto::write_frame(writer, &Frame::Error(msg)).await
}

fn json<T: Serialize>(value: &T) -> io::Result<serde_json::Value> {
    serde_json::to_value(value).map_err(io::Error::other)
}

/// Runs blocking work (the library's file, process and nft calls) off the
/// async workers.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| io::Error::other(format!("task failed: {e}")))?
}

/// What a client's `run` asks for, checked.
fn spec_of(run: RunSpec) -> io::Result<Spec> {
    let invalid = |msg: String| io::Error::new(io::ErrorKind::InvalidInput, msg);
    let allow = run
        .allow
        .iter()
        .map(|a| a.parse::<Cidr>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(invalid)?;
    let dns = run
        .dns
        .map(|d| {
            d.parse()
                .map_err(|_| invalid(format!("not an IPv4 address: {d:?}")))
        })
        .transpose()?;
    let network = if allow.is_empty() && run.host_ports.is_empty() && run.egress_proxy.is_none() {
        if dns.is_some() {
            return Err(invalid(
                "--dns needs a network: add --allow or --host-port".into(),
            ));
        }
        None
    } else {
        Some(NetSpec {
            allow,
            host_ports: run.host_ports,
            dns,
            egress_proxy: run.egress_proxy,
        })
    };
    let defaults = Spec::default();
    Ok(Spec {
        kernel: run.kernel.map_or(defaults.kernel, PathBuf::from),
        rootfs: run.rootfs.map_or(defaults.rootfs, PathBuf::from),
        vcpus: run.vcpus,
        mem_mib: run.mem_mib,
        network,
    })
}

/// Listens on `path`: mode 0660, group `group` if given. Replaces a socket
/// left by a daemon that is gone, and refuses if one is serving.
pub fn bind(path: &Path, group: Option<&str>) -> io::Result<UnixListener> {
    use rustix::fs::{Gid, Mode};

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if path.exists() {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("another jete is serving on {}", path.display()),
            ));
        }
        fs::remove_file(path)?;
    }
    let gid = group.map(group_id).transpose()?;
    // Made with the final mode, so there is no moment it is more open.
    let old = rustix::process::umask(Mode::from_raw_mode(0o117));
    let listener = UnixListener::bind(path);
    rustix::process::umask(old);
    let listener = listener?;
    if let Some(gid) = gid {
        rustix::fs::chown(path, None, Some(Gid::from_raw(gid)))?;
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

/// The id of group `name`, from /etc/group.
fn group_id(name: &str) -> io::Result<u32> {
    let groups = fs::read_to_string("/etc/group")?;
    groups
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let (group, _, gid) = (fields.next()?, fields.next()?, fields.next()?);
            (group == name).then(|| gid.parse().ok()).flatten()
        })
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no group {name}")))
}
