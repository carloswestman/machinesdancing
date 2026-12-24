//! VM lifecycle: start a jailed Firecracker VM, find it again, remove it.
//!
//! Each VM gets:
//!
//! - a random id (8 hex characters);
//! - its own unprivileged user id, from [`UID_BASE`] up, which the jailer
//!   drops Firecracker to;
//! - a jail, `<jailer root>/<firecracker binary name>/<id>/root`, holding a
//!   hard link to the kernel, a reflinked copy of the root filesystem, the
//!   Firecracker config, and the vsock and API sockets;
//! - a cgroup, `/sys/fs/cgroup/jete/<id>`, capping its memory;
//! - a new PID namespace;
//! - optionally, a network link that reaches only what it is given (see
//!   [`crate::net`]);
//! - a state directory, `<state root>/<id>`, with its record (`vm.json`)
//!   and its console and Firecracker log (`console.log`).
//!
//! Removing a VM kills it and deletes all of the above.
//!
//! Stopping a VM ([`Vm::stop`]) shuts it down and removes what only a running
//! VM needs (process, cgroup, tap device and firewall rules), and keeps the
//! rest: the jail with the disk, the state directory and the record, with its
//! id, user id and network slot, so no other VM takes them meanwhile.
//! [`Vm::restart`] boots it again from that disk. A host reboot leaves every
//! VM in the same state: the record and the jail are on disk, the rest is gone.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::agent::{self, AGENT_PORT};
use crate::net::{self, NetSpec, Network};

/// The first user id given to a VM. Far above regular users and the
/// subordinate ids (100000-165535) that rootless containers use.
pub const UID_BASE: u32 = 300_000;
/// How many VMs can exist at once, for user id allocation.
pub const UID_COUNT: u32 = 65_536;

/// Parent cgroup of every VM's cgroup.
const PARENT_CGROUP: &str = "jete";
const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// Memory the VM process may use beyond the guest's RAM: Firecracker
/// itself, and the host page cache for its disk.
const MEMORY_OVERHEAD_MIB: u64 = 128;

const BOOT_ARGS: &str = "console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda rw quiet";
const GUEST_CID: u32 = 3;
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a stopping VM gets to shut down cleanly before it is killed.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

/// Where things live on the host. [`Host::default`] matches the Ansible
/// setup.
#[derive(Debug, Clone)]
pub struct Host {
    pub firecracker: PathBuf,
    pub jailer: PathBuf,
    pub jailer_root: PathBuf,
    pub state_root: PathBuf,
}

impl Default for Host {
    fn default() -> Self {
        Host {
            firecracker: "/usr/local/bin/firecracker".into(),
            jailer: "/usr/local/bin/jailer".into(),
            jailer_root: "/var/lib/vms/jailer".into(),
            state_root: "/var/lib/vms/state".into(),
        }
    }
}

/// The ids, user ids and network slots in use, held in memory by the daemon,
/// which is the only one allocating, so a lock on a file is not needed.
/// [`Allocations::from_records`] rebuilds it from the VMs' records.
#[derive(Debug, Default)]
pub struct Allocations {
    taken: Mutex<Taken>,
}

#[derive(Debug, Default, Clone)]
struct Taken {
    uids: HashSet<u32>,
    slots: HashSet<u32>,
    ids: HashSet<String>,
}

impl Taken {
    fn merge(&mut self, other: Taken) {
        self.uids.extend(other.uids);
        self.slots.extend(other.slots);
        self.ids.extend(other.ids);
    }

    fn of(vms: &[Vm]) -> Taken {
        Taken {
            uids: vms.iter().map(|vm| vm.uid).collect(),
            slots: vms
                .iter()
                .filter_map(|vm| Some(vm.network.as_ref()?.slot))
                .collect(),
            ids: vms.iter().map(|vm| vm.id.clone()).collect(),
        }
    }
}

impl Allocations {
    pub fn from_records(vms: &[Vm]) -> Allocations {
        Allocations {
            taken: Mutex::new(Taken::of(vms)),
        }
    }

    /// Gives back what a removed VM held.
    pub fn release(&self, vm: &Vm) {
        let mut taken = self.taken.lock().unwrap();
        taken.uids.remove(&vm.uid);
        if let Some(network) = &vm.network {
            taken.slots.remove(&network.slot);
        }
        taken.ids.remove(&vm.id);
    }

