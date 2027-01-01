//! The control socket, and the viewer socket beside it: what regisseur is
//! doing, for `regisseur ls` and the web app (docs/design/regisseur.md#watching-it,
//! docs/design/web-app.md). mime's protocol: one JSON request line per
//! connection, one JSON response line; `follow` then streams events, one line
//! each, until the client goes.
//!
//! The viewer socket is for a group (the web app's): it may `ls`, `show`,
//! `follow`, read `events` and `instance` and `stop` a ticket, and nothing else.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::events::Record;

/// A request for the loop, and where its answer goes.
pub type Ask = (Value, oneshot::Sender<Value>);

/// What the viewer socket may ask.
pub const VIEWER_OPS: &[&str] = &[
    "ls",
    "show",
    "types",
    "instance",
    "schedules",
    "follow",
    "events",
    "stop",
    "write",
    "queue",
    "discard",
    "write-schedule",
    "pause-schedule",
    "resume-schedule",
    "delete-schedule",
    "add-follower",
    "remove-follower",
    "post-review",
    "dismiss",
];

/// What only the viewer socket takes: tickets written from the web app.
pub const VIEWER_ONLY: &[&str] = &[
    "write",
    "queue",
    "discard",
    "write-schedule",
    "pause-schedule",
    "resume-schedule",
    "delete-schedule",
    "add-follower",
    "remove-follower",
    "post-review",
    "dismiss",
];

/// Why a request isn't taken, if it isn't: which socket it came on.
pub fn refusal(viewer: bool, op: &str) -> Option<String> {
    if viewer && !VIEWER_OPS.contains(&op) {
        Some(format!(
            "the viewer socket may only: {}",
            VIEWER_OPS.join(", ")
        ))
    } else if !viewer && VIEWER_ONLY.contains(&op) {
        Some(format!("{op} is for the viewer socket only"))
    } else {
        None
    }
}

/// The most events `events` returns at once, and its default.
const EVENTS_LIMIT: usize = 10_000;
const EVENTS_DEFAULT: usize = 1000;

/// What each socket shares: the loop, the live events, and their record.
#[derive(Clone)]
pub struct Shared {
    pub asks: mpsc::UnboundedSender<Ask>,
    pub events: broadcast::Sender<Value>,
    pub record: Arc<Record>,
}

/// Listens on `path`: with `group`, the viewer socket, mode 0660 for that
/// group; without, the control socket, regisseur's user's only (and root's).
pub async fn serve(path: &Path, group: Option<u32>, shared: Shared) -> io::Result<()> {
    // Bound in a private (0700) directory beside `path`, given its group and
    // mode there, and only then renamed into place: the socket never shows
    // at `path` with looser permissions than intended, and whoever sees it
    // there can rely on them. (No umask: that's process-wide.)
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let parent = parent.unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("no file name"))?;
    let staging = parent.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&staging);
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&staging)?;
    let staged = staging.join("s");
    let listener = UnixListener::bind(&staged)?;
    if let Some(g) = group {
        std::os::unix::fs::chown(&staged, None, Some(g))?;
    }
    let mode = if group.is_some() { 0o660 } else { 0o600 };
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(mode))?;
    let _ = std::fs::remove_file(path);
    std::fs::rename(&staged, path)?;
    let _ = std::fs::remove_dir(&staging);
    let viewer = group.is_some();
    loop {
        let (stream, _) = listener.accept().await?;
        let shared = shared.clone();
        tokio::spawn(async move { connection(stream, viewer, shared).await });
    }
}

