//! The viewer socket: barre's log, read only, for a viewer such as the web
//! app (docs/design/web-app.md). Every line barre logs gets an id and the
//! time here, goes to the record on disk (`record`) and to the viewers
//! following. The newest lines are also kept in memory, as a cache. Nothing
//! about policies or credentials goes through it: only the lines barre
//! already logs.
//!
//! mime's protocol: one JSON request line per connection, one JSON line
//! back; `follow` then streams lines until the client goes.
//!
//! | Op | What |
//! |---|---|
//! | `recent` | The last `n` lines (200 by default, 5000 at most), after `after` if given, of one VM with `vm` |
//! | `log` | The record's lines after `after` (from its start without), at most `limit` (1000 by default, 10000 at most), of one VM with `vm`, only refusals with `refused` |
//! | `follow` | The record's lines after `after`, then each as it's logged, of one VM with `vm`, only refusals with `refused`; without `after`, from now |

use std::collections::VecDeque;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::broadcast;

use crate::record::{self, Record};
use crate::serve::Log;

/// Lines kept in memory.
pub const KEPT: usize = 5000;
const RECENT_DEFAULT: usize = 200;
const LOG_DEFAULT: usize = 1000;
const LOG_LIMIT: usize = 10_000;

pub struct Viewer {
    lines: Mutex<VecDeque<Value>>,
    live: broadcast::Sender<Value>,
    record: Arc<Record>,
}

impl Viewer {
    pub fn new(record: Arc<Record>) -> Arc<Viewer> {
        Arc::new(Viewer {
            lines: Mutex::new(VecDeque::with_capacity(KEPT)),
            live: broadcast::channel(1024).0,
            record,
        })
    }

    /// A log that writes to `inner` and keeps each line for viewers and the
    /// record, with an id and the time.
    pub fn log(self: &Arc<Self>, inner: Log) -> Log {
        let me = self.clone();
        Arc::new(move |line: Value| {
            me.keep(line.clone());
            inner(line);
        })
    }

    fn keep(&self, mut line: Value) {
        // One lock for the id, the record's queue and the viewers, so they
        // all see the lines in the order of their ids.
        let mut lines = self.lines.lock().unwrap();
        let (id, at) = self.record.stamp();
        line["id"] = json!(id);
        line["at"] = json!(at);
        self.record.append(line.clone());
        if lines.len() == KEPT {
            lines.pop_front();
        }
        lines.push_back(line.clone());
        let _ = self.live.send(line);
    }

    /// Cached lines of `vm` (all VMs without it), after `after`, the last `n`.
    fn cached(&self, vm: Option<&str>, after: Option<&str>, refused: bool, n: usize) -> Vec<Value> {
        let lines = self.lines.lock().unwrap();
        let mut out: Vec<Value> = lines
            .iter()
            .filter(|l| matches(l, vm, refused))
            .filter(|l| after.is_none_or(|a| l["id"].as_str().is_some_and(|id| id > a)))
            .cloned()
            .collect();
        let skip = out.len().saturating_sub(n);
        out.drain(..skip);
        out
    }

    /// Lines of `vm` (all VMs without it), after `after`, the last `n`:
    /// from the cache if it has that many, else from the record.
    pub fn recent(&self, vm: Option<&str>, after: Option<&str>, n: usize) -> Vec<Value> {
        let cached = self.cached(vm, after, false, n);
        if cached.len() >= n {
            return cached;
        }
        let mut out = match self.record.read_last(after, vm, n) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("barre: record: {e}");
                return cached;
            }
        };
        // What the writer hasn't got to yet, and all there is if the disk
        // can't be read.
        let newest = out.last().and_then(|l| l["id"].as_str()).map(String::from);
        out.extend(
            self.cached(vm, after, false, n)
                .into_iter()
                .filter(|l| newest.is_none() || l["id"].as_str() > newest.as_deref()),
        );
        let skip = out.len().saturating_sub(n);
        out.drain(..skip);
        out
    }
}

