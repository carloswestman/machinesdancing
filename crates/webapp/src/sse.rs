//! Server-sent events from the tools' `follow` streams: one task per source
//! asks the tool's socket for what comes after the stream's cursor, and
//! asks again, from the cursor, whenever the socket goes or isn't there. The
//! cursor is what `Last-Event-ID` carries, so a browser that reconnects
//! resumes where it was; it holds the last id seen from each source.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::header::{self, HeaderValue};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::upstream::Upstream;
use crate::{App, Body, Resp};

/// The last id seen from each source, by the source's key: its name, and for
/// barre on another host, the name and the host's (`barre:NAME`).
pub type Cursor = BTreeMap<String, String>;

/// Makes the `id:` an event carries from the cursor after it.
pub type EventId = Box<dyn Fn(&Cursor) -> String + Send + Sync>;

/// Makes a `follow` request from after an id, if there is one.
pub type Request = Box<dyn Fn(Option<&str>) -> Value + Send + Sync>;

/// Whether a line of a source is sent on.
pub type Keep = Box<dyn Fn(&Value) -> bool + Send + Sync>;

pub struct Source {
    /// What its events are called, and what the page tells apart.
    pub name: &'static str,
    /// Where its last id is kept in the cursor: the name, unless several
    /// sources share it (barre, once per host of the pool).
    pub key: String,
    /// The pool host it is of, when there are several: said in its status.
    pub host: Option<String>,
    pub upstream: Upstream,
    /// The `follow` request, from after this id (if there is one).
    pub request: Request,
    /// Lines it refuses aren't sent (barre's lines of other instances' VMs).
    /// They still count as seen when the stream asks again.
    pub keep: Option<Keep>,
}

enum Item {
    Event {
        source: &'static str,
        key: String,
        line: Value,
    },
    Status {
        source: &'static str,
        host: Option<String>,
        error: Option<String>,
    },
}

const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// The response for a stream of `sources`, from `cursor`; `event_id` makes
/// the cursor into the `id:` an event carries.
pub fn response(app: &App, sources: Vec<Source>, cursor: Cursor, event_id: EventId) -> Resp {
    let (body_tx, body_rx) = mpsc::channel::<Bytes>(64);
    let (tx, mut rx) = mpsc::channel::<Item>(256);
    let cursor = Arc::new(Mutex::new(cursor));
    for source in sources {
        let state: Arc<Mutex<Option<bool>>> = Arc::default();
        // Regisseur's and mime's state follows their calls too; barre's stays
        // the follow's, per host.
        if source.name != "barre" {
            tokio::spawn(watch_health(&source, state.clone(), tx.clone()));
        }
        tokio::spawn(pump(source, state, cursor.clone(), tx.clone(), app.retry));
    }
    drop(tx);
    // What the browser waits before it reconnects.
    let retry = format!("retry: {}\n\n", app.retry.as_millis().max(1000));
    tokio::spawn(async move {
        if body_tx.send(Bytes::from(retry)).await.is_err() {
            return;
        }
        let mut tick = tokio::time::interval(KEEP_ALIVE);
        tick.tick().await;
        loop {
            let text = tokio::select! {
                item = rx.recv() => match item {
                    None => return,
                    Some(Item::Status { source, host, error }) => {
                        let mut data = json!({"source": source, "available": error.is_none(), "error": error});
                        if let Some(h) = host {
                            data["host"] = json!(h);
                        }
                        format!("event: status\ndata: {data}\n\n")
                    }
                    Some(Item::Event { source, key, line }) => {
                        let id = line["id"].as_str().map(String::from);
                        let mut id_line = String::new();
                        if let Some(id) = &id {
                            let mut c = cursor.lock().unwrap();
                            // Already sent: a restarted stream may go over it again.
                            if c.get(&key).is_some_and(|last| last.as_str() >= id.as_str()) {
                                continue;
                            }
                            c.insert(key, id.clone());
                            id_line = format!("id: {}\n", event_id(&c));
                        }
                        let data = json!({"source": source, "id": id, "event": line});
                        format!("{id_line}event: {source}\ndata: {data}\n\n")
                    }
                },
                _ = tick.tick() => ": keep-alive\n\n".to_string(),
                _ = body_tx.closed() => return,
            };
            if body_tx.send(Bytes::from(text)).await.is_err() {
                return;
            }
        }
    });
    let mut r = hyper::Response::new(Body::Stream(body_rx));
    *r.status_mut() = StatusCode::OK;
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));
    r
}

/// Keeps one source's lines coming, until the stream's reader is gone.
/// Sends a status if it differs from the last one sent for the source.
async fn report(
    state: &Mutex<Option<bool>>,
    source: &Source,
    tx: &mpsc::Sender<Item>,
    error: Option<String>,
) -> bool {
    {
        let mut s = state.lock().unwrap();
        if *s == Some(error.is_none()) {
            return true;
        }
        *s = Some(error.is_none());
    }
    let item = Item::Status {
        source: source.name,
        host: source.host.clone(),
        error,
    };
    tx.send(item).await.is_ok()
}