    /// Serializes creating a network, which may create the base table.
    fn lock(&self) -> MutexGuard<'_, Taken> {
        self.taken.lock().unwrap()
    }
}

/// Serializes allocation: the daemon's memory, or, for the library used
/// directly (tests), a lock on the state directory.
enum Guard<'a> {
    #[allow(dead_code)]
    File(File),
    Memory(MutexGuard<'a, Taken>),
}

fn lock<'a>(host: &Host, alloc: Option<&'a Allocations>) -> io::Result<Guard<'a>> {
    if let Some(alloc) = alloc {
        return Ok(Guard::Memory(alloc.lock()));
    }
    fs::create_dir_all(&host.state_root)?;
    let file = File::open(&host.state_root)?;
    rustix::fs::flock(&file, rustix::fs::FlockOperation::LockExclusive)?;
    Ok(Guard::File(file))
}

/// What to boot.
#[derive(Debug, Clone)]
pub struct Spec {
    pub kernel: PathBuf,
    pub rootfs: PathBuf,
    pub vcpus: u8,
    pub mem_mib: u32,
    /// None: no network device at all.
    pub network: Option<NetSpec>,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            kernel: "/var/lib/vms/images/kernels/vmlinux".into(),
            rootfs: "/var/lib/vms/images/rootfs/ubuntu-26.04.ext4".into(),
            vcpus: 2,
            mem_mib: 512,
            network: None,
        }
    }
}

/// Whether a VM's process exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Running,
    Stopped,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Stopped => "stopped",
        }
    }
}

/// How [`Vm::stop`] went.
#[derive(Debug, Clone, Default)]
pub struct StopOutcome {
    /// It was stopped already: nothing was done.
    pub already_stopped: bool,
    /// The guest shut itself down; if false, it was killed.
    pub clean: bool,
    /// What went wrong on the way, short of failing: a `sync` that failed,
    /// a shutdown that timed out.
    pub warnings: Vec<String>,
    pub took: Duration,
}

/// A VM's record, kept in its state directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vm {
    pub id: String,
    pub uid: u32,
    /// Host pid of the Firecracker process, once started.
    pub pid: Option<u32>,
    /// The jail's root directory.
    pub chroot: PathBuf,
    /// The host side of the VM's vsock, where the host connects to the guest.
    /// The guest connecting to the host on port P arrives at this path with
    /// `_P` appended ([`Vm::vsock_listener`]), if something listens there.
    #[serde(default)]
    pub vsock: PathBuf,
    pub cgroup: PathBuf,
    /// The images it was booted from, resolved.
    pub kernel: PathBuf,
    pub rootfs: PathBuf,
    pub vcpus: u8,
    pub mem_mib: u32,
    pub created_unix_ms: u64,
    #[serde(default)]
    pub network: Option<Network>,
    /// Time from the start request until the agent answered.
    pub ready_ms: Option<u64>,
    /// What jete last did with it: [`Vm::stop`] records `Stopped`. A VM whose
    /// process is gone without a stop (a host reboot) still says `Running`
    /// here; [`Vm::state`] is the truth.
    #[serde(default)]
    pub state: State,
    /// When it was stopped, while it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_unix_ms: Option<u64>,
    #[serde(skip)]
    state_dir: PathBuf,
    #[serde(skip)]
    jail_dir: PathBuf,
}

impl Vm {
    /// Boots a new VM and waits until its agent answers.
    pub async fn start(host: &Host, spec: &Spec) -> io::Result<Vm> {
        Vm::start_in(host, spec, None).await
    }

    /// [`Vm::start`], allocating from the daemon's memory when given it, and
    /// under a lock on the state directory when not.
    pub async fn start_in(host: &Host, spec: &Spec, alloc: Option<&Allocations>) -> io::Result<Vm> {
        let started = Instant::now();
        let mut vm = Vm::prepare(host, spec, alloc)?;
        let booted = async {
            vm.launch(host)?;
            vm.wait_ready(started).await
        }
        .await;
        match booted {
            Ok(ready) => {
                vm.ready_ms = Some(ready.as_millis() as u64);
                vm.save()?;
                Ok(vm)
            }
            Err(e) => {
                let console = vm.console_tail();
                let _ = vm.remove();
                if let Some(alloc) = alloc {
                    alloc.release(&vm);
                }
                Err(io::Error::new(
                    e.kind(),
                    format!("{e}\nlast console output:\n{console}"),
                ))
            }
        }
    }