fn matches(line: &Value, vm: Option<&str>, refused: bool) -> bool {
    vm.is_none_or(|v| line["vm"] == v) && (!refused || record::is_refusal(line))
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

/// The record's lines, read off the runtime's threads.
async fn read_record(
    viewer: &Arc<Viewer>,
    after: Option<String>,
    vm: Option<String>,
    refused: bool,
    limit: usize,
) -> io::Result<Vec<Value>> {
    let viewer = viewer.clone();
    tokio::task::spawn_blocking(move || {
        viewer
            .record
            .read_after(after.as_deref(), vm.as_deref(), refused, limit)
    })
    .await
    .map_err(io::Error::other)?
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
    let refused = req["refused"] == true;
    match req["op"].as_str() {
        Some("recent") => {
            let n = req["n"]
                .as_u64()
                .map_or(RECENT_DEFAULT, |n| n as usize)
                .min(KEPT);
            let lines = {
                let (viewer, vm, after) = (
                    viewer.clone(),
                    vm.map(String::from),
                    after.map(String::from),
                );
                tokio::task::spawn_blocking(move || {
                    viewer.recent(vm.as_deref(), after.as_deref(), n)
                })
                .await
                .unwrap_or_default()
            };
            let _ = reply(&mut write, &json!({"ok": true, "lines": lines})).await;
        }
        Some("log") => {
            let limit = req["limit"]
                .as_u64()
                .map_or(LOG_DEFAULT, |n| n as usize)
                .min(LOG_LIMIT);
            let r = match read_record(
                &viewer,
                after.map(String::from),
                vm.map(String::from),
                refused,
                limit,
            )
            .await
            {
                Ok(lines) => json!({"ok": true, "lines": lines}),
                Err(e) => {
                    json!({"ok": false, "error": format!("barre couldn't read its record: {e}")})
                }
            };
            let _ = reply(&mut write, &r).await;
        }
        Some("follow") => {
            if reply(&mut write, &json!({"ok": true})).await.is_err() {
                return;
            }
            // An `after` that isn't one of these ids (a cursor from before
            // the record) is no cursor: from now.
            let mut last = after
                .filter(|a| record::id_day(a).is_some())
                .map(String::from);
            if last.is_some() {
                // The record from there, in pages; then what the writer
                // hasn't got to yet. `live` was subscribed before the
                // first read, so nothing falls between.
                loop {
                    let page = match read_record(
                        &viewer,
                        last.clone(),
                        vm.map(String::from),
                        refused,
                        LOG_LIMIT,
                    )
                    .await
                    {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = reply(&mut write, &json!({"ok": false, "error": format!("barre couldn't read its record: {e}")})).await;
                            return;
                        }
                    };
                    let full = page.len() == LOG_LIMIT;
                    for l in page {
                        last = l["id"].as_str().map(String::from);
                        if reply(&mut write, &l).await.is_err() {
                            return;
                        }
                    }
                    if !full {
                        break;
                    }
                }
                for l in viewer.cached(vm, last.as_deref(), refused, KEPT) {
                    last = l["id"].as_str().map(String::from);
                    if reply(&mut write, &l).await.is_err() {
                        return;
                    }
                }
            }
            // The client closing its side (a proxy half-closes when its input
            // ends) ends the follow, even when nothing is logged to find out.
            let mut ignored = String::new();
            loop {
                let next = tokio::select! {
                    n = live.recv() => n,
                    r = read.read_line(&mut ignored) => match r {
                        Ok(0) | Err(_) => return,
                        Ok(_) => { ignored.clear(); continue }
                    },
                };
                match next {
                    Ok(l) => {
                        let id = l["id"].as_str().map(String::from);
                        if matches(&l, vm, refused) && id > last {
                            last = id;
                            if reply(&mut write, &l).await.is_err() {
                                return;
                            }
                        }
                    }
                    // Caught up from the cache.
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        for l in viewer.cached(vm, last.as_deref(), refused, KEPT) {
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
                &json!({"ok": false, "error": "the viewer socket may only: recent, log, follow"}),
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
    use std::path::PathBuf;
    use std::time::Duration;

    fn connect(path: &Path, req: Value) -> BufReader<UnixStream> {
        let mut s = UnixStream::connect(path).unwrap();
        s.write_all(format!("{req}\n").as_bytes()).unwrap();
        BufReader::new(s)
    }

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("barre-viewer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A viewer on a record in `dir`, serving on `dir/viewer.sock`.
    async fn serving(dir: &Path) -> (Arc<Viewer>, Log, PathBuf) {
        let v = Viewer::new(Record::open(&dir.join("record")));
        let log = v.log(Arc::new(|_| {}));
        let path = dir.join("viewer.sock");
        let group = rustix::process::getgid().as_raw();
        {
            let (v, path) = (v.clone(), path.clone());
            tokio::spawn(async move { serve(v, &path, Some(group)).await });
        }
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        (v, log, path)
    }

    async fn ask(path: &Path, req: Value) -> Value {
        let p = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let mut line = String::new();
            connect(&p, req).read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        })
        .await
        .unwrap()
    }

    fn follow(path: &Path, req: Value) -> tokio::sync::mpsc::UnboundedReceiver<Value> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let p = path.to_path_buf();
        std::thread::spawn(move || {
            for line in connect(&p, req).lines() {
                let Ok(line) = line else { return };
                if tx.send(serde_json::from_str(&line).unwrap()).is_err() {
                    return;
                }
            }
        });
        rx
    }

    async fn next(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Value>) -> Value {
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_and_streams_the_log() {
        let d = dir("stream");
        let (v, log, path) = serving(&d).await;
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

        let r = ask(&path, json!({"op": "recent", "vm": "aaaa"})).await;
        assert_eq!(r["lines"].as_array().unwrap().len(), 2, "{r}");

        // Following one VM from the first line: the kept one after it, then
        // a new one; another VM's lines don't come.
        let mut rx = follow(&path, json!({"op": "follow", "vm": "aaaa", "after": first}));
        assert_eq!(next(&mut rx).await, json!({"ok": true}));
        assert_eq!(next(&mut rx).await["n"], 2);
        tokio::time::sleep(Duration::from_millis(100)).await;
        log(json!({"vm": "bbbb", "n": 3}));
        log(json!({"vm": "aaaa", "n": 4}));
        assert_eq!(next(&mut rx).await["n"], 4);

        // Without `after`: from now.
        let mut rx = follow(&path, json!({"op": "follow"}));
        assert_eq!(next(&mut rx).await, json!({"ok": true}));
        tokio::time::sleep(Duration::from_millis(100)).await;
        log(json!({"vm": "aaaa", "n": 5}));
        assert_eq!(next(&mut rx).await["n"], 5);

        let r = ask(&path, json!({"op": "allow"})).await;
        assert_eq!(r["ok"], false);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn follow_after_a_restart_reads_the_record_then_goes_live() {
        let d = dir("restart");
        let (v, log, _) = serving(&d).await;
        for i in 0..4 {
            log(json!({"vm": "aaaa", "n": i}));
        }
        let first = v.recent(None, None, 10)[0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        v.record.flush();
        drop((v, log));

        // A new barre on the same record: nothing in memory.
        let d2 = dir("restart-2");
        let v = Viewer::new(Record::open(&d.join("record")));
        let log = v.log(Arc::new(|_| {}));
        let path = d2.join("viewer.sock");
        let group = rustix::process::getgid().as_raw();
        {
            let (v, path) = (v.clone(), path.clone());
            tokio::spawn(async move { serve(v, &path, Some(group)).await });
        }
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut rx = follow(&path, json!({"op": "follow", "after": first}));
        assert_eq!(next(&mut rx).await, json!({"ok": true}));
        for n in 1..4 {
            assert_eq!(next(&mut rx).await["n"], n);
        }
        log(json!({"vm": "aaaa", "n": 4}));
        let l = next(&mut rx).await;
        assert_eq!(l["n"], 4);
        assert!(l["id"].as_str().unwrap() > first.as_str());
        std::fs::remove_dir_all(&d).unwrap();
        std::fs::remove_dir_all(&d2).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn log_pages_by_start_id_and_filters_by_vm() {
        let d = dir("log");
        let (v, log, path) = serving(&d).await;
        for i in 0..7 {
            log(
                json!({"vm": if i % 2 == 0 { "aaaa" } else { "bbbb" }, "n": i,
                "decision": if i < 2 { "refuse" } else { "allow" }}),
            );
        }
        v.record.flush();
        let ns = |r: &Value| -> Vec<u64> {
            r["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l["n"].as_u64().unwrap())
                .collect()
        };
        let p1 = ask(&path, json!({"op": "log", "limit": 3})).await;
        assert_eq!(ns(&p1), [0, 1, 2]);
        let after = p1["lines"][2]["id"].clone();
        let p2 = ask(&path, json!({"op": "log", "limit": 3, "after": after})).await;
        assert_eq!(ns(&p2), [3, 4, 5]);
        let a = ask(&path, json!({"op": "log", "vm": "aaaa"})).await;
        assert_eq!(ns(&a), [0, 2, 4, 6]);
        let r = ask(&path, json!({"op": "log", "refused": true})).await;
        assert_eq!(ns(&r), [0, 1]);
        // Past a cursor made from a time, as the web app makes them.
        let future = record::id_at(record::now_ms() + 60_000);
        assert!(ns(&ask(&path, json!({"op": "log", "after": future})).await).is_empty());
        // recent reads the record too, beyond what the cache keeps.
        assert_eq!(
            ns(&ask(&path, json!({"op": "recent", "n": 2})).await),
            [5, 6]
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unwritable_record_never_stops_the_log() {
        let d = dir("broken");
        let blocker = d.join("record");
        std::fs::write(&blocker, "a file, not a directory").unwrap();
        let seen = Arc::new(Mutex::new(0));
        let v = Viewer::new(Record::open(&blocker));
        let log = {
            let seen = seen.clone();
            v.log(Arc::new(move |_| *seen.lock().unwrap() += 1))
        };
        let mut live = v.live.subscribe();
        for i in 0..3 {
            log(json!({"vm": "aaaa", "n": i}));
        }
        v.record.flush();
        assert_eq!(
            *seen.lock().unwrap(),
            3,
            "the journal still gets every line"
        );
        assert_eq!(v.record.lost(), 3);
        assert_eq!(live.recv().await.unwrap()["n"], 0, "viewers still follow");
        // The cache still answers `recent`.
        assert_eq!(v.recent(None, None, 10).len(), 3);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