/// Says when the tool stops answering or answers again, whichever call it was.
fn watch_health(
    source: &Source,
    state: Arc<Mutex<Option<bool>>>,
    tx: mpsc::Sender<Item>,
) -> impl Future<Output = ()> + Send + use<> {
    let mut rx = source.upstream.health.watch();
    let probe = Source {
        name: source.name,
        key: source.key.clone(),
        host: source.host.clone(),
        upstream: source.upstream.clone(),
        request: Box::new(|_| Value::Null),
        keep: None,
    };
    async move {
        loop {
            tokio::select! {
                r = rx.changed() => if r.is_err() { return },
                _ = tx.closed() => return,
            }
            let error = rx.borrow_and_update().clone().map(|(_, e)| e);
            if !report(&state, &probe, &tx, error).await {
                return;
            }
        }
    }
}

async fn pump(
    source: Source,
    state: Arc<Mutex<Option<bool>>>,
    cursor: Arc<Mutex<Cursor>>,
    tx: mpsc::Sender<Item>,
    retry: Duration,
) {
    let mut wait = retry;
    loop {
        let after = cursor.lock().unwrap().get(&source.key).cloned();
        let request = (source.request)(after.as_deref());
        let error = match source.upstream.open(&request).await {
            Ok(mut opened) => {
                wait = retry;
                if !report(&state, &source, &tx, None).await {
                    return;
                }
                loop {
                    let line = tokio::select! {
                        line = opened.lines.next() => line,
                        _ = tx.closed() => return,
                    };
                    match line {
                        Ok(Some(line)) if line["ok"] == false => {
                            break format!(
                                "{}: {}",
                                source.upstream.tool,
                                line["error"].as_str().unwrap_or("failed")
                            );
                        }
                        Ok(Some(line)) if source.keep.as_ref().is_some_and(|k| !k(&line)) => {}
                        Ok(Some(line)) => {
                            let item = Item::Event {
                                source: source.name,
                                key: source.key.clone(),
                                line,
                            };
                            if tx.send(item).await.is_err() {
                                return;
                            }
                        }
                        Ok(None) => break format!("{} closed the stream", source.upstream.tool),
                        Err(e) => break format!("{e:?}"),
                    }
                }
            }
            Err(e) => match e {
                crate::upstream::Error::Unavailable(m)
                | crate::upstream::Error::Refused(m)
                | crate::upstream::Error::Protocol(m) => m,
            },
        };
        if !report(&state, &source, &tx, Some(error)).await {
            return;
        }
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = tx.closed() => return,
        }
        // Another host's barre costs an ssh connection each time (its forwarder's): back off
        // while it can't be reached, and start again when it can.
        if source.upstream.is_remote() {
            wait = backoff(wait, retry);
        }
    }
}

/// The wait after `wait`: twice as long, up to 16 times `retry` (30 s at most).
pub fn backoff(wait: Duration, retry: Duration) -> Duration {
    (wait * 2).min(retry * 16).min(Duration::from_secs(30))
}

/// An id as the tools make them: letters, digits, dashes.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A ULID for this moment, the smallest there is for it: mime's `follow`
/// without an `after` goes through the whole record, and a stream that has
/// no cursor means from now.
pub fn ulid_now() -> String {
    ulid_ago(Duration::ZERO)
}

/// A ULID for `ago` before now.
pub fn ulid_ago(ago: Duration) -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    ulid_at(ms.saturating_sub(ago.as_millis() as u64))
}

/// The id of a ULID's time, in milliseconds, if it is one.
pub fn ulid_ms(id: &str) -> Option<u64> {
    const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    if id.len() != 26 {
        return None;
    }
    id.get(..10)?.chars().try_fold(0u64, |n, c| {
        Some(n * 32 + ALPHABET.find(c.to_ascii_uppercase())? as u64)
    })
}

/// The smallest ULID for a time in milliseconds.
pub fn ulid_for(ms: u64) -> String {
    ulid_at(ms)
}

fn ulid_at(ms: u64) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut s: String = (0..10)
        .rev()
        .map(|i| ALPHABET[((ms >> (5 * i)) & 31) as usize] as char)
        .collect();
    s.push_str(&"0".repeat(16));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ulid_for_a_time() {
        assert_eq!(ulid_at(0), "0".repeat(26));
        assert_eq!(ulid_at(1), format!("{}1{}", "0".repeat(9), "0".repeat(16)));
        assert_eq!(
            ulid_at(32),
            format!("{}10{}", "0".repeat(8), "0".repeat(16))
        );
        // Later times sort later.
        assert!(ulid_at(1_800_000_000_001) > ulid_at(1_800_000_000_000));
        assert_eq!(ulid_now().len(), 26);
        assert!(ulid_ago(Duration::from_secs(3600)) < ulid_now());
    }
}