    /// Loads the record of an existing VM.
    pub fn load(host: &Host, id: &str) -> io::Result<Vm> {
        validate_id(id)?;
        let state_dir = host.state_root.join(id);
        let data = fs::read(state_dir.join("vm.json")).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                io::Error::new(io::ErrorKind::NotFound, format!("no VM {id}"))
            } else {
                e
            }
        })?;
        let mut vm: Vm = serde_json::from_slice(&data).map_err(io::Error::other)?;
        vm.state_dir = state_dir;
        // Records made before the field existed.
        if vm.vsock.as_os_str().is_empty() {
            vm.vsock = vm.chroot.join("v.sock");
        }
        vm.jail_dir = vm
            .chroot
            .parent()
            .expect("the chroot is <jail dir>/root")
            .to_path_buf();
        Ok(vm)
    }

    /// Where the guest's connections to host port `port` arrive: a Unix
    /// socket the caller makes and listens on. Firecracker connects to it as
    /// the VM's user (`uid`), so that user must be able to write it. jete
    /// neither makes it nor reads it; `jete rm` removes it with the jail.
    pub fn vsock_listener(&self, port: u32) -> PathBuf {
        let mut path = self.vsock.clone().into_os_string();
        path.push(format!("_{port}"));
        path.into()
    }

    /// The VM's console and Firecracker log.
    pub fn console_log(&self) -> PathBuf {
        self.state_dir.join("console.log")
    }

    /// Whether its Firecracker process is alive. Checks the process's
    /// cgroup, so a recycled pid is never mistaken for the VM.
    pub fn is_running(&self) -> bool {
        let Some(pid) = self.pid else { return false };
        let expected = format!("0::/{PARENT_CGROUP}/{}\n", self.id);
        fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok_and(|cg| cg == expected)
    }

    /// Kills the VM if it runs, and deletes its jail, cgroup, network and
    /// state.
    /// Safe to repeat, and works on half-created VMs.
    pub fn remove(&self) -> io::Result<()> {
        self.kill()?;
        self.remove_cgroup()?;
        if let Some(network) = &self.network {
            network.destroy()?;
        }
        remove_dir_all_if_exists(&self.jail_dir)?;
        remove_dir_all_if_exists(&self.state_dir)
    }

    /// Deletes the VM's cgroup, once it has emptied as the process exits.
    fn remove_cgroup(&self) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match fs::remove_dir(&self.cgroup) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) if Instant::now() > deadline => {
                    return Err(io::Error::new(
                        e.kind(),
                        format!("cannot remove cgroup {}: {e}", self.cgroup.display()),
                    ));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    /// The VM's state now: stopped if its process is gone, whatever the
    /// record says.
    pub fn state(&self) -> State {
        if self.is_running() {
            State::Running
        } else {
            State::Stopped
        }
    }

    /// Shuts the VM down and keeps its disk. The guest first flushes its
    /// disk (`sync`, through the agent) and is then told to shut down
    /// cleanly; if it hasn't exited after [`SHUTDOWN_TIMEOUT`] it is killed,
    /// as `remove` kills it, and the outcome says so. Then its tap device,
    /// firewall rules and cgroup go; the jail, state directory and record stay.
    /// Stopping a stopped VM does nothing.
    pub async fn stop(&mut self) -> io::Result<StopOutcome> {
        let started = Instant::now();
        let mut out = StopOutcome::default();
        if !self.is_running() && self.state == State::Stopped {
            out.already_stopped = true;
            return Ok(out);
        }
        if self.is_running() {
            let deadline = started + SHUTDOWN_TIMEOUT;
            out.clean = self.shutdown(deadline, &mut out.warnings).await;
            if !out.clean {
                out.warnings.push(format!(
                    "VM {} did not shut down within {} s; killed it",
                    self.id,
                    SHUTDOWN_TIMEOUT.as_secs()
                ));
                self.kill()?;
            }
        } else {
            // Its process went without a stop, as after a host reboot.
            out.clean = true;
        }
        self.park()?;
        out.took = started.elapsed();
        Ok(out)
    }

    /// Removes what only a running VM has and records it as stopped.
    fn park(&mut self) -> io::Result<()> {
        self.remove_cgroup()?;
        if let Some(network) = &self.network {
            network.destroy()?;
        }
        self.pid = None;
        self.state = State::Stopped;
        self.stopped_unix_ms = Some(now_ms());
        self.save()
    }

    /// Flushes the guest's disk and asks it to shut down; true if the
    /// process exited by `deadline`.
    async fn shutdown(&self, deadline: Instant, warnings: &mut Vec<String>) -> bool {
        let left = || deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left(), self.guest_run(&["sync"])).await {
            Ok(Ok(0)) => {}
            Ok(Ok(code)) => warnings.push(format!("sync in the guest exited with {code}")),
            Ok(Err(e)) => warnings.push(format!("cannot run sync in the guest: {e}")),
            Err(_) => warnings.push("sync in the guest timed out".into()),
        }
        // Ctrl-Alt-Del: the guest's init shuts down and reboots, and with
        // `reboot=k` on its command line the reboot ends the VM's process.
        if let Err(e) = self.send_ctrl_alt_del().await {
            warnings.push(format!("cannot send Ctrl-Alt-Del: {e}"));
            // The same through the guest, if it is reachable.
            let reboot = tokio::time::timeout(left(), self.guest_run(&["systemctl", "reboot"]));
            let _ = reboot.await;
        }
        self.wait_exit(deadline).await
    }

    /// Runs a command in the guest; its exit code.
    async fn guest_run(&self, argv: &[&str]) -> io::Result<i32> {
        let stream = agent::connect(&self.vsock, AGENT_PORT).await?;
        let exec = jete_protocol::Exec {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            env: Vec::new(),
            cwd: None,
            tty: None,
        };
        let status = agent::exec(
            stream,
            exec,
            tokio::io::empty(),
            tokio::io::sink(),
            tokio::io::sink(),
            None,
        )
        .await?;
        Ok(status.code.unwrap_or(1))
    }

    /// Firecracker's `SendCtrlAltDel` action, through its API socket.
    async fn send_ctrl_alt_del(&self) -> io::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let body = r#"{"action_type":"SendCtrlAltDel"}"#;
        let mut stream = tokio::net::UnixStream::connect(self.chroot.join("api.sock")).await?;
        let request = format!(
            "PUT /actions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await?;
        let mut reply = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut reply)).await;
        let reply = String::from_utf8_lossy(&reply);
        let status = reply.lines().next().unwrap_or_default();
        if status.contains(" 204") {
            Ok(())
        } else {
            Err(io::Error::other(format!("Firecracker answered {status:?}")))
        }
    }

    /// Waits until the VM's process has exited; false at `deadline`.
    async fn wait_exit(&self, deadline: Instant) -> bool {
        use rustix::event::{PollFd, PollFlags, Timespec};
        use rustix::process::{Pid, PidfdFlags};

        let Some(pid) = self.pid.and_then(|pid| Pid::from_raw(pid as i32)) else {
            return true;
        };
        let Ok(pidfd) = rustix::process::pidfd_open(pid, PidfdFlags::empty()) else {
            return true;
        };
        if !self.is_running() {
            return true;
        }
        loop {
            // A pidfd becomes readable when its process exits.
            let mut fds = [PollFd::new(&pidfd, PollFlags::IN)];
            let now = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            if rustix::event::poll(&mut fds, Some(&now)).is_ok_and(|n| n > 0) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Boots a stopped VM again from its kept disk, with the same id, user,
    /// address, vCPUs and memory, and waits until its agent answers. Fails if
    /// it runs. A VM that fails to boot is left stopped, with its disk.
    pub async fn restart(&mut self, host: &Host) -> io::Result<()> {
        self.restart_in(host, None).await
    }

    /// [`Vm::restart`], serializing network creation on the daemon's memory
    /// when given it, and on a lock on the state directory when not.
    pub async fn restart_in(&mut self, host: &Host, alloc: Option<&Allocations>) -> io::Result<()> {
        if self.is_running() {
            return Err(io::Error::other(format!(
                "VM {} is already running",
                self.id
            )));
        }
        let started = Instant::now();
        let booted = async {
            self.reset_runtime()?;
            self.reset_jail()?;
            self.state = State::Running;
            self.stopped_unix_ms = None;
            if let Some(network) = &self.network {
                // Creating the network may create the base table: take the
                // allocation lock, as `prepare` does.
                let _guard = lock(host, alloc)?;
                network.create(self.uid)?;
            }
            self.fill_jail()?;
            self.launch(host)?;
            self.wait_ready(started).await
        }
        .await;
        match booted {
            Ok(ready) => {
                self.ready_ms = Some(ready.as_millis() as u64);
                self.save()
            }
            Err(e) => {
                let console = self.console_tail();
                let _ = self.kill();
                let _ = self.park();
                Err(io::Error::new(
                    e.kind(),
                    format!("{e}\nlast console output:\n{console}"),
                ))
            }
        }
    }

    /// Clears what a VM that went without a stop (a reboot, a crash) may have
    /// left of its running state: its process, cgroup, tap and rules.
    fn reset_runtime(&self) -> io::Result<()> {
        self.kill()?;
        self.remove_cgroup()?;
        if let Some(network) = &self.network {
            network.destroy()?;
        }
        Ok(())
    }

    /// Empties the jail of everything a previous run made (the jailer's
    /// device nodes and copy of Firecracker, the sockets, the pid file, the
    /// config) except the disk, which is set aside for [`Vm::fill_jail`].
    fn reset_jail(&self) -> io::Result<()> {
        let disk = self.chroot.join("rootfs.ext4");
        let kept = self.kept_disk();
        if disk.exists() {
            fs::rename(&disk, &kept)?;
        }
        if !kept.exists() {
            return Err(io::Error::other(format!(
                "VM {} has no disk to start from",
                self.id
            )));
        }
        remove_dir_all_if_exists(&self.chroot)
    }

    /// Where the disk waits while the jail is rebuilt.
    fn kept_disk(&self) -> PathBuf {
        self.jail_dir.join("rootfs.ext4")
    }

    /// Kills the Firecracker process, if it runs, and waits until it has
    /// exited. Works through a pidfd, so it can only ever hit this VM's
    /// process, even if its pid has been reused.
    fn kill(&self) -> io::Result<()> {
        use rustix::event::{PollFd, PollFlags, Timespec};
        use rustix::process::{Pid, PidfdFlags, Signal};

        let Some(pid) = self.pid.and_then(|pid| Pid::from_raw(pid as i32)) else {
            return Ok(());
        };
        let Ok(pidfd) = rustix::process::pidfd_open(pid, PidfdFlags::empty()) else {
            return Ok(()); // already gone
        };
        // The pidfd now pins one process. Make sure it is ours.
        if !self.is_running() {
            return Ok(());
        }
        rustix::process::pidfd_send_signal(&pidfd, Signal::KILL)?;
        // A pidfd becomes readable when its process exits.
        let mut fds = [PollFd::new(&pidfd, PollFlags::IN)];
        let timeout = Timespec {
            tv_sec: 5,
            tv_nsec: 0,
        };
        if rustix::event::poll(&mut fds, Some(&timeout))? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("VM {} did not exit after SIGKILL", self.id),
            ));
        }
        Ok(())
    }

    /// Creates the id, state directory, network and jail, without starting
    /// anything.
    fn prepare(host: &Host, spec: &Spec, alloc: Option<&Allocations>) -> io::Result<Vm> {
        if let Some(network) = &spec.network {
            network
                .check()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        }
        let kernel =
            fs::canonicalize(&spec.kernel).map_err(|e| with_path(e, "kernel", &spec.kernel))?;
        let rootfs = fs::canonicalize(&spec.rootfs)
            .map_err(|e| with_path(e, "root filesystem", &spec.rootfs))?;
        let firecracker = fs::canonicalize(&host.firecracker)
            .map_err(|e| with_path(e, "firecracker", &host.firecracker))?;
        let exec_name = firecracker
            .file_name()
            .expect("a canonical file path has a name");

        // Ids, user ids and network slots are allocated under a lock, so
        // concurrent starts never share any: the daemon's own, in memory, or
        // a file lock when the library is used directly.
        let mut guard = lock(host, alloc)?;
        let taken = match &guard {
            // What the daemon holds, and also what the records say: tests
            // and tools that use the library directly make VMs beside it.
            Guard::Memory(held) => {
                let mut taken = (**held).clone();
                taken.merge(Taken::of(&list(host)?));
                taken
            }
            Guard::File(_) => Taken::of(&list(host)?),
        };
        let picked = Vm::pick(host, spec, &taken);
        if let Ok((uid, id, _, network)) = &picked
            && let Guard::Memory(held) = &mut guard
        {
            held.uids.insert(*uid);
            held.ids.insert(id.clone());
            if let Some(network) = network {
                held.slots.insert(network.slot);
            }
        }
        let (uid, id, state_dir, network) = picked?;
        let jail_dir = host.jailer_root.join(exec_name).join(&id);
        let mut vm = Vm {
            uid,
            pid: None,
            chroot: jail_dir.join("root"),
            vsock: jail_dir.join("root").join("v.sock"),
            cgroup: Path::new(CGROUP_ROOT).join(PARENT_CGROUP).join(&id),
            kernel,
            rootfs,
            vcpus: spec.vcpus,
            mem_mib: spec.mem_mib,
            created_unix_ms: now_ms(),
            network,
            ready_ms: None,
            state: State::Running,
            stopped_unix_ms: None,
            id,
            state_dir,
            jail_dir,
        };
        let made = (|| {
            vm.save()?;
            // The record names the network before it exists, so removing the
            // VM cleans up whatever part of it was created.
            if let Some(network) = &vm.network {
                network.create(uid)?;
            }
            Ok(())
        })();
        drop(guard);
        let made = made.and_then(|()| vm.fill_jail());
        if let Err(e) = made {
            let _ = vm.remove();
            if let Some(alloc) = alloc {
                alloc.release(&vm);
            }
            return Err(e);
        }
        Ok(vm)
    }

    /// Picks the id (and makes its state directory), user id and network
    /// slot that `taken` doesn't hold.
    fn pick(
        host: &Host,
        spec: &Spec,
        taken: &Taken,
    ) -> io::Result<(u32, String, PathBuf, Option<Network>)> {
        let uid = free_uid(&taken.uids)?;
        let (id, state_dir) = loop {
            let id = random_id()?;
            if taken.ids.contains(&id) {
                continue;
            }
            let dir = host.state_root.join(&id);
            match fs::create_dir(&dir) {
                Ok(()) => break (id, dir),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        };
        let network = match &spec.network {
            Some(spec) => {
                let slot = net::free_slot(taken.slots.iter().copied())?;
                Some(Network::new(&id, slot, spec))
            }
            None => None,
        };
        Ok((uid, id, state_dir, network))
    }

    /// Puts the kernel, disk and Firecracker config into the jail.
    fn fill_jail(&mut self) -> io::Result<()> {
        fs::create_dir_all(&self.chroot)?;
        link_or_copy(&self.kernel, &self.chroot.join("vmlinux"))?;
        let disk = self.chroot.join("rootfs.ext4");
        if self.kept_disk().exists() {
            fs::rename(self.kept_disk(), disk)?;
        } else {
            reflink(&self.rootfs, &disk, self.uid)?;
        }
        let mut boot_args = BOOT_ARGS.to_string();
        let mut interfaces = Vec::new();
        if let Some(network) = &self.network {
            boot_args.push(' ');
            boot_args.push_str(&network.boot_arg());
            interfaces.push(serde_json::json!({
                "iface_id": "eth0",
                "host_dev_name": network.tap,
                "guest_mac": network.guest_mac(),
            }));
        }
        let config = serde_json::json!({
            "boot-source": {
                "kernel_image_path": "/vmlinux",
                "boot_args": boot_args,
            },
            "drives": [{
                "drive_id": "root",
                "path_on_host": "/rootfs.ext4",
                "is_root_device": true,
                "is_read_only": false,
            }],
            "machine-config": {
                "vcpu_count": self.vcpus,
                "mem_size_mib": self.mem_mib,
            },
            "network-interfaces": interfaces,
            "vsock": {
                "guest_cid": GUEST_CID,
                "uds_path": "/v.sock",
            },
        });
        fs::write(
            self.chroot.join("vm.json"),
            serde_json::to_vec_pretty(&config).map_err(io::Error::other)?,
        )
    }

    /// Starts the jailer, which sets up the jail and execs Firecracker.
    fn launch(&mut self, host: &Host) -> io::Result<()> {
        let firecracker = fs::canonicalize(&host.firecracker)?;
        let exec_name = firecracker.file_name().unwrap().to_owned();
        let console = File::create(self.console_log())?;
        let memory_max = (u64::from(self.mem_mib) + MEMORY_OVERHEAD_MIB) << 20;
        let chroot_base = self
            .jail_dir
            .parent()
            .and_then(Path::parent)
            .expect("jail dir is <jailer root>/<exec name>/<id>");

        let mut jailer = Command::new(&host.jailer);
        jailer
            .arg("--id")
            .arg(&self.id)
            .arg("--exec-file")
            .arg(&firecracker)
            .arg("--uid")
            .arg(self.uid.to_string())
            .arg("--gid")
            .arg(self.uid.to_string())
            .arg("--chroot-base-dir")
            .arg(chroot_base)
            .args(["--cgroup-version", "2", "--parent-cgroup", PARENT_CGROUP])
            .arg("--cgroup")
            .arg(format!("memory.max={memory_max}"))
            .arg("--new-pid-ns")
            .args(["--", "--api-sock", "/api.sock", "--config-file", "/vm.json"])
            .stdin(Stdio::null())
            .stdout(console.try_clone()?)
            .stderr(console);
        // Its own session: the VM outlives this process and is not hit by
        // signals sent to the caller's terminal.
        // SAFETY: setsid is async-signal-safe.
        unsafe {
            jailer.pre_exec(|| {
                rustix::process::setsid()?;
                Ok(())
            });
        }
        // With a new PID namespace, the jailer forks Firecracker into it,
        // writes its host pid to a file, and exits.
        let status = jailer
            .status()
            .map_err(|e| with_path(e, "jailer", &host.jailer))?;
        if !status.success() {
            return Err(io::Error::other(format!("jailer failed: {status}")));
        }
        let pid_file = self
            .chroot
            .join(format!("{}.pid", exec_name.to_string_lossy()));
        let pid = fs::read_to_string(&pid_file)
            .map_err(|e| with_path(e, "pid file", &pid_file))?
            .trim()
            .parse()
            .map_err(|e| io::Error::other(format!("bad pid file: {e}")))?;
        self.pid = Some(pid);
        self.save()
    }

    async fn wait_ready(&self, started: Instant) -> io::Result<Duration> {
        let deadline = started + READY_TIMEOUT;
        loop {
            let attempt = tokio::time::timeout(Duration::from_secs(1), async {
                let stream = agent::connect(&self.vsock, AGENT_PORT).await?;
                agent::ping(stream).await
            });
            if let Ok(Ok(_)) = attempt.await {
                return Ok(started.elapsed());
            }
            if !self.is_running() {
                return Err(io::Error::other("VM exited during boot"));
            }
            if Instant::now() > deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("agent not ready after {} s", READY_TIMEOUT.as_secs()),
                ));
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn save(&self) -> io::Result<()> {
        let data = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let tmp = self.state_dir.join("vm.json.tmp");
        fs::write(&tmp, data)?;
        fs::rename(tmp, self.state_dir.join("vm.json"))
    }

    fn console_tail(&self) -> String {
        let Ok(mut file) = File::open(self.console_log()) else {
            return String::new();
        };
        let len = file.metadata().map_or(0, |m| m.len());
        let _ = file.seek(SeekFrom::Start(len.saturating_sub(4096)));
        let mut buf = Vec::new();
        let _ = file.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    }
}