async fn connection(stream: tokio::net::UnixStream, viewer: bool, shared: Shared) {
    // Subscribed before anything is read, so follow misses nothing between
    // the record and the live events.
    let mut live = shared.events.subscribe();
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    let mut read = tokio::io::BufReader::new(read);
    if read.read_line(&mut line).await.is_err() {
        return;
    }
    let mut req: Value = match serde_json::from_str(&line) {
        Ok(v) => v,
        Err(e) => {
            let _ = reply(
                &mut write,
                &json!({"ok": false, "error": format!("not JSON: {e}")}),
            )
            .await;
            return;
        }
    };
    let op = req["op"].as_str().unwrap_or_default().to_string();
    let op = op.as_str();
    if let Some(e) = refusal(viewer, op) {
        eprintln!("regisseur: refused {op:?} (viewer socket: {viewer})");
        let _ = reply(&mut write, &json!({"ok": false, "error": e})).await;
        return;
    }
    // Which socket it came on is said by us: a client's own `via` is dropped.
    if let Some(o) = req.as_object_mut() {
        o.remove("via");
        if viewer {
            o.insert("via".into(), json!("viewer"));
        }
    }
    let after = req["after"].as_str().map(String::from);
    match op {
        "follow" => stream_events(&mut write, &mut live, &shared.record, after).await,
        "events" => {
            let limit = req["limit"]
                .as_u64()
                .map_or(EVENTS_DEFAULT, |l| l as usize)
                .min(EVENTS_LIMIT);
            let answer = match shared.record.read_after(after.as_deref(), limit) {
                Ok(events) => json!({"ok": true, "events": events}),
                Err(e) => json!({"ok": false, "error": format!("reading the event record: {e}")}),
            };
            let _ = reply(&mut write, &answer).await;
        }
        _ => {
            let (tx, rx) = oneshot::channel();
            if shared.asks.send((req, tx)).is_err() {
                return;
            }
            if let Ok(answer) = rx.await {
                let _ = reply(&mut write, &answer).await;
            }
        }
    }
}

