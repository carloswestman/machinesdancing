//! The daemon's protocol, over a real Unix socket, with no VM: what it
//! refuses and how it answers when there is nothing to run.

use std::path::{Path, PathBuf};

use jete::client;
use jete::daemon::{self, Daemon};
use jete::vm::Host;
use jete_protocol::{self as proto, Call, DaemonOp, Frame};
use tokio::net::UnixStream;

/// A daemon over an empty state directory, on a socket in a temporary
/// directory. Both go with `dir`.
struct Served {
    dir: PathBuf,
    socket: PathBuf,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `bind` sets the process's umask for a moment, which would give a
/// directory another test makes then a mode it can't enter.
static BINDING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serve(name: &str) -> Served {
    serve_limited(name, None)
}

fn serve_limited(name: &str, max_vms: Option<usize>) -> Served {
    let _binding = BINDING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("jete-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("state")).unwrap();
    let host = Host {
        state_root: dir.join("state"),
        jailer_root: dir.join("jailer"),
        ..Host::default()
    };
    let socket = dir.join("run").join("jete.sock");
    let daemon = Daemon::with_limit(host, max_vms).unwrap();
    let listener = daemon::bind(&socket, None).unwrap();
    let task = tokio::spawn(async move {
        let _ = daemon.serve(listener).await;
    });
    Served { dir, socket, task }
}

async fn raw(socket: &Path, first: Frame) -> Option<Frame> {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    proto::write_frame(&mut stream, &first).await.unwrap();
    proto::read_frame(&mut stream).await.unwrap()
}

fn error_of(frame: Option<Frame>) -> String {
    match frame {
        Some(Frame::Error(msg)) => msg,
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn the_socket_is_for_its_group_only() {
    use std::os::unix::fs::PermissionsExt;
    let served = serve("mode");
    let mode = std::fs::metadata(&served.socket)
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o660);
}

#[tokio::test]
async fn ls_of_nothing_is_an_empty_list_with_the_hosts_slots() {
    let served = serve("ls");
    let ls: daemon::Listing = client::call(&served.socket, DaemonOp::Ls).await.unwrap();
    assert!(ls.vms.is_empty());
    assert_eq!((ls.max_vms, ls.running), (None, 0));

    let limited = serve_limited("ls-limited", Some(3));
    let ls: serde_json::Value = client::call(&limited.socket, DaemonOp::Ls).await.unwrap();
    assert_eq!(ls["max_vms"], 3);
    assert_eq!(ls["running"], 0);
}

#[tokio::test]
async fn a_host_with_no_room_refuses_run_and_start_with_its_own_error() {
    // No VM is needed: with no slot at all, both are refused before anything
    // is made or booted.
    let served = serve_limited("no-room", Some(0));
    let spec = proto::RunSpec {
        kernel: None,
        rootfs: None,
        vcpus: 1,
        mem_mib: 128,
        allow: Vec::new(),
        host_ports: Vec::new(),
        dns: None,
        egress_proxy: None,
    };
    let err = client::call::<serde_json::Value>(&served.socket, DaemonOp::Run(spec))
        .await
        .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::QuotaExceeded);
    assert_eq!(err.to_string(), "the host runs its 0 VMs (max_vms)");

    // A stopped VM, from a record.
    let id = "0000000b";
    let dir = served.dir.join("state").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("vm.json"),
        serde_json::json!({
            "id": id, "uid": 300000, "pid": null, "chroot": "/nonexistent/j/root",
            "cgroup": "/nonexistent/cg", "kernel": "/k", "rootfs": "/r", "vcpus": 1,
            "mem_mib": 128, "created_unix_ms": 0, "state": "stopped",
        })
        .to_string(),
    )
    .unwrap();
    let err = client::call::<serde_json::Value>(&served.socket, DaemonOp::Start { id: id.into() })
        .await
        .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::QuotaExceeded, "{err}");
}

#[tokio::test]
async fn calls_on_a_missing_vm_say_so() {
    let served = serve("missing");
    for op in [
        DaemonOp::Inspect {
            id: "0000000a".into(),
        },
        DaemonOp::Stop {
            id: "0000000a".into(),
        },
        DaemonOp::Start {
            id: "0000000a".into(),
        },
        DaemonOp::Rm {
            id: "0000000a".into(),
        },
    ] {
        let err = client::call::<serde_json::Value>(&served.socket, op)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "no VM 0000000a");
    }
    let err = client::call::<serde_json::Value>(
        &served.socket,
        DaemonOp::Rm {
            id: "../../etc".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("not a VM id"), "{err}");
}