/// Lists the VMs that have a record, running or not.
pub fn list(host: &Host) -> io::Result<Vec<Vm>> {
    let entries = match fs::read_dir(&host.state_root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut vms = Vec::new();
    for entry in entries {
        let id = entry?.file_name();
        if let Some(id) = id.to_str()
            && validate_id(id).is_ok()
            && let Ok(vm) = Vm::load(host, id)
        {
            vms.push(vm);
        }
    }
    vms.sort_by_key(|vm| vm.created_unix_ms);
    Ok(vms)
}

/// The lowest user id no existing VM holds.
fn free_uid(taken: &HashSet<u32>) -> io::Result<u32> {
    (UID_BASE..UID_BASE + UID_COUNT)
        .find(|uid| !taken.contains(uid))
        .ok_or_else(|| io::Error::other("no free VM user ids"))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn random_id() -> io::Result<String> {
    let mut bytes = [0u8; 4];
    rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Ids are 8 lowercase hex characters. Checking them keeps a caller's id
/// from naming a path outside the state directory.
fn validate_id(id: &str) -> io::Result<()> {
    if id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a VM id: {id:?}"),
        ))
    }
}

/// A copy-on-write copy of `src`, writable only by `uid`. Fails rather than
/// falling back to a full copy: the storage is set up for reflinks, so a
/// failure means something is wrong.
fn reflink(src: &Path, dest: &Path, uid: u32) -> io::Result<()> {
    let src_file = File::open(src)?;
    let dest_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dest)?;
    rustix::fs::ioctl_ficlone(&dest_file, &src_file).map_err(|e| {
        io::Error::new(
            io::Error::from(e).kind(),
            format!(
                "cannot reflink {} to {}: {e}",
                src.display(),
                dest.display()
            ),
        )
    })?;
    let owner = rustix::fs::Uid::from_raw(uid);
    let group = rustix::fs::Gid::from_raw(uid);
    rustix::fs::fchown(&dest_file, Some(owner), Some(group))?;
    Ok(())
}

