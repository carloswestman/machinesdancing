//! Real jailed VMs on the host: boot, use through the agent, remove.
//!
//! Needs root and an image built with the agent (scripts/build-rootfs), so
//! these are ignored by default. Run them with:
//!
//!     JETE_RUN_SUDO=1 cargo test --test vm -- --ignored --nocapture

use std::fs;
use std::path::Path;

use jete::agent::{self, AGENT_PORT};
use jete::vm::{self, Host, Spec, UID_BASE, Vm};
use jete_protocol::{Exec, WindowSize};

/// Removes the VM when dropped, so a failing test leaves nothing running.
struct Cleanup(Vm);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = self.0.remove();
    }
}

async fn start() -> Cleanup {
    let vm = Vm::start(&Host::default(), &Spec::default()).await.unwrap();
    eprintln!("{}: time-to-ready {} ms", vm.id, vm.ready_ms.unwrap());
    Cleanup(vm)
}

async fn exec(vm: &Vm, argv: &[&str], tty: Option<WindowSize>) -> (i32, String) {
    let stream = agent::connect(&vm.vsock, AGENT_PORT).await.unwrap();
    let exec = Exec {
        argv: argv.iter().map(|s| s.to_string()).collect(),
        env: Vec::new(),
        cwd: None,
        tty,
    };
    let mut out = Vec::new();
    let status = agent::exec(stream, exec, &b""[..], &mut out, tokio::io::sink(), None)
        .await
        .unwrap();
    (status.code.unwrap(), String::from_utf8(out).unwrap())
}

/// Running, as opposed to gone or a zombie waiting for init to reap it.
fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        !stat
            .rsplit(')')
            .next()
            .unwrap()
            .trim_start()
            .starts_with('Z')
    })
}

fn proc_status(pid: u32, field: &str) -> String {
    fs::read_to_string(format!("/proc/{pid}/status"))
        .unwrap()
        .lines()
        .find_map(|l| {
            l.strip_prefix(&format!("{field}:"))
                .map(|v| v.trim().to_string())
        })
        .unwrap()
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn a_vm_boots_jailed_runs_commands_and_is_removed_without_a_trace() {
    let guard = start().await;
    let vm = &guard.0;
    let pid = vm.pid.unwrap();
    assert!(vm.is_running());

    // Jailed: its own user, cgroup with a memory cap, PID namespace and root.
    let uid = proc_status(pid, "Uid");
    assert!(uid.starts_with(&format!("{0}\t{0}", vm.uid)), "uid {uid}");
    assert!(vm.uid >= UID_BASE);
    let memory_max = fs::read_to_string(vm.cgroup.join("memory.max")).unwrap();
    assert_eq!(memory_max.trim(), ((512u64 + 128) << 20).to_string());
    let nspid = proc_status(pid, "NSpid");
    assert!(
        nspid.ends_with("\t1"),
        "not PID 1 in its namespace: {nspid}"
    );
    // Its root is the jail (pivoted to, so the link reads "/"): the jail's
    // files are there and the host's are not.
    let root = Path::new("/proc").join(pid.to_string()).join("root");
    assert!(root.join("v.sock").exists() && root.join("rootfs.ext4").exists());
    assert!(!root.join("etc").exists(), "the host's /etc is visible");

    // The guest, through the agent.
    let (code, out) = exec(vm, &["uname", "-r"], None).await;
    assert!(code == 0 && out.starts_with("6.18.56"), "{out:?}");
    let (_, out) = exec(vm, &["cat", "/proc/1/comm"], None).await;
    assert_eq!(out.trim(), "systemd");
    let (_, out) = exec(vm, &["id", "-un"], None).await;
    assert_eq!(out.trim(), "root");
    let size = WindowSize {
        rows: 40,
        cols: 120,
    };
    let (_, out) = exec(vm, &["stty", "size"], Some(size)).await;
    assert_eq!(out.trim(), "40 120");
    let (code, out) = exec(vm, &["systemctl", "is-system-running", "--wait"], None).await;
    assert_eq!((code, out.trim()), (0, "running"));

    // Removed: nothing left behind.
    vm.remove().unwrap();
    assert!(!vm.is_running());
    assert!(!alive(pid), "process {pid} survived");
    assert!(!vm.cgroup.exists(), "cgroup left behind");
    assert!(!vm.chroot.parent().unwrap().exists(), "jail left behind");
    let gone = Vm::load(&Host::default(), &vm.id).unwrap_err();
    assert_eq!(gone.kind(), std::io::ErrorKind::NotFound);
    // Removing again is harmless.
    vm.remove().unwrap();
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn vms_get_their_own_ids_and_users() {
    let (a, b) = tokio::join!(start(), start());
    let (a, b) = (&a.0, &b.0);
    assert_ne!(a.id, b.id);
    assert_ne!(a.uid, b.uid);
    assert_ne!(a.chroot, b.chroot);

    // Each guest has its own disk: a file written in one is not in the other.
    let (code, _) = exec(a, &["touch", "/root/only-in-a"], None).await;
    assert_eq!(code, 0);
    let (code, _) = exec(b, &["test", "-e", "/root/only-in-a"], None).await;
    assert_eq!(code, 1);

    let ids: Vec<String> = vm::list(&Host::default())
        .unwrap()
        .into_iter()
        .map(|vm| vm.id)
        .collect();
    assert!(ids.contains(&a.id) && ids.contains(&b.id), "{ids:?}");

    a.remove().unwrap();
    assert!(b.is_running(), "removing one VM stopped another");
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn a_vm_that_fails_to_boot_is_cleaned_up() {
    // Not a kernel: Firecracker exits during boot.
    let spec = Spec {
        kernel: "/etc/hostname".into(),
        ..Spec::default()
    };
    let err = Vm::start(&Host::default(), &spec).await.unwrap_err();
    assert!(err.to_string().contains("exited during boot"), "{err}");
    let left: Vec<Vm> = vm::list(&Host::default())
        .unwrap()
        .into_iter()
        .filter(|vm| vm.kernel == Path::new("/etc/hostname"))
        .collect();
    assert!(left.is_empty(), "left behind: {left:?}");
}

/// The guest connects to the host on a vsock port; it arrives at the VM's
/// listener path for that port, made by the caller and owned by the VM's
/// user. Its record says where the vsock is.
#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn the_guest_reaches_a_listener_at_its_vsock_path() {
    use std::os::unix::fs::{PermissionsExt, chown};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let guard = start().await;
    let vm = &guard.0;
    assert_eq!(Vm::load(&Host::default(), &vm.id).unwrap().vsock, vm.vsock);

    let path = vm.vsock_listener(1025);
    assert_eq!(path, vm.chroot.join("v.sock_1025"));
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    chown(&path, Some(vm.uid), Some(vm.uid)).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let served = tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        let mut got = vec![0; 4];
        conn.read_exact(&mut got).await.unwrap();
        conn.write_all(b"pong").await.unwrap();
        got
    });

    // Python's AF_VSOCK; the guest image has python3.
    let client = "import socket; s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM); \
                  s.connect((2, 1025)); s.sendall(b'ping'); print(s.recv(4).decode())";
    let (code, out) = exec(
        vm,
        &["runuser", "-u", "agent", "--", "python3", "-c", client],
        None,
    )
    .await;
    assert_eq!((code, out.trim()), (0, "pong"));
    assert_eq!(served.await.unwrap(), b"ping");
}

