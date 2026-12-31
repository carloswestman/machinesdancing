//! Messages on disk: the record, every message accepted or refused, in
//! order, one JSON line each, a file per day; and an inbox per endpoint,
//! a file per message not yet acknowledged.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::proto::Message;

pub struct Store {
    dir: PathBuf,
    /// The last id's time and random part, so ids only grow.
    last_id: Mutex<(u64, u128)>,
}

impl Store {
    /// The store in `dir`, which must exist.
    pub fn open(dir: &Path) -> io::Result<Store> {
        for sub in ["record", "inbox", "rooms"] {
            match fs::create_dir(dir.join(sub)) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
        }
        Ok(Store {
            dir: dir.to_path_buf(),
            last_id: Mutex::new((0, 0)),
        })
    }

    pub fn rooms_dir(&self) -> PathBuf {
        self.dir.join("rooms")
    }

    pub fn record_dir(&self) -> PathBuf {
        self.dir.join("record")
    }

    /// A new message id: a ULID, later than every one made before it here,
    /// so ids sort in the order messages came.
    pub fn new_id(&self) -> String {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut last = self.last_id.lock().unwrap();
        let next = if ms > last.0 {
            let mut bytes = [0u8; 16];
            rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty())
                .expect("getrandom");
            (ms, u128::from_le_bytes(bytes) & ((1 << 80) - 1))
        } else {
            (last.0, (last.1 + 1) & ((1 << 80) - 1))
        };
        *last = next;
        ulid(next.0, next.1)
    }

    /// The time now, as messages carry it.
    pub fn now() -> String {
        OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .unwrap()
            .format(&Rfc3339)
            .unwrap()
    }

    /// Appends `line` to the record, in the file for its day.
    pub fn record(&self, line: &Value) -> io::Result<()> {
        let day = line["at"]
            .as_str()
            .and_then(|a| a.get(..10))
            .unwrap_or("unknown");
        let mut f = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o640)
            .open(self.record_dir().join(format!("{day}.jsonl")))?;
        let mut bytes = serde_json::to_vec(line)?;
        bytes.push(b'\n');
        f.write_all(&bytes)?;
        f.sync_data()
    }

    /// The record's lines after the message `after` (all, without it),
    /// oldest first, at most `limit`. A day's file before `after`'s day is
    /// skipped unread: ids carry their time.
    pub fn read_after(&self, after: Option<&str>, limit: usize) -> io::Result<Vec<Value>> {
        let from_day = after.and_then(ulid_day);
        let mut days: Vec<String> = match fs::read_dir(self.record_dir()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            r => r?
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter_map(|n| n.strip_suffix(".jsonl").map(String::from))
                .filter(|d| d.len() == 10 && from_day.as_ref().is_none_or(|f| d >= f))
                .collect(),
        };
        days.sort();
        let mut out = Vec::new();
        for day in days {
            let text = fs::read_to_string(self.record_dir().join(format!("{day}.jsonl")))?;
            for line in text.lines() {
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

    fn inbox(&self, endpoint: &str) -> PathBuf {
        self.dir.join("inbox").join(endpoint)
    }

    /// Puts a message in `endpoint`'s inbox: a VM id, `human` or `system`.
    pub fn deliver(&self, endpoint: &str, m: &Message) -> io::Result<()> {
        let dir = self.inbox(endpoint);
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{}.tmp", m.id));
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o640)
            .open(&tmp)?;
        f.write_all(&serde_json::to_vec(m)?)?;
        f.sync_all()?;
        fs::rename(tmp, dir.join(format!("{}.json", m.id)))
    }

    fn names(&self, endpoint: &str) -> io::Result<(PathBuf, Vec<String>)> {
        let dir = self.inbox(endpoint);
        let mut names: Vec<String> = match fs::read_dir(&dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((dir, Vec::new())),
            r => r?
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|n| n.ends_with(".json") && !n.starts_with('.'))
                .collect(),
        };
        names.sort();
        Ok((dir, names))
    }

    /// The messages in `endpoint`'s inbox with an id greater than `after`
    /// (all, without it), oldest first. They stay until [`Store::ack`].
    pub fn list(&self, endpoint: &str, after: Option<&str>) -> io::Result<Vec<Message>> {
        let (dir, names) = self.names(endpoint)?;
        let mut out = Vec::new();
        for name in names {
            let id = name.trim_end_matches(".json");
            if after.is_some_and(|a| id <= a) {
                continue;
            }
            let path = dir.join(&name);
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                // Acknowledged between the listing and the read.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            match serde_json::from_slice(&bytes) {
                Ok(m) => out.push(m),
                Err(e) => eprintln!("mime: skipped unreadable {}: {e}", path.display()),
            }
        }
        Ok(out)
    }

    /// Removes the messages in `endpoint`'s inbox up to and including
    /// `upto`. Those already gone are no matter.
    pub fn ack(&self, endpoint: &str, upto: &str) -> io::Result<()> {
        let (dir, names) = self.names(endpoint)?;
        for name in names {
            if name.trim_end_matches(".json") <= upto {
                match fs::remove_file(dir.join(&name)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

/// The UTC day a ULID was made, as the record's files are named, or None
/// if it isn't one.
fn ulid_day(id: &str) -> Option<String> {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    if id.len() != 26 {
        return None;
    }
    let mut ms: u64 = 0;
    for c in id.bytes().take(10) {
        ms = ms * 32 + ALPHABET.iter().position(|&a| a == c)? as u64;
    }
    let t = OffsetDateTime::from_unix_timestamp((ms / 1000) as i64).ok()?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        t.year(),
        t.month() as u8,
        t.day()
    ))
}

/// A ULID's Crockford base32: 48 bits of milliseconds, 80 of randomness.
fn ulid(ms: u64, rand: u128) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let n = ((ms as u128) << 80) | rand;
    (0..26)
        .rev()
        .map(|i| ALPHABET[((n >> (i * 5)) & 31) as usize] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mime-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn message(s: &Store, text: &str) -> Message {
        Message {
            id: s.new_id(),
            at: Store::now(),
            from: "worker:330789ce".into(),
            to: "human".into(),
            type_: "question".into(),
            refs: vec![],
            re: None,
            wake: None,
            body: json!({ "text": text }),
        }
    }

    #[test]
    fn ids_sort_in_the_order_they_were_made() {
        let s = Store::open(&dir("ids")).unwrap();
        let ids: Vec<String> = (0..1000).map(|_| s.new_id()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        assert!(ids.iter().all(|i| i.len() == 26));
        assert_eq!(ulid(0, 0), "00000000000000000000000000");
    }

    #[test]
    fn inboxes_keep_messages_until_acknowledged() {
        let d = dir("inbox");
        let s = Store::open(&d).unwrap();
        let (a, b) = (message(&s, "one"), message(&s, "two"));
        s.deliver("human", &b).unwrap();
        s.deliver("human", &a).unwrap();
        assert_eq!(s.list("human", None).unwrap(), vec![a.clone(), b.clone()]);
        assert_eq!(s.list("human", None).unwrap().len(), 2);
        assert_eq!(s.list("human", Some(&a.id)).unwrap(), vec![b.clone()]);
        assert!(s.list("human", Some(&b.id)).unwrap().is_empty());
        s.ack("human", &a.id).unwrap();
        s.ack("human", &a.id).unwrap();
        assert_eq!(s.list("human", None).unwrap(), vec![b.clone()]);
        s.ack("human", &b.id).unwrap();
        assert!(s.list("human", None).unwrap().is_empty());
        assert!(s.list("nobody", None).unwrap().is_empty());
        s.ack("nobody", &b.id).unwrap();
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_record_is_read_after_an_id() {
        let d = dir("after");
        let s = Store::open(&d).unwrap();
        let ms: Vec<Message> = (0..5).map(|i| message(&s, &format!("m{i}"))).collect();
        for m in &ms {
            s.record(&serde_json::to_value(m).unwrap()).unwrap();
        }
        let ids = |v: Vec<Value>| {
            v.iter()
                .map(|l| l["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(s.read_after(None, 100).unwrap()).len(), 5);
        assert_eq!(
            ids(s.read_after(Some(&ms[2].id), 100).unwrap()),
            [ms[3].id.clone(), ms[4].id.clone()]
        );
        assert_eq!(
            ids(s.read_after(None, 2).unwrap()),
            [ms[0].id.clone(), ms[1].id.clone()]
        );
        assert!(s.read_after(Some(&ms[4].id), 100).unwrap().is_empty());
        assert_eq!(ulid_day(&ms[0].id).as_deref(), Some(&ms[0].at[..10]));
        assert_eq!(ulid_day("not-an-id"), None);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_record_is_a_file_per_day() {
        let d = dir("record");
        let s = Store::open(&d).unwrap();
        let m = message(&s, "one");
        s.record(&serde_json::to_value(&m).unwrap()).unwrap();
        s.record(&serde_json::to_value(&m).unwrap()).unwrap();
        let file = s.record_dir().join(format!("{}.jsonl", &m.at[..10]));
        assert_eq!(fs::read_to_string(file).unwrap().lines().count(), 2);
        fs::remove_dir_all(d).unwrap();
    }
}
