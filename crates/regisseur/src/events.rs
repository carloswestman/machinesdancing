//! The event record: everything regisseur does and sees, one JSON line per
//! event, a file per day, append-only, in `/var/lib/regisseur/events`. It's
//! the history behind `follow`, and what the web app's dashboard is made
//! from (docs/design/web-app.md): turns with their tokens and durations,
//! state changes, checks. The work repo still holds the tickets; this holds
//! what git doesn't.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::clock::Clock;

/// The version of an event's shape, in each line as `v`.
pub const VERSION: u64 = 1;

/// A ticket's history, from the record.
#[derive(Default, Debug, PartialEq)]
pub struct Spent {
    /// When it last became done or cancelled, if it has and was seen to.
    pub finished: Option<String>,
    pub turns: u64,
    pub tokens: u64,
}

pub struct Record {
    dir: PathBuf,
    /// The last id's time and random part, so ids only grow.
    last: Mutex<(u64, u128)>,
    clock: Clock,
}

impl Record {
    pub fn open(dir: &Path, clock: Clock) -> io::Result<Record> {
        fs::create_dir_all(dir)?;
        Ok(Record {
            dir: dir.to_path_buf(),
            last: Mutex::new((0, 0)),
            clock,
        })
    }

    /// Gives `e` an id and the version, and appends it to its day's file.
    /// `e` must have `at`, an RFC 3339 time.
    pub fn append(&self, e: &mut Value) -> io::Result<()> {
        debug_assert!(e.get("id").is_none(), "an event's id is the record's: {e}");
        e["id"] = json!(self.new_id());
        e["v"] = json!(VERSION);
        let day = e["at"]
            .as_str()
            .and_then(|a| a.get(..10))
            .unwrap_or("unknown");
        let mut f = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o640)
            .open(self.dir.join(format!("{day}.jsonl")))?;
        let mut bytes = serde_json::to_vec(e)?;
        bytes.push(b'\n');
        f.write_all(&bytes)?;
        f.sync_data()
    }

    /// The events after `after` (all, without it), oldest first, at most
    /// `limit`. Days before `after`'s are skipped unread: ids carry their
    /// time.
    pub fn read_after(&self, after: Option<&str>, limit: usize) -> io::Result<Vec<Value>> {
        let from_day = after.and_then(ulid_day);
        let mut days: Vec<String> = fs::read_dir(&self.dir)?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter_map(|n| n.strip_suffix(".jsonl").map(String::from))
            .filter(|d| d.len() == 10 && from_day.as_ref().is_none_or(|f| d >= f))
            .collect();
        days.sort();
        let mut out = Vec::new();
        for day in days {
            for line in fs::read_to_string(self.dir.join(format!("{day}.jsonl")))?.lines() {
                let Ok(v) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if after.is_none_or(|a| v["id"].as_str().is_some_and(|id| id > a)) {
                    out.push(v);
                    if out.len() >= limit {
                        return Ok(out);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Whether any event in the record is about ticket `id`.
    pub fn mentions(&self, id: &str) -> io::Result<bool> {
        Ok(self
            .read_after(None, usize::MAX)?
            .iter()
            .any(|e| e["ticket"].as_str() == Some(id)))
    }

    /// The review URL of a `review.posted` for this proposal, if the record has one:
    /// the proposal was posted, and stays so across a restart.
    pub fn posted(&self, proposal: &str) -> io::Result<Option<String>> {
        Ok(self
            .read_after(None, usize::MAX)?
            .iter()
            .find(|e| e["event"] == "review.posted" && e["proposal"].as_str() == Some(proposal))
            .map(|e| e["review"].as_str().unwrap_or("on GitHub").to_string()))
    }

    /// Whether the human dismissed this proposal (`ask.dismissed`), which a restart keeps.
    pub fn dismissed(&self, message: &str) -> io::Result<bool> {
        Ok(self
            .read_after(None, usize::MAX)?
            .iter()
            .any(|e| e["event"] == "ask.dismissed" && e["message"].as_str() == Some(message)))
    }

    /// The ticket the record's `message` event for mime message `id` names, if it has one.
    pub fn ticket_of_message(&self, id: &str) -> io::Result<Option<String>> {
        Ok(self
            .read_after(None, usize::MAX)?
            .iter()
            .find(|e| e["event"] == "message" && e["message"].as_str() == Some(id))
            .and_then(|e| e["ticket"].as_str().map(String::from)))
    }

    /// What the record says of each ticket: when it last finished (done or
    /// cancelled), and the turns and tokens its agents spent. Reads it all.
    pub fn spent(&self) -> io::Result<BTreeMap<String, Spent>> {
        let mut out: BTreeMap<String, Spent> = BTreeMap::new();
        for e in self.read_after(None, usize::MAX)? {
            let Some(ticket) = e["ticket"].as_str() else {
                continue;
            };
            match e["event"].as_str() {
                Some("turn.ended") => {
                    let s = out.entry(ticket.to_string()).or_default();
                    s.turns += 1;
                    s.tokens += e["tokens"].as_u64().unwrap_or(0);
                }
                Some("ticket.state") => {
                    let s = out.entry(ticket.to_string()).or_default();
                    s.finished = matches!(e["to"].as_str(), Some("done" | "cancelled"))
                        .then(|| e["at"].as_str().map(String::from))
                        .flatten();
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// A ULID, later than every one made before it here.
    fn new_id(&self) -> String {
        let ms = self.clock.millis();
        let mut last = self.last.lock().unwrap();
        let next = if ms > last.0 {
            let mut bytes = [0u8; 16];
            let _ = rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty());
            (ms, u128::from_le_bytes(bytes) & ((1 << 80) - 1))
        } else {
            (last.0, (last.1 + 1) & ((1 << 80) - 1))
        };
        *last = next;
        ulid(next.0, next.1)
    }
}

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A ULID's Crockford base32: 48 bits of milliseconds, 80 of randomness.
fn ulid(ms: u64, rand: u128) -> String {
    let n = ((ms as u128) << 80) | rand;
    (0..26)
        .rev()
        .map(|i| ALPHABET[((n >> (i * 5)) & 31) as usize] as char)
        .collect()
}

/// The UTC day a ULID was made, as the files are named.
fn ulid_day(id: &str) -> Option<String> {
    if id.len() != 26 {
        return None;
    }
    let mut ms: u64 = 0;
    for c in id.bytes().take(10) {
        ms = ms * 32 + ALPHABET.iter().position(|&a| a == c)? as u64;
    }
    let t = time::OffsetDateTime::from_unix_timestamp((ms / 1000) as i64).ok()?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        t.year(),
        t.month() as u8,
        t.day()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_and_reads_after_an_id() {
        let dir = std::env::temp_dir().join(format!("regisseur-events-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let clock = Clock::fake();
        let r = Record::open(&dir, clock.clone()).unwrap();
        let mut ids = Vec::new();
        for i in 0..4 {
            let mut e = json!({"at": clock.now(), "event": "test", "n": i});
            r.append(&mut e).unwrap();
            assert_eq!(e["v"], VERSION);
            ids.push(e["id"].as_str().unwrap().to_string());
        }
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        let n = |v: Vec<Value>| {
            v.iter()
                .map(|e| e["n"].as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(n(r.read_after(None, 100).unwrap()), [0, 1, 2, 3]);
        assert_eq!(n(r.read_after(Some(&ids[1]), 100).unwrap()), [2, 3]);
        assert_eq!(n(r.read_after(None, 3).unwrap()), [0, 1, 2]);
        assert_eq!(ulid_day(&ids[0]).as_deref(), Some(&clock.now()[..10]));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sums_what_a_ticket_spent() {
        let dir = std::env::temp_dir().join(format!("regisseur-spent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let clock = Clock::fake();
        let r = Record::open(&dir, clock.clone()).unwrap();
        let at = "2026-01-02T03:04:05Z";
        for mut e in [
            json!({"at": at, "event": "turn.ended", "ticket": "a", "tokens": 10}),
            json!({"at": at, "event": "turn.ended", "ticket": "a", "tokens": null}),
            json!({"at": at, "event": "turn.ended", "ticket": "b", "tokens": 5}),
            json!({"at": at, "event": "ticket.state", "ticket": "a", "to": "done"}),
            json!({"at": "2026-01-03T00:00:00Z", "event": "ticket.state", "ticket": "b", "to": "cancelled"}),
            json!({"at": "2026-01-04T00:00:00Z", "event": "ticket.state", "ticket": "b", "to": "queued"}),
        ] {
            r.append(&mut e).unwrap();
        }
        let s = r.spent().unwrap();
        assert_eq!(
            s["a"],
            Spent {
                finished: Some(at.into()),
                turns: 2,
                tokens: 10
            }
        );
        // Reopened after finishing: not finished.
        assert_eq!(
            s["b"],
            Spent {
                finished: None,
                turns: 1,
                tokens: 5
            }
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