/// Hard-links a read-only file into the jail, or copies it if it lives on
/// another filesystem.
fn link_or_copy(src: &Path, dest: &Path) -> io::Result<()> {
    match fs::hard_link(src, dest) {
        Err(e) if e.raw_os_error() == Some(rustix::io::Errno::XDEV.raw_os_error()) => {
            fs::copy(src, dest).map(|_| ())
        }
        result => result,
    }
}

fn remove_dir_all_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn with_path(e: io::Error, what: &str, path: &Path) -> io::Error {
    io::Error::new(e.kind(), format!("{what} {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_eight_hex_characters() {
        let id = random_id().unwrap();
        assert!(validate_id(&id).is_ok(), "{id}");
    }

    #[test]
    fn records_without_a_state_read_as_running_and_stopped_ones_round_trip() {
        assert_eq!(State::default(), State::Running);
        assert_eq!(
            serde_json::to_string(&State::Stopped).unwrap(),
            "\"stopped\""
        );
        assert_eq!(State::Stopped.as_str(), "stopped");
        let s: State = serde_json::from_str("\"running\"").unwrap();
        assert_eq!(s, State::Running);
    }

    #[test]
    fn a_vm_without_a_process_is_stopped() {
        let vm = Vm {
            id: "0000000a".into(),
            uid: UID_BASE,
            pid: None,
            chroot: "/nonexistent/j/root".into(),
            vsock: PathBuf::new(),
            cgroup: "/nonexistent/cg".into(),
            kernel: PathBuf::new(),
            rootfs: PathBuf::new(),
            vcpus: 1,
            mem_mib: 128,
            created_unix_ms: 0,
            network: None,
            ready_ms: None,
            state: State::Running,
            stopped_unix_ms: None,
            state_dir: PathBuf::new(),
            jail_dir: PathBuf::new(),
        };
        assert_eq!(vm.state(), State::Stopped);
    }

    fn record(id: &str, uid: u32, slot: Option<u32>) -> Vm {
        let mut vm = Vm {
            id: id.into(),
            uid,
            pid: None,
            chroot: "/nonexistent/j/root".into(),
            vsock: PathBuf::new(),
            cgroup: "/nonexistent/cg".into(),
            kernel: PathBuf::new(),
            rootfs: PathBuf::new(),
            vcpus: 1,
            mem_mib: 128,
            created_unix_ms: 0,
            network: None,
            ready_ms: None,
            state: State::Stopped,
            stopped_unix_ms: None,
            state_dir: PathBuf::new(),
            jail_dir: PathBuf::new(),
        };
        vm.network = slot.map(|slot| Network::new(id, slot, &NetSpec::default()));
        vm
    }

    #[test]
    fn allocations_are_rebuilt_from_records_and_given_back() {
        let a = record("0000000a", UID_BASE, Some(0));
        let b = record("0000000b", UID_BASE + 1, None);
        let alloc = Allocations::from_records(&[a.clone(), b]);
        {
            let taken = alloc.lock();
            assert_eq!(free_uid(&taken.uids).unwrap(), UID_BASE + 2);
            assert_eq!(net::free_slot(taken.slots.iter().copied()).unwrap(), 1);
            assert!(taken.ids.contains("0000000a") && taken.ids.contains("0000000b"));
        }
        alloc.release(&a);
        let taken = alloc.lock();
        assert_eq!(free_uid(&taken.uids).unwrap(), UID_BASE);
        assert_eq!(net::free_slot(taken.slots.iter().copied()).unwrap(), 0);
        assert!(!taken.ids.contains("0000000a"));
    }

    #[test]
    fn ids_that_could_escape_are_rejected() {
        for id in ["../etc00", "ABCDEF12", "abc", "abcdef123", "abcdefg1", ""] {
            assert!(validate_id(id).is_err(), "{id:?} accepted");
        }
    }
}
