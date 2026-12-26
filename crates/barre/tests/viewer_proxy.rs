//! `barre viewer-proxy` against a real viewer socket of a barre's viewer
//! (the library's `viewer::serve`, as `barre serve --viewer` runs it): it
//! copies both ways, exits when either side closes, and passes exactly what
//! the socket passes and refuses what it refuses.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use barre::record::Record;
use barre::viewer::{self, Viewer};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::net::UnixStream;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("barre-proxy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A viewer on a record in `dir`, serving on `dir/viewer.sock`; the log that
/// feeds it.
async fn serving(dir: &Path) -> (barre::serve::Log, PathBuf) {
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

/// A proxy to `socket`: the client's two ends, and the proxy's result.
fn proxied(
    socket: &Path,
) -> (
    DuplexStream,
    BufReader<DuplexStream>,
    tokio::task::JoinHandle<std::io::Result<()>>,
) {
    let (client_out, proxy_in) = tokio::io::duplex(1 << 16);
    let (proxy_out, client_in) = tokio::io::duplex(1 << 16);
    let socket = socket.to_path_buf();
    let task =
        tokio::spawn(async move { barre::viewer_proxy::proxy(&socket, proxy_in, proxy_out).await });
    (client_out, BufReader::new(client_in), task)
}

async fn line(r: &mut (impl AsyncBufReadExt + Unpin)) -> Value {
    let mut s = String::new();
    tokio::time::timeout(Duration::from_secs(5), r.read_line(&mut s))
        .await
        .expect("a line in time")
        .unwrap();
    serde_json::from_str(&s).unwrap_or_else(|e| panic!("{s:?}: {e}"))
}

/// One request, one reply line, straight to the socket.
async fn direct(socket: &Path, req: &str) -> String {
    let mut s = UnixStream::connect(socket).await.unwrap();
    s.write_all(req.as_bytes()).await.unwrap();
    s.write_all(b"\n").await.unwrap();
    let mut out = String::new();
    BufReader::new(s).read_line(&mut out).await.unwrap();
    out
}

/// The same, through a proxy.
async fn via_proxy(socket: &Path, req: &str) -> String {
    let (mut tx, mut rx, task) = proxied(socket);
    tx.write_all(req.as_bytes()).await.unwrap();
    tx.write_all(b"\n").await.unwrap();
    let mut out = String::new();
    rx.read_line(&mut out).await.unwrap();
    drop(tx);
    let _ = task.await;
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_both_ways_and_streams_a_follow() {
    let d = dir("both");
    let (log, socket) = serving(&d).await;
    log(json!({"event": "connect", "vm": "aaaaaaaa", "name": "x.io"}));
    let (mut tx, mut rx, task) = proxied(&socket);
    tx.write_all(b"{\"op\":\"follow\"}\n").await.unwrap();
    assert_eq!(line(&mut rx).await["ok"], true);
    log(json!({"event": "connect", "vm": "aaaaaaaa", "name": "y.io"}));
    assert_eq!(line(&mut rx).await["name"], "y.io");
    log(json!({"event": "dns", "vm": "bbbbbbbb", "name": "z.io"}));
    assert_eq!(line(&mut rx).await["name"], "z.io");
    // The client goes: the proxy ends, and so does the viewer's follow.
    drop(tx);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("exits when the client closes")
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn exits_when_the_socket_closes() {
    let d = dir("socket-closes");
    let (log, socket) = serving(&d).await;
    log(json!({"event": "connect", "vm": "aaaaaaaa", "name": "x.io"}));
    let (mut tx, mut rx, task) = proxied(&socket);
    // `recent` is one reply, then barre closes; the client's input stays open.
    tx.write_all(b"{\"op\":\"recent\"}\n").await.unwrap();
    let reply = line(&mut rx).await;
    assert_eq!(reply["lines"][0]["name"], "x.io");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("exits when the socket closes")
        .unwrap()
        .unwrap();
    let mut rest = Vec::new();
    rx.read_to_end(&mut rest).await.unwrap();
    assert!(rest.is_empty(), "nothing more after the reply");
    drop(tx);
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_nothing_the_socket_accepts_and_passes_nothing_it_refuses() {
    let d = dir("same");
    let (log, socket) = serving(&d).await;
    for i in 0..5 {
        log(
            json!({"event": "connect", "vm": format!("{i:08x}"), "name": "x.io", "decision": if i % 2 == 0 { "allow" } else { "refuse" }}),
        );
    }
    // Lines carry ids and times that differ between calls only if they're
    // different lines: the same request gets the same answer either way.
    for req in [
        r#"{"op":"recent"}"#,
        r#"{"op":"recent","n":2}"#,
        r#"{"op":"recent","vm":"00000001"}"#,
        r#"{"op":"log","refused":true}"#,
        r#"{"op":"log","limit":3,"vm":"00000002"}"#,
        // What the socket refuses.
        r#"{"op":"allow","address":"10.200.0.2","rules":["x.io"]}"#,
        r#"{"op":"credential","vm":"a","name":"b"}"#,
        r#"{"op":"revoke"}"#,
        r#"{"op":"ls"}"#,
        r#"{}"#,
        r#"[1,2]"#,
        r#"not json"#,
    ] {
        let a = direct(&socket, req).await;
        let b = via_proxy(&socket, req).await;
        assert!(!a.is_empty(), "{req}: the socket answers");
        assert_eq!(a, b, "{req}");
    }
    // And the refusals really are refusals.
    let r: Value = serde_json::from_str(&via_proxy(&socket, r#"{"op":"allow"}"#).await).unwrap();
    assert_eq!(r["ok"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn delivers_the_reply_after_the_client_closes_its_input() {
    let d = dir("half-close");
    let (log, socket) = serving(&d).await;
    for i in 0..3 {
        log(json!({"event": "connect", "vm": "aaaaaaaa", "name": format!("x{i}.io")}));
    }
    for req in [r#"{"op":"recent","limit":1}"#, r#"{"op":"log","limit":2}"#] {
        let want = direct(&socket, req).await;
        let (mut tx, mut rx, task) = proxied(&socket);
        tx.write_all(req.as_bytes()).await.unwrap();
        tx.write_all(b"\n").await.unwrap();
        drop(tx);
        let mut got = String::new();
        tokio::time::timeout(Duration::from_secs(5), rx.read_to_string(&mut got))
            .await
            .expect("the reply, then the end")
            .unwrap();
        assert!(!want.is_empty(), "{req}: the socket answers");
        assert_eq!(want, got, "{req}");
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("exits when the socket closes")
            .unwrap()
            .unwrap();
    }
}
