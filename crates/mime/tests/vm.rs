//! mime with a real VM: a guest's connections reach the service through the
//! socket `mime attach` makes, as that VM, whoever runs them in it.
//!
//! Needs root and a jete host (the guest is Python over AF_VSOCK, as the
//! image has python3 and needn't have mime). The service runs inside the
//! test, with its own directories, so it doesn't disturb an installed mime.
//! Ignored by default; run with:
//!
//!     JETE_RUN_SUDO=1 cargo test -p mime --test vm -- --ignored --nocapture

use std::path::{Path, PathBuf};
use std::time::Duration;

use jete::agent::{self, AGENT_PORT};
use jete::vm::{Host, Spec, Vm};
use jete_protocol::Exec;
use mime::proto::{Channel, Config, Request};
use serde_json::{Value, json};

struct Cleanup(Vm, PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = self.0.remove();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

async fn exec(vm: &Vm, argv: &[&str]) -> (i32, String) {
    let stream = agent::connect(&vm.vsock, AGENT_PORT).await.unwrap();
    let exec = Exec {
        argv: argv.iter().map(|s| s.to_string()).collect(),
        env: Vec::new(),
        cwd: None,
        tty: None,
    };
    let mut out = Vec::new();
    let status = agent::exec(stream, exec, &b""[..], &mut out, tokio::io::sink(), None)
        .await
        .unwrap();
    (
        status.code.unwrap(),
        String::from_utf8_lossy(&out).into_owned(),
    )
}

/// One request from inside the VM, as `user`, the way the mime CLI makes
/// it: a JSON line to CID 2, port 1025, and a JSON line back.
async fn guest(vm: &Vm, user: &str, req: Value) -> Value {
    let client = format!(
        "import socket, sys\n\
         s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)\n\
         try:\n    s.connect((2, {port}))\n\
         except OSError as e:\n    print(e.__class__.__name__); sys.exit(0)\n\
         s.sendall({line:?}.encode() + b'\\n')\n\
         print(s.makefile().readline(), end='')\n",
        port = mime::PORT,
        line = req.to_string(),
    );
    let (code, out) = exec(vm, &["runuser", "-u", user, "--", "python3", "-c", &client]).await;
    assert_eq!(code, 0, "{out}");
    serde_json::from_str(&out).unwrap_or_else(|_| json!({ "unparsed": out.trim() }))
}

fn host(control: &Path, req: Value) -> Value {
    let req: Request = serde_json::from_value(req).unwrap();
    mime::client::request(control, &req, None).unwrap()
}

fn config() -> Config {
    Config {
        role: "worker".into(),
        closed: Default::default(),
        types: [
            (
                "question".to_string(),
                json!({"type": "object", "required": ["text"]}),
            ),
            (
                "answer".to_string(),
                json!({"type": "object", "required": ["text"]}),
            ),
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

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs root and a jete host"]
async fn a_vm_talks_to_the_bus_as_itself() {
    let dir = std::env::temp_dir().join(format!("mime-vm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (state, run) = (dir.join("state"), dir.join("run"));
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    let control = run.join(mime::CONTROL);
    tokio::spawn(mime::serve::serve(mime::serve::Paths {
        state,
        run,
        viewer_group: None,
    }));

    let vm = Vm::start(&Host::default(), &Spec::default()).await.unwrap();
    let guard = Cleanup(vm, dir);
    let vm = &guard.0;
    let me = format!("worker:{}", vm.id);
    while !control.exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Before it's attached, the guest is turned away at once.
    let r = guest(vm, "agent", json!({"op": "types"})).await;
    assert!(
        r["unparsed"].as_str().is_some_and(|e| e.contains("Error")),
        "{r}"
    );

    mime::client::attach(&control, vm, config()).unwrap();
    let path = vm.vsock_listener(mime::PORT);
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(&path).unwrap();
    assert_eq!((meta.uid(), meta.mode() & 0o777), (vm.uid, 0o600));

    let r = guest(vm, "agent", json!({"op": "types"})).await;
    assert_eq!(r["as"], me.as_str(), "{r}");

    // agent and root in the guest are the same VM to the bus.
    for user in ["agent", "root"] {
        let r = guest(
            vm,
            user,
            json!({"op": "send", "type": "question", "to": "human",
            "body": {"text": format!("from {user}")}}),
        )
        .await;
        assert_eq!(r["ok"], true, "{r}");
    }
    let r = guest(
        vm,
        "agent",
        json!({"op": "send", "type": "question", "to": "human",
        "as": "human", "body": {"text": "x"}}),
    )
    .await;
    assert_eq!(r["ok"], false, "{r}");

    let inbox = host(&control, json!({"op": "inbox"}));
    let from: Vec<&str> = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["from"].as_str().unwrap())
        .collect();
    assert_eq!(from, [me.as_str(), me.as_str()]);

    let r = host(
        &control,
        json!({"op": "send", "type": "answer", "to": vm.id,
        "body": {"text": "Merge them."}}),
    );
    assert_eq!(r["ok"], true, "{r}");
    let r = guest(vm, "agent", json!({"op": "inbox"})).await;
    assert_eq!(r["messages"][0]["body"]["text"], "Merge them.", "{r}");

    // Detached, the guest is turned away again, and the socket is gone.
    mime::client::detach(&control, &vm.id).unwrap();
    assert!(!path.exists());
    let r = guest(vm, "agent", json!({"op": "types"})).await;
    assert!(
        r["unparsed"].as_str().is_some_and(|e| e.contains("Error")),
        "{r}"
    );
}