// Stop and start (parking): a stopped VM keeps its disk, id, user and address.

use jete::net::NetSpec;
use jete::vm::State;

fn networked() -> Spec {
    Spec {
        network: Some(NetSpec {
            egress_proxy: Some(47031),
            ..NetSpec::default()
        }),
        ..Spec::default()
    }
}

async fn start_networked() -> Cleanup {
    let vm = Vm::start(&Host::default(), &networked()).await.unwrap();
    eprintln!("{}: time-to-ready {} ms", vm.id, vm.ready_ms.unwrap());
    Cleanup(vm)
}

async fn stop(vm: &mut Vm) {
    let out = vm.stop().await.unwrap();
    eprintln!(
        "{}: stop took {} ms, clean: {}, {:?}",
        vm.id,
        out.took.as_millis(),
        out.clean,
        out.warnings
    );
    assert!(!out.already_stopped);
    assert!(out.clean, "fell back to the kill: {:?}", out.warnings);
}

async fn restart(vm: &mut Vm) {
    vm.restart(&Host::default()).await.unwrap();
    eprintln!(
        "{}: start, time-to-ready {} ms",
        vm.id,
        vm.ready_ms.unwrap()
    );
}

fn listed_state(id: &str) -> State {
    let vms = vm::list(&Host::default()).unwrap();
    // As `jete ls` does: the process decides, not the record.
    vms.iter().find(|v| v.id == id).unwrap().state()
}

/// The guest has `addr` configured on its interface, as its kernel reports
/// it in /proc/net/fib_trie (the image has no `ip`).
async fn assert_guest_address(vm: &Vm, addr: &str) {
    let (_, trie) = exec(vm, &["cat", "/proc/net/fib_trie"], None).await;
    let local = trie.lines().any(|l| l.trim() == format!("|-- {addr}"));
    assert!(local, "{addr} not configured in the guest:\n{trie}");
}

