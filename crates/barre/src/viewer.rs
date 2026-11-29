//! The viewer socket: barre's log, read only, for a viewer such as the web
//! app (docs/design/web-app.md). It keeps the last lines in memory and
//! streams new ones; the journal stays barre's durable log. Nothing about
//! policies or credentials goes through it: only the lines barre already
//! logs.
//!
//! mime's protocol: one JSON request line per connection, one JSON line
//! back; `follow` then streams lines until the client goes.
//!
//! | Op | What |
//! |---|---|
//! | `recent` | The last `n` lines (200 by default), of one VM with `vm` |
//! | `follow` | The lines after `after` still in memory, then each as it's logged, of one VM with `vm` |

use std::collections::VecDeque;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::broadcast;

use crate::serve::Log;

/// Lines kept in memory.
pub const KEPT: usize = 5000;
const RECENT_DEFAULT: usize = 200;

pub struct Viewer {
    lines: Mutex<(u64, VecDeque<Value>)>,
    live: broadcast::Sender<Value>,
    /// When this process started, in milliseconds: ids are unique across
    /// restarts, and sort in time.
    start: u64,
}

impl Viewer {
    pub fn new() -> Arc<Viewer> {
        Arc::new(Viewer {
            lines: Mutex::new((0, VecDeque::with_capacity(KEPT))),
            live: broadcast::channel(1024).0,
            start: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
        })
    }

    /// A log that writes to `inner` and keeps each line for viewers, with
    /// an id and the time.
    pub fn log(self: &Arc<Self>, inner: Log) -> Log {
        let me = self.clone();
        Arc::new(move |line: Value| {
            me.keep(line.clone());
            inner(line);
        })
    }

    fn keep(&self, mut line: Value) {
        let mut lines = self.lines.lock().unwrap();
        lines.0 += 1;
        line["id"] = json!(format!("{:013}-{:012}", self.start, lines.0));
        line["at"] = json!(
            OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .unwrap_or_default()
        );
        if lines.1.len() == KEPT {
            lines.1.pop_front();
        }
        lines.1.push_back(line.clone());
        let _ = self.live.send(line);
    }

    /// Kept lines of `vm` (all VMs without it), after `after`, the last `n`.
    pub fn recent(&self, vm: Option<&str>, after: Option<&str>, n: usize) -> Vec<Value> {
        let lines = self.lines.lock().unwrap();
        let mut out: Vec<Value> = lines
            .1
            .iter()
            .filter(|l| matches(l, vm))
            .filter(|l| after.is_none_or(|a| l["id"].as_str().is_some_and(|id| id > a)))
            .cloned()
            .collect();
        let skip = out.len().saturating_sub(n);
        out.drain(..skip);
        out
    }
}

fn matches(line: &Value, vm: Option<&str>) -> bool {
    vm.is_none_or(|v| line["vm"] == v)
}

/// Listens on `path`, mode 0660, for `group`.
pub async fn serve(viewer: Arc<Viewer>, path: &Path, group: Option<u32>) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    if let Some(g) = group {
        std::os::unix::fs::chown(path, None, Some(g))?;
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    loop {
        let (stream, _) = listener.accept().await?;
        let viewer = viewer.clone();
        tokio::spawn(async move { connection(viewer, stream).await });
    }
}