#[tokio::test]
async fn a_wrong_version_is_refused() {
    let served = serve("version");
    let call = Call {
        version: proto::DAEMON_VERSION + 1,
        op: DaemonOp::Ls,
    };
    let msg = error_of(raw(&served.socket, Frame::Call(call)).await);
    assert!(msg.contains("unsupported protocol version"), "{msg}");
}

#[tokio::test]
async fn anything_but_a_call_first_is_refused() {
    let served = serve("first");
    let msg = error_of(raw(&served.socket, Frame::Stdin(b"hi".to_vec())).await);
    assert_eq!(msg, "expected a call");
}

#[tokio::test]
async fn unknown_fields_and_ops_are_refused() {
    let served = serve("strict");
    for payload in [
        &br#"{"version":1,"op":"ls","sudo":true}"#[..],
        &br#"{"version":1,"op":"reboot"}"#[..],
    ] {
        let mut stream = UnixStream::connect(&served.socket).await.unwrap();
        let mut buf = ((payload.len() + 1) as u32).to_be_bytes().to_vec();
        buf.push(6);
        buf.extend_from_slice(payload);
        tokio::io::AsyncWriteExt::write_all(&mut stream, &buf)
            .await
            .unwrap();
        let msg = error_of(proto::read_frame(&mut stream).await.unwrap());
        assert!(msg.contains("malformed frame"), "{msg}");
    }
}

#[tokio::test]
async fn an_oversized_frame_is_refused() {
    let served = serve("big");
    let mut stream = UnixStream::connect(&served.socket).await.unwrap();
    let len = (proto::MAX_PAYLOAD as u32 + 2).to_be_bytes();
    tokio::io::AsyncWriteExt::write_all(&mut stream, &len)
        .await
        .unwrap();
    let msg = error_of(proto::read_frame(&mut stream).await.unwrap());
    assert!(msg.contains("too large"), "{msg}");
}

#[tokio::test]
async fn exec_in_a_missing_vm_is_an_error_not_a_hang() {
    let served = serve("exec");
    let exec = proto::Exec {
        argv: vec!["true".into()],
        env: Vec::new(),
        cwd: None,
        tty: None,
    };
    let err = client::session(
        &served.socket,
        DaemonOp::Exec {
            id: "0000000a".into(),
            exec,
        },
        tokio::io::empty(),
        tokio::io::sink(),
        tokio::io::sink(),
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(err.to_string(), "no VM 0000000a");
}

#[tokio::test]
async fn bad_run_specs_are_refused_before_anything_is_made() {
    let served = serve("run");
    let spec = |allow: &[&str], dns: Option<&str>| proto::RunSpec {
        kernel: None,
        rootfs: None,
        vcpus: 1,
        mem_mib: 128,
        allow: allow.iter().map(|s| s.to_string()).collect(),
        host_ports: Vec::new(),
        dns: dns.map(str::to_string),
        egress_proxy: None,
    };
    for (spec, expect) in [
        (spec(&["nope"], None), "not an IPv4 address or CIDR block"),
        (spec(&[], Some("1.1.1.1")), "--dns needs a network"),
        (spec(&["1.1.1.1"], Some("x")), "not an IPv4 address"),
    ] {
        let err = client::call::<serde_json::Value>(&served.socket, DaemonOp::Run(spec))
            .await
            .unwrap_err();
        assert!(err.to_string().contains(expect), "{err}");
    }
    assert_eq!(
        std::fs::read_dir(served.dir.join("state")).unwrap().count(),
        0
    );
}

#[tokio::test]
async fn a_second_daemon_will_not_take_the_socket_but_a_stale_one_is_replaced() {
    let served = serve("twice");
    let _binding = BINDING.lock().unwrap();
    let err = daemon::bind(&served.socket, None).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);

    // A socket file nobody listens on, left by a daemon that died.
    let stale = served.dir.join("stale.sock");
    drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
    assert!(stale.exists());
    daemon::bind(&stale, None).unwrap();
}

#[tokio::test]
async fn with_no_daemon_the_client_says_so() {
    let dir = std::env::temp_dir().join(format!("jete-test-none-{}", std::process::id()));
    let err = client::call::<serde_json::Value>(&dir.join("jete.sock"), DaemonOp::Ls)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no jete daemon at"), "{err}");
}

#[tokio::test]
async fn events_end_when_the_client_goes_and_the_daemon_carries_on() {
    let served = serve("events");
    let stream = UnixStream::connect(&served.socket).await.unwrap();
    let mut stream = stream;
    proto::write_frame(&mut stream, &Frame::Call(Call::new(DaemonOp::Events)))
        .await
        .unwrap();
    drop(stream);
    let ls: daemon::Listing = client::call(&served.socket, DaemonOp::Ls).await.unwrap();
    assert!(ls.vms.is_empty());
}