/// The record after `after`, then each event as it happens, until the
/// client goes; without `after`, from now. A client that falls behind is
/// caught up from the record.
async fn stream_events(
    write: &mut (impl AsyncWriteExt + Unpin),
    live: &mut broadcast::Receiver<Value>,
    record: &Record,
    mut last: Option<String>,
) {
    if reply(write, &json!({"ok": true})).await.is_err() {
        return;
    }
    let mut catch_up = last.is_some();
    loop {
        while catch_up {
            let events = match record.read_after(last.as_deref(), EVENTS_LIMIT) {
                Ok(e) => e,
                Err(e) => {
                    let _ = reply(
                        write,
                        &json!({"ok": false, "error": format!("reading the event record: {e}")}),
                    )
                    .await;
                    return;
                }
            };
            catch_up = events.len() == EVENTS_LIMIT;
            for e in events {
                last = e["id"].as_str().map(String::from);
                if reply(write, &e).await.is_err() {
                    return;
                }
            }
        }
        loop {
            match live.recv().await {
                Ok(e) => {
                    let id = e["id"].as_str().map(String::from);
                    if id.is_some() && id > last {
                        last = id;
                        if reply(write, &e).await.is_err() {
                            return;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    catch_up = last.is_some();
                    break;
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    }
}

async fn reply(w: &mut (impl AsyncWriteExt + Unpin), v: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    w.write_all(&line).await
}

fn connect(socket: &Path, req: &Value) -> io::Result<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(socket).map_err(|e| {
        let hint = match e.kind() {
            io::ErrorKind::PermissionDenied => "; it's for root and regisseur (sudo)",
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => "; is regisseur running?",
            _ => "",
        };
        io::Error::new(e.kind(), format!("{}: {e}{hint}", socket.display()))
    })?;
    let mut line = serde_json::to_vec(req)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    Ok(BufReader::new(stream))
}

/// One request, and its answer, or its error as an Err.
pub fn request(socket: &Path, req: &Value) -> io::Result<Value> {
    let mut r = connect(socket, req)?;
    let mut line = String::new();
    r.read_line(&mut line)?;
    let v: Value = serde_json::from_str(&line)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad answer: {e}")))?;
    if v["ok"] == true {
        Ok(v)
    } else {
        Err(io::Error::other(
            v["error"].as_str().unwrap_or("failed").to_string(),
        ))
    }
}

/// Prints events as they come, one JSON line each.
pub fn follow(socket: &Path) -> io::Result<()> {
    let r = connect(socket, &json!({"op": "follow"}))?;
    let mut out = io::stdout().lock();
    for (i, line) in r.lines().enumerate() {
        let line = line?;
        if i > 0 {
            writeln!(out, "{line}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn ask(path: &Path, req: Value) -> Value {
        let path = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let mut r = connect(&path, &req).unwrap();
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap()
        })
        .await
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_viewer_socket_and_follow() {
        let dir = std::env::temp_dir().join(format!("regisseur-control-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = crate::clock::Clock::fake();
        let record = Arc::new(Record::open(&dir.join("events"), clock.clone()).unwrap());
        let (asks, mut asks_rx) = mpsc::unbounded_channel::<Ask>();
        let (events, _) = broadcast::channel(16);
        let shared = Shared {
            asks,
            events: events.clone(),
            record: record.clone(),
        };
        // The loop, standing in: answers what it's asked with the op.
        tokio::spawn(async move {
            while let Some((req, tx)) = asks_rx.recv().await {
                let _ = tx.send(json!({"ok": true, "op": req["op"], "via": req["via"]}));
            }
        });
        let (control, viewer) = (dir.join("control.sock"), dir.join("viewer.sock"));
        let group = rustix::process::getgid().as_raw();
        for (path, g) in [(control.clone(), None), (viewer.clone(), Some(group))] {
            let shared = shared.clone();
            tokio::spawn(async move { serve(&path, g, shared).await });
        }
        while !(control.exists() && viewer.exists()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(&viewer).unwrap();
        assert_eq!((meta.gid(), meta.mode() & 0o777), (group, 0o660));
        assert_eq!(std::fs::metadata(&control).unwrap().mode() & 0o777, 0o600);

        // Events, as the loop would record and stream them.
        let emit = |n: u64| {
            let mut e = json!({"at": clock.now(), "event": "test", "n": n});
            record.append(&mut e).unwrap();
            let _ = events.send(e.clone());
            e
        };
        let first = emit(0);
        emit(1);

        // The viewer may ls, show, follow, events and stop; nothing else.
        assert_eq!(ask(&viewer, json!({"op": "ls"})).await["op"], "ls");
        assert_eq!(
            ask(&viewer, json!({"op": "instance"})).await["op"],
            "instance"
        );
        assert_eq!(
            ask(&viewer, json!({"op": "stop", "ticket": "t"})).await["op"],
            "stop"
        );
        // A stop says which socket it came on; a client can't say it for itself.
        let r = ask(&viewer, json!({"op": "stop", "ticket": "t"})).await;
        assert_eq!(r["via"], "viewer", "{r}");
        let r = ask(
            &control,
            json!({"op": "stop", "ticket": "t", "via": "viewer"}),
        )
        .await;
        assert!(r["via"].is_null(), "{r}");
        let r = ask(&viewer, json!({"op": "pause"})).await;
        assert!(r["error"].as_str().unwrap().contains("may only"), "{r}");
        assert_eq!(ask(&control, json!({"op": "pause"})).await["op"], "pause");
        // Writing tickets is the viewer socket's alone; the control socket refuses it.
        for op in [
            "write",
            "queue",
            "discard",
            "write-schedule",
            "pause-schedule",
            "resume-schedule",
            "delete-schedule",
            "add-follower",
            "remove-follower",
            "post-review",
            "dismiss",
        ] {
            let r = ask(&control, json!({"op": op, "ticket": "t"})).await;
            assert_eq!(r["ok"], false, "{r}");
            assert!(
                r["error"].as_str().unwrap().contains("viewer socket only"),
                "{r}"
            );
            assert_eq!(
                ask(&viewer, json!({"op": op, "ticket": "t"})).await["op"],
                op
            );
        }
        // `follow` is the stream whatever else it carries: a `lead` makes it no write.
        let r = connect(
            &viewer,
            &json!({"op": "follow", "ticket": "t", "lead": "l", "after": first["id"]}),
        )
        .unwrap();
        assert_eq!(r.lines().next().unwrap().unwrap(), r#"{"ok":true}"#);
        let r = ask(&viewer, json!({"op": "events", "after": first["id"]})).await;
        assert_eq!(r["events"].as_array().unwrap().len(), 1, "{r}");

        // Following from the first: the second from the record, then live.
        let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
        let v = viewer.clone();
        let after = first["id"].clone();
        std::thread::spawn(move || {
            let r = connect(&v, &json!({"op": "follow", "after": after})).unwrap();
            for line in r.lines() {
                let Ok(line) = line else { return };
                if tx.send(serde_json::from_str(&line).unwrap()).is_err() {
                    return;
                }
            }
        });
        let mut next = async || {
            tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .unwrap()
                .unwrap()
        };
        assert_eq!(next().await, json!({"ok": true}));
        assert_eq!(next().await["n"], 1);
        tokio::time::sleep(Duration::from_millis(100)).await;
        emit(2);
        assert_eq!(next().await["n"], 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
