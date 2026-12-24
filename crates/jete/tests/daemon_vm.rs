//! The daemon with real VMs: it runs in the test, on its own socket, over
//! the host's real state directory. Needs root and an image built with the
//! agent (scripts/build-rootfs), so these are ignored by default:
//!
//!     JETE_RUN_SUDO=1 cargo test --test daemon_vm -- --ignored --nocapture

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jete::client;
use jete::daemon::{self, Daemon};
use jete::vm::{Host, Vm};
use jete_protocol::{DaemonOp, Event, EventKind, Exec, RunSpec, StopReply};
use tokio::sync::mpsc;

struct Served {
    dir: PathBuf,
    socket: PathBuf,
    daemon: Arc<Daemon>,
    /// Roots made for this daemon, removed with it.
    roots: Option<PathBuf>,
    task: tokio::task::JoinHandle<()>,
}

impl Served {
    fn start(name: &str) -> Served {
        Served::start_limited(name, None)
    }

    /// A daemon that runs at most `max_vms` VMs, over a state directory of
    /// its own, so the host's other VMs don't count.
    fn start_limited(name: &str, max_vms: Option<usize>) -> Served {
        let dir = std::env::temp_dir().join(format!("jete-vm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("jete.sock");
        let mut roots = None;
        let host = match max_vms {
            None => Host::default(),
            // Beside the real roots: the jail links the kernel and disk
            // from /var/lib/vms/images, which needs the same filesystem.
            Some(_) => {
                let real = Host::default();
                let beside = real
                    .state_root
                    .parent()
                    .unwrap()
                    .join(format!("review-{name}-{}", std::process::id()));
                std::fs::create_dir_all(beside.join("state")).unwrap();
                std::fs::create_dir_all(beside.join("jailer")).unwrap();
                roots = Some(beside.clone());
                Host {
                    state_root: beside.join("state"),
                    jailer_root: beside.join("jailer"),
                    ..real
                }
            }
        };
        let daemon = Daemon::with_limit(host, max_vms).unwrap();
        let listener = daemon::bind(&socket, None).unwrap();
        let serving = daemon.clone();
        let task = tokio::spawn(async move {
            let _ = serving.serve(listener).await;
        });
        Served {
            dir,
            socket,
            daemon,
            roots,
            task,
        }
    }

    /// Stops the daemon, as `systemctl restart jete` does, and starts a new
    /// one over the same state.
    fn restart(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_file(&self.socket);
        self.daemon = Daemon::new(Host::default()).unwrap();
        let listener = daemon::bind(&self.socket, None).unwrap();
        let serving = self.daemon.clone();
        self.task = tokio::spawn(async move {
            let _ = serving.serve(listener).await;
        });
    }

    async fn run(&self) -> Vm {
        let spec = RunSpec {
            kernel: None,
            rootfs: None,
            vcpus: 1,
            mem_mib: 256,
            allow: Vec::new(),
            host_ports: Vec::new(),
            dns: None,
            egress_proxy: None,
        };
        client::call(&self.socket, DaemonOp::Run(spec))
            .await
            .unwrap()
    }

    async fn rm(&self, id: &str) {
        let _: String = client::call(&self.socket, DaemonOp::Rm { id: id.into() })
            .await
            .unwrap();
    }

    async fn exec(&self, id: &str, argv: &[&str]) -> (i32, String) {
        let exec = Exec {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            env: Vec::new(),
            cwd: None,
            tty: None,
        };
        let mut out = Vec::new();
        let status = client::session(
            &self.socket,
            DaemonOp::Exec {
                id: id.into(),
                exec,
            },
            tokio::io::empty(),
            &mut out,
            tokio::io::sink(),
            None::<mpsc::Receiver<_>>,
        )
        .await
        .unwrap();
        (status.code.unwrap(), String::from_utf8(out).unwrap())
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.dir);
        if let Some(roots) = &self.roots {
            let _ = std::fs::remove_dir_all(roots);
        }
    }
}

#[tokio::test]
#[ignore]
async fn a_client_that_disconnects_mid_exec_leaves_no_process_in_the_guest() {
    let served = Served::start("disconnect");
    let vm = served.run().await;
    eprintln!("{}: time-to-ready {} ms", vm.id, vm.ready_ms.unwrap());

    let socket = served.socket.clone();
    let id = vm.id.clone();
    let session = tokio::spawn(async move {
        let exec = Exec {
            argv: vec!["sleep".into(), "600".into()],
            env: Vec::new(),
            cwd: None,
            tty: None,
        };
        let _ = client::session(
            &socket,
            DaemonOp::Exec { id, exec },
            tokio::io::empty(),
            tokio::io::sink(),
            tokio::io::sink(),
            None,
        )
        .await;
    });
    // Wait until the sleep runs in the guest, then kill the client.
    let mut running = false;
    for _ in 0..50 {
        let (_, out) = served.exec(&vm.id, &["ps", "-eo", "args"]).await;
        if out.contains("sleep 600") {
            running = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(running, "the sleep never started");
    session.abort();
    let _ = session.await;

    let mut gone = false;
    for _ in 0..50 {
        let (_, out) = served.exec(&vm.id, &["ps", "-eo", "args"]).await;
        if !out.contains("sleep 600") {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    served.rm(&vm.id).await;
    assert!(gone, "sleep 600 outlived its client");
}

#[tokio::test]
#[ignore]
async fn restarting_the_daemon_leaves_running_and_stopped_vms_as_they_were() {
    let mut served = Served::start("restart");
    let running = served.run().await;
    let stopped = served.run().await;
    let _: StopReply = client::call(
        &served.socket,
        DaemonOp::Stop {
            id: stopped.id.clone(),
        },
    )
    .await
    .unwrap();

    served.restart();

    let vms = client::call::<daemon::Listing>(&served.socket, DaemonOp::Ls)
        .await
        .unwrap()
        .vms;
    let state = |id: &str| {
        vms.iter()
            .find(|vm| vm.id == id)
            .map(|vm| vm.state.as_str())
    };
    assert_eq!(state(&running.id), Some("running"));
    assert_eq!(state(&stopped.id), Some("stopped"));
    let (code, out) = served.exec(&running.id, &["echo", "still here"]).await;
    assert_eq!((code, out.trim()), (0, "still here"));

    // The new daemon allocates around what it found.
    let third = served.run().await;
    assert!(![running.uid, stopped.uid].contains(&third.uid));
    for id in [&running.id, &stopped.id, &third.id] {
        served.rm(id).await;
    }
}

#[tokio::test]
#[ignore]
async fn runs_at_the_same_moment_get_different_ids_users_and_addresses() {
    let served = Served::start("concurrent");
    let net = |spec: &mut RunSpec| spec.allow = vec!["1.1.1.1".into()];
    let make = |served: &Served| {
        let socket = served.socket.clone();
        async move {
            let mut spec = RunSpec {
                kernel: None,
                rootfs: None,
                vcpus: 1,
                mem_mib: 256,
                allow: Vec::new(),
                host_ports: Vec::new(),
                dns: None,
                egress_proxy: None,
            };
            net(&mut spec);
            client::call::<Vm>(&socket, DaemonOp::Run(spec))
                .await
                .unwrap()
        }
    };
    let vms = futures_join(vec![make(&served), make(&served), make(&served)]).await;
    let ids: HashSet<_> = vms.iter().map(|vm| vm.id.clone()).collect();
    let uids: HashSet<_> = vms.iter().map(|vm| vm.uid).collect();
    let addresses: HashSet<_> = vms
        .iter()
        .map(|vm| vm.network.as_ref().unwrap().guest)
        .collect();
    for vm in &vms {
        served.rm(&vm.id).await;
    }
    assert_eq!((ids.len(), uids.len(), addresses.len()), (3, 3, 3));
}

/// Runs the futures together; their results in order.
async fn futures_join<T: Send + 'static>(
    futures: Vec<impl std::future::Future<Output = T> + Send + 'static>,
) -> Vec<T> {
    let tasks: Vec<_> = futures.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::new();
    for task in tasks {
        out.push(task.await.unwrap());
    }
    out
}

#[tokio::test]
#[ignore]
async fn events_report_start_stop_kill_from_outside_and_remove() {
    let served = Served::start("events");
    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let socket = served.socket.clone();
    tokio::spawn(async move {
        let _ = client::events(&socket, |event| {
            let _ = tx.send(event);
            Ok(())
        })
        .await;
    });
    // Let the subscription arrive before anything happens.
    tokio::time::sleep(Duration::from_millis(200)).await;

    async fn next(rx: &mut mpsc::UnboundedReceiver<Event>) -> (String, EventKind) {
        let event = tokio::time::timeout(Duration::from_secs(20), rx.recv())
            .await
            .expect("no event")
            .unwrap();
        (event.id, event.event)
    }

    let vm = served.run().await;
    assert_eq!(next(&mut rx).await, (vm.id.clone(), EventKind::Started));

    let _: StopReply = client::call(&served.socket, DaemonOp::Stop { id: vm.id.clone() })
        .await
        .unwrap();
    assert_eq!(next(&mut rx).await, (vm.id.clone(), EventKind::Stopped));

    let started: Vm = client::call(&served.socket, DaemonOp::Start { id: vm.id.clone() })
        .await
        .unwrap();
    assert_eq!(next(&mut rx).await, (vm.id.clone(), EventKind::Started));

    // Killed from outside: its Firecracker process.
    let status = std::process::Command::new("kill")
        .args(["-9", &started.pid.unwrap().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(next(&mut rx).await, (vm.id.clone(), EventKind::Exited));

    served.rm(&vm.id).await;
    assert_eq!(next(&mut rx).await, (vm.id.clone(), EventKind::Removed));
    // Removing what already exited is not a second exit.
    assert!(
        tokio::time::timeout(Duration::from_millis(500), rx.recv())
            .await
            .is_err()
    );
}

fn is_full(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::QuotaExceeded && e.to_string().ends_with("(max_vms)")
}

#[tokio::test]
#[ignore]
async fn the_daemon_refuses_vms_past_max_vms_and_a_stop_frees_a_slot() {
    let served = Served::start_limited("max-vms", Some(2));
    let a = served.run().await;
    let b = served.run().await;

    let spec = || RunSpec {
        kernel: None,
        rootfs: None,
        vcpus: 1,
        mem_mib: 256,
        allow: Vec::new(),
        host_ports: Vec::new(),
        dns: None,
        egress_proxy: None,
    };
    let err = client::call::<Vm>(&served.socket, DaemonOp::Run(spec()))
        .await
        .unwrap_err();
    assert!(is_full(&err), "{err}");

    // Stopping frees a slot; the stopped VM doesn't count, and waking it
    // takes one back.
    let _: StopReply = client::call(&served.socket, DaemonOp::Stop { id: a.id.clone() })
        .await
        .unwrap();
    let c = served.run().await;
    let err = client::call::<Vm>(&served.socket, DaemonOp::Start { id: a.id.clone() })
        .await
        .unwrap_err();
    assert!(is_full(&err), "{err}");
    let ls: daemon::Listing = client::call(&served.socket, DaemonOp::Ls).await.unwrap();
    assert_eq!((ls.max_vms, ls.running, ls.vms.len()), (Some(2), 2, 3));

    served.rm(&b.id).await;
    let _: Vm = client::call(&served.socket, DaemonOp::Start { id: a.id.clone() })
        .await
        .unwrap();
    for id in [&a.id, &c.id] {
        served.rm(id).await;
    }
}

#[tokio::test]
#[ignore]
async fn two_runs_at_once_for_the_last_slot_get_one() {
    let served = Served::start_limited("last-slot", Some(1));
    let attempt = |served: &Served| {
        let socket = served.socket.clone();
        async move {
            let spec = RunSpec {
                kernel: None,
                rootfs: None,
                vcpus: 1,
                mem_mib: 256,
                allow: Vec::new(),
                host_ports: Vec::new(),
                dns: None,
                egress_proxy: None,
            };
            client::call::<Vm>(&socket, DaemonOp::Run(spec)).await
        }
    };
    let results = futures_join(vec![attempt(&served), attempt(&served)]).await;
    let ok: Vec<_> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
    assert_eq!(ok.len(), 1, "{results:?}");
    let refused = results.iter().filter_map(|r| r.as_ref().err()).next();
    assert!(is_full(refused.unwrap()));
    served.rm(&ok[0].id).await;
}