/// Nothing of a running VM is left: process, cgroup, tap and rules.
fn assert_not_running(vm: &Vm, pid: u32) {
    assert!(!alive(pid), "process {pid} survived");
    assert!(!vm.cgroup.exists(), "cgroup left behind");
    if let Some(net) = &vm.network {
        assert!(!net.exists().unwrap(), "tap or rules left behind");
    }
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn a_stopped_vm_keeps_its_disk_and_starts_again_as_it_was() {
    let mut guard = start_networked().await;
    let vm = &mut guard.0;
    let (id, uid, net, pid) = (
        vm.id.clone(),
        vm.uid,
        vm.network.clone().unwrap(),
        vm.pid.unwrap(),
    );
    assert_eq!(listed_state(&id), State::Running);
    assert_guest_address(vm, &net.guest.to_string()).await;
    let (code, _) = exec(vm, &["sh", "-c", "echo kept > /root/file && sync"], None).await;
    assert_eq!(code, 0);

    stop(vm).await;
    assert_not_running(vm, pid);
    assert_eq!(listed_state(&id), State::Stopped);
    // The jail, state and record stay.
    assert!(vm.chroot.join("rootfs.ext4").exists(), "disk gone");
    let record = Vm::load(&Host::default(), &id).unwrap();
    assert_eq!((record.state, record.uid), (State::Stopped, uid));
    assert!(record.stopped_unix_ms.is_some());
    // Stopping again is a no-op that says so.
    assert!(vm.stop().await.unwrap().already_stopped);

    restart(vm).await;
    assert_eq!(listed_state(&id), State::Running);
    assert_eq!((vm.id.as_str(), vm.uid), (id.as_str(), uid));
    assert_eq!(vm.network.as_ref().unwrap(), &net);
    let (_, out) = exec(vm, &["cat", "/root/file"], None).await;
    assert_eq!(out, "kept\n", "the disk didn't survive");
    assert_guest_address(vm, &net.guest.to_string()).await;
    let uid_now = proc_status(vm.pid.unwrap(), "Uid");
    assert!(uid_now.starts_with(&format!("{uid}\t{uid}")), "{uid_now}");
    assert!(net.exists().unwrap(), "no tap or rules after start");
    // Starting a running VM is an error that says so.
    let err = vm.restart(&Host::default()).await.unwrap_err();
    assert!(err.to_string().contains("already running"), "{err}");
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn a_stopped_vms_address_and_user_stay_reserved() {
    let mut a = start_networked().await;
    let (uid, net) = (a.0.uid, a.0.network.clone().unwrap());
    stop(&mut a.0).await;

    let b = start_networked().await;
    assert_ne!(b.0.uid, uid, "a new VM took the stopped VM's user");
    assert_ne!(
        b.0.network.as_ref().unwrap().guest,
        net.guest,
        "a new VM took the stopped VM's address"
    );
    restart(&mut a.0).await;
    assert_eq!(a.0.uid, uid);
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn stop_flushes_the_disk_without_the_guest_syncing() {
    let mut guard = start().await;
    let vm = &mut guard.0;
    // No sync here: the write sits in the guest's page cache.
    let (code, _) = exec(
        vm,
        &[
            "sh",
            "-c",
            "head -c 4000000 /dev/urandom > /root/big && cksum < /root/big > /root/sum",
        ],
        None,
    )
    .await;
    assert_eq!(code, 0);
    let (_, before) = exec(vm, &["cat", "/root/sum"], None).await;
    stop(vm).await;
    restart(vm).await;
    let (_, after) = exec(vm, &["sh", "-c", "cksum < /root/big"], None).await;
    assert_eq!(before, after);
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn a_vm_left_by_a_reboot_is_stopped_and_starts_again() {
    let mut guard = start_networked().await;
    let vm = &mut guard.0;
    let (id, net, pid) = (vm.id.clone(), vm.network.clone().unwrap(), vm.pid.unwrap());
    let (code, _) = exec(vm, &["sh", "-c", "echo kept > /root/file && sync"], None).await;
    assert_eq!(code, 0);

    // As a reboot leaves it: no process, no tap; the record, jail and the
    // rest of the host state as they were.
    let status = std::process::Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    while alive(pid) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let status = std::process::Command::new("/usr/sbin/ip")
        .args(["link", "delete", &net.tap])
        .status()
        .unwrap();
    assert!(status.success());

    assert_eq!(listed_state(&id), State::Stopped);
    restart(vm).await;
    assert_eq!(listed_state(&id), State::Running);
    let (_, out) = exec(vm, &["cat", "/root/file"], None).await;
    assert_eq!(out, "kept\n");
}

#[tokio::test]
#[ignore = "needs root and an image with jete-agent; see the file comment"]
async fn removing_a_stopped_vm_leaves_nothing() {
    let mut guard = start_networked().await;
    let vm = &mut guard.0;
    let pid = vm.pid.unwrap();
    stop(vm).await;
    vm.remove().unwrap();
    assert_not_running(vm, pid);
    assert!(!vm.chroot.parent().unwrap().exists(), "jail left behind");
    let gone = Vm::load(&Host::default(), &vm.id).unwrap_err();
    assert_eq!(gone.kind(), std::io::ErrorKind::NotFound);
}