async fn connection(viewer: Arc<Viewer>, stream: tokio::net::UnixStream) {
    let mut live = viewer.live.subscribe();
    let (read, mut write) = stream.into_split();
    let mut read = tokio::io::BufReader::new(read);
    let mut line = String::new();
    if read.read_line(&mut line).await.is_err() {
        return;
    }
    let req: Value = match serde_json::from_str(&line) {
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
    let vm = req["vm"].as_str();
    let after = req["after"].as_str();
    match req["op"].as_str() {
        Some("recent") => {
            let n = req["n"]
                .as_u64()
                .map_or(RECENT_DEFAULT, |n| n as usize)
                .min(KEPT);
            let lines = viewer.recent(vm, after, n);
            let _ = reply(&mut write, &json!({"ok": true, "lines": lines})).await;
        }
        Some("follow") => {
            if reply(&mut write, &json!({"ok": true})).await.is_err() {
                return;
            }
            let mut last = after.map(String::from);
            if last.is_some() {
                for l in viewer.recent(vm, last.as_deref(), KEPT) {
                    last = l["id"].as_str().map(String::from);
                    if reply(&mut write, &l).await.is_err() {
                        return;
                    }
                }
            }
            loop {
                match live.recv().await {
                    Ok(l) => {
                        let id = l["id"].as_str().map(String::from);
                        if matches(&l, vm) && id > last {
                            last = id;
                            if reply(&mut write, &l).await.is_err() {
                                return;
                            }
                        }
                    }
                    // Caught up from what's kept; older lines are in the
                    // journal only.
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        for l in viewer.recent(vm, last.as_deref(), KEPT) {
                            last = l["id"].as_str().map(String::from);
                            if reply(&mut write, &l).await.is_err() {
                                return;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        }
        op => {
            eprintln!("barre: viewer socket: refused {op:?}");
            let _ = reply(
                &mut write,
                &json!({"ok": false, "error": "the viewer socket may only: recent, follow"}),
            )
            .await;
        }
    }
}

async fn reply(w: &mut (impl AsyncWriteExt + Unpin), v: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    w.write_all(&line).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    fn connect(path: &Path, req: Value) -> BufReader<UnixStream> {
        let mut s = UnixStream::connect(path).unwrap();
        s.write_all(format!("{req}\n").as_bytes()).unwrap();
        BufReader::new(s)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_and_streams_the_log() {
        let v = Viewer::new();
        let log = v.log(Arc::new(|_| {}));
        for i in 0..3 {
            log(json!({"vm": if i == 1 { "bbbb" } else { "aaaa" }, "n": i}));
        }
        let recent = v.recent(None, None, 10);
        assert_eq!(recent.len(), 3);
        assert!(
            recent
                .windows(2)
                .all(|w| w[0]["id"].as_str() < w[1]["id"].as_str())
        );
        assert_eq!(v.recent(Some("aaaa"), None, 10).len(), 2);
        assert_eq!(v.recent(None, None, 1)[0]["n"], 2);
        let first = recent[0]["id"].as_str().unwrap().to_string();
        assert_eq!(v.recent(None, Some(&first), 10).len(), 2);

        let dir = std::env::temp_dir().join(format!("barre-viewer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("viewer.sock");
        let group = rustix::process::getgid().as_raw();
        {
            let (v, path) = (v.clone(), path.clone());
            tokio::spawn(async move { serve(v, &path, Some(group)).await });
        }
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let p = path.clone();
        let r = tokio::task::spawn_blocking(move || {
            let mut line = String::new();
            connect(&p, json!({"op": "recent", "vm": "aaaa"}))
                .read_line(&mut line)
                .unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        })
        .await
        .unwrap();
        assert_eq!(r["lines"].as_array().unwrap().len(), 2, "{r}");

        // Following one VM from the first line: the kept one after it, then
        // a new one; another VM's lines don't come.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let p = path.clone();
        std::thread::spawn(move || {
            for line in connect(&p, json!({"op": "follow", "vm": "aaaa", "after": first})).lines() {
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
        assert_eq!(next().await["n"], 2);
        tokio::time::sleep(Duration::from_millis(100)).await;
        log(json!({"vm": "bbbb", "n": 3}));
        log(json!({"vm": "aaaa", "n": 4}));
        assert_eq!(next().await["n"], 4);

        let p = path.clone();
        let r = tokio::task::spawn_blocking(move || {
            let mut line = String::new();
            connect(&p, json!({"op": "allow"}))
                .read_line(&mut line)
                .unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        })
        .await
        .unwrap();
        assert_eq!(r["ok"], false);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
