//! barre's record: every line it logs, on disk, a file per UTC day,
//! `YYYY-MM-DD.jsonl`, one JSON line each: what barre prints to the journal,
//! plus `id` and `at`. (docs/design/barre.md, "The record".) The shape is
//! mime's store's.
//!
//! Disk trouble never stops egress. A line is handed to a bounded channel
//! and written by a thread of its own; a full channel drops the line and
//! counts it, and a failed write counts too. The failure is said to the
//! journal once a minute at most, with how many lines were lost since, and
//! the next line is tried again.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Where the record is kept.
pub const DIR: &str = "/var/lib/barre/record";
/// Lines waiting for the disk, at most.
const QUEUE: usize = 8192;
/// How often a failure is said.
const SAY_EVERY: Duration = Duration::from_secs(60);
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const RANDOM_BITS: u32 = 80;

enum Msg {
    Line(Value),
    /// Answered when everything before it was written or lost.
    Flush(SyncSender<()>),
}

#[derive(Default)]
struct Trouble {
    /// Lines lost, ever, in this process.
    lost: AtomicU64,
    /// Lost since the failure was last said.
    unsaid: AtomicU64,
    said: Mutex<Option<Instant>>,
}

impl Trouble {
    fn lose(&self, why: &str) {
        self.lost.fetch_add(1, Ordering::Relaxed);
        self.unsaid.fetch_add(1, Ordering::Relaxed);
        // Never waits: a line that finds it taken is said by the next.
        let Ok(mut said) = self.said.try_lock() else {
            return;
        };
        if said.is_none_or(|t| t.elapsed() >= SAY_EVERY) {
            *said = Some(Instant::now());
            let n = self.unsaid.swap(0, Ordering::Relaxed);
            eprintln!("barre: record: {n} lines lost since the last report: {why}");
        }
    }
}

pub struct Record {
    dir: PathBuf,
    /// The last id's time and random part, so ids only grow.
    last_id: Mutex<(u64, u128)>,
    /// Each VM's first and last day in the record, so reading one VM's
    /// lines opens only those days' files, and an unknown VM none.
    vm_days: Mutex<BTreeMap<String, (String, String)>>,
    tx: SyncSender<Msg>,
    trouble: Arc<Trouble>,
}

impl Record {
    /// The record in `dir`, made if it isn't there; if it can't be, the
    /// failure shows when lines are written. Ids continue above the last
    /// line written.
    pub fn open(dir: &Path) -> Arc<Record> {
        Record::open_with(dir, QUEUE)
    }

    fn open_with(dir: &Path, queue: usize) -> Arc<Record> {
        if let Err(e) = make_dir(dir) {
            eprintln!("barre: record {}: {e}", dir.display());
        }
        let (tx, rx) = sync_channel(queue);
        let trouble = Arc::new(Trouble::default());
        let record = Arc::new(Record {
            dir: dir.to_path_buf(),
            last_id: Mutex::new(last_id(dir).unwrap_or((0, 0))),
            vm_days: Mutex::new(index_vms(dir)),
            tx,
            trouble: trouble.clone(),
        });
        let dir = dir.to_path_buf();
        std::thread::Builder::new()
            .name("barre-record".into())
            .spawn(move || writer(&dir, rx, &trouble))
            .expect("the record's writer thread");
        record
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// A new id and the time it stands for, as `at` has it: later than every
    /// id made before, here or before a restart.
    pub fn stamp(&self) -> (String, String) {
        let ms = now_ms();
        let mut last = self.last_id.lock().unwrap();
        let next = if ms > last.0 {
            let mut bytes = [0u8; 16];
            rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty())
                .expect("getrandom");
            // Half the space, so that adding one doesn't overflow in a
            // millisecond.
            (
                ms,
                u128::from_le_bytes(bytes) & ((1 << (RANDOM_BITS - 1)) - 1),
            )
        } else {
            (last.0, (last.1 + 1) & ((1 << RANDOM_BITS) - 1))
        };
        *last = next;
        (ulid(next.0, next.1), iso(next.0))
    }

    /// Hands `line`, which has its `id` and `at`, to be written. Never
    /// waits for the disk.
    pub fn append(&self, line: Value) {
        if let (Some(vm), Some(day)) = (line["vm"].as_str(), line["id"].as_str().and_then(id_day)) {
            note_day(&mut self.vm_days.lock().unwrap(), vm, &day);
        }
        if self.tx.try_send(Msg::Line(line)).is_err() {
            self.trouble.lose("the queue to the disk is full");
        }
    }

    /// Lines lost to the disk or to a full queue, since this process began.
    pub fn lost(&self) -> u64 {
        self.trouble.lost.load(Ordering::Relaxed)
    }

    /// Waits until what was appended has been written, or lost.
    pub fn flush(&self) {
        let (tx, rx) = sync_channel(1);
        if self.tx.send(Msg::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(10));
        }
    }

    /// See [`read_after`].
    pub fn read_after(
        &self,
        after: Option<&str>,
        vm: Option<&str>,
        refused: bool,
        limit: usize,
    ) -> io::Result<Vec<Value>> {
        read_after(&self.dir, after, vm, refused, limit)
    }

    /// See [`read_last`].
    pub fn read_last(
        &self,
        after: Option<&str>,
        vm: Option<&str>,
        n: usize,
    ) -> io::Result<Vec<Value>> {
        let span = match vm {
            None => None,
            Some(vm) => match self.vm_days.lock().unwrap().get(vm) {
                Some(span) => Some(span.clone()),
                None => return Ok(Vec::new()),
            },
        };
        read_last(
            &self.dir,
            after,
            vm,
            span.as_ref().map(|(a, b)| (a.as_str(), b.as_str())),
            n,
        )
    }

    /// Deletes the days' files older than `keep_days` days before `now_ms`.
    /// Returns how many.
    pub fn prune(&self, now_ms: u64, keep_days: u32) -> io::Result<usize> {
        let cutoff = day_of(now_ms.saturating_sub(keep_days as u64 * 86_400_000));
        let mut n = 0;
        for day in days(&self.dir, None)? {
            if day < cutoff {
                match fs::remove_file(self.dir.join(format!("{day}.jsonl"))) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => n += 1,
                }
            }
        }
        Ok(n)
    }
}

/// The record's lines after `after` (all, without it), oldest first, of
/// `vm` if given, only refusals if `refused`, at most `limit`. A day's
/// file before `after`'s day is skipped unread: ids carry their time.
pub fn read_after(
    dir: &Path,
    after: Option<&str>,
    vm: Option<&str>,
    refused: bool,
    limit: usize,
) -> io::Result<Vec<Value>> {
    let mut out = Vec::new();
    for day in days(dir, after.and_then(id_day).as_deref())? {
        for_each_line(dir, &day, |v| {
            if wanted(&v, after, vm, refused) {
                out.push(v);
            }
            out.len() < limit
        })?;
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

/// The last `n` lines of the record after `after`, of `vm` if given,
/// oldest first. Reads the newest days first, and stops when it has them.
/// `span` is the first and last day worth opening.
pub fn read_last(
    dir: &Path,
    after: Option<&str>,
    vm: Option<&str>,
    span: Option<(&str, &str)>,
    n: usize,
) -> io::Result<Vec<Value>> {
    let mut newest_first = days(dir, after.and_then(id_day).as_deref())?;
    newest_first.retain(|d| span.is_none_or(|(a, b)| d.as_str() >= a && d.as_str() <= b));
    newest_first.reverse();
    let mut out: Vec<Value> = Vec::new();
    for day in newest_first {
        let mut one = Vec::new();
        for_each_line(dir, &day, |v| {
            if wanted(&v, after, vm, false) {
                one.push(v);
            }
            true
        })?;
        one.append(&mut out);
        out = one;
        if out.len() >= n {
            break;
        }
    }
    let skip = out.len().saturating_sub(n);
    out.drain(..skip);
    Ok(out)
}

#[cfg(test)]
thread_local! {
    /// Day files opened by this thread.
    static OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn note_day(map: &mut BTreeMap<String, (String, String)>, vm: &str, day: &str) {
    match map.get_mut(vm) {
        Some((first, last)) => {
            if day < first.as_str() {
                *first = day.to_string();
            }
            if day > last.as_str() {
                *last = day.to_string();
            }
        }
        None => {
            map.insert(vm.to_string(), (day.to_string(), day.to_string()));
        }
    }
}

/// One pass over the record: each VM's first and last day.
fn index_vms(dir: &Path) -> BTreeMap<String, (String, String)> {
    let mut map = BTreeMap::new();
    for day in days(dir, None).unwrap_or_default() {
        let _ = for_each_line(dir, &day, |v| {
            if let Some(vm) = v["vm"].as_str() {
                note_day(&mut map, vm, &day);
            }
            true
        });
    }
    map
}

/// The days with a file, from `from_day` on, oldest first.
fn days(dir: &Path, from_day: Option<&str>) -> io::Result<Vec<String>> {
    let mut days: Vec<String> = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        r => r?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter_map(|n| n.strip_suffix(".jsonl").map(String::from))
            .filter(|d| is_day(d) && from_day.is_none_or(|f| d.as_str() >= f))
            .collect(),
    };
    days.sort();
    Ok(days)
}

/// Whether a line is one asked for.
fn wanted(v: &Value, after: Option<&str>, vm: Option<&str>, refused: bool) -> bool {
    after.is_none_or(|a| v["id"].as_str().is_some_and(|id| id > a))
        && vm.is_none_or(|vm| v["vm"] == vm)
        && (!refused || is_refusal(v))
}

/// A line that is a refusal.
pub fn is_refusal(v: &Value) -> bool {
    v["decision"] == "refuse"
}

/// Calls `f` with each line of a day's file that is JSON, until it says
/// no. A file that isn't there is empty; a line cut off by a crash is skipped.
fn for_each_line(dir: &Path, day: &str, mut f: impl FnMut(Value) -> bool) -> io::Result<()> {
    #[cfg(test)]
    OPENED.with(|o| o.set(o.get() + 1));
    let file = match fs::File::open(dir.join(format!("{day}.jsonl"))) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for line in BufReader::new(file).split(b'\n') {
        let Ok(v) = serde_json::from_slice::<Value>(&line?) else {
            continue;
        };
        if !f(v) {
            break;
        }
    }
    Ok(())
}

/// The directory, 0750 whatever the umask (the service's is 0077): the
/// group `barre log` runs in reads it.
fn make_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o750)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o750))
}

/// The writer thread: lines in the order they came, to the day's file.
fn writer(dir: &Path, rx: std::sync::mpsc::Receiver<Msg>, trouble: &Trouble) {
    let mut open: Option<(String, fs::File)> = None;
    for msg in rx {
        let line = match msg {
            Msg::Flush(done) => {
                let _ = done.send(());
                continue;
            }
            Msg::Line(l) => l,
        };
        if let Err(e) = write_line(dir, &mut open, &line) {
            // Whatever it was, the next line starts afresh.
            open = None;
            trouble.lose(&format!("{}: {e}", dir.display()));
        }
    }
}

fn write_line(dir: &Path, open: &mut Option<(String, fs::File)>, line: &Value) -> io::Result<()> {
    let day = line["id"]
        .as_str()
        .and_then(id_day)
        .ok_or_else(|| io::Error::other("a line without an id"))?;
    if open.as_ref().is_none_or(|(d, _)| *d != day) {
        make_dir(dir)?;
        let f = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o640)
            .open(dir.join(format!("{day}.jsonl")))?;
        // 0640 whatever the umask.
        f.set_permissions(fs::Permissions::from_mode(0o640))?;
        *open = Some((day, f));
    }
    let mut bytes = serde_json::to_vec(line)?;
    bytes.push(b'\n');
    match open {
        Some((_, f)) => f.write_all(&bytes),
        None => Ok(()),
    }
}

/// The id of the last line of the newest file, if there is one.
fn last_id(dir: &Path) -> Option<(u64, u128)> {
    let mut days: Vec<String> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".jsonl").map(String::from))
        .filter(|d| is_day(d))
        .collect();
    days.sort();
    for day in days.iter().rev() {
        let mut last = None;
        let _ = for_each_line(dir, day, |v| {
            if let Some(id) = v["id"].as_str().and_then(parse_ulid) {
                last = Some(last.map_or(id, |l: (u64, u128)| l.max(id)));
            }
            true
        });
        if last.is_some() {
            return last;
        }
    }
    None
}

fn is_day(d: &str) -> bool {
    let b = d.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A time in milliseconds as RFC 3339.
pub fn iso(ms: u64) -> String {
    OffsetDateTime::from_unix_timestamp_nanos(ms as i128 * 1_000_000)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

/// The UTC day of a time in milliseconds, as the files are named.
pub fn day_of(ms: u64) -> String {
    let t = OffsetDateTime::from_unix_timestamp((ms / 1000) as i64)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    format!("{:04}-{:02}-{:02}", t.year(), t.month() as u8, t.day())
}

/// The UTC day an id was made, or None if it isn't one.
pub fn id_day(id: &str) -> Option<String> {
    parse_ulid(id).map(|(ms, _)| day_of(ms))
}

/// An id's time and random part, if it is a ULID.
fn parse_ulid(id: &str) -> Option<(u64, u128)> {
    if id.len() != 26 {
        return None;
    }
    let mut n: u128 = 0;
    for c in id.bytes() {
        n = n << 5 | ALPHABET.iter().position(|&a| a == c.to_ascii_uppercase())? as u128;
    }
    // 130 bits held in 128: a first character past 7 isn't a ULID.
    if id.as_bytes()[0] > b'7' {
        return None;
    }
    Some(((n >> RANDOM_BITS) as u64, n & ((1 << RANDOM_BITS) - 1)))
}

/// The smallest id for a time in milliseconds: a cursor for "from then".
pub fn id_at(ms: u64) -> String {
    ulid(ms, 0)
}

/// A ULID's Crockford base32: 48 bits of milliseconds, 80 of randomness.
fn ulid(ms: u64, rand: u128) -> String {
    let n = ((ms as u128) << RANDOM_BITS) | rand;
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
        let dir = std::env::temp_dir().join(format!("barre-record-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn log(r: &Record, mut line: Value) -> Value {
        let (id, at) = r.stamp();
        line["id"] = json!(id);
        line["at"] = json!(at);
        r.append(line.clone());
        line
    }

    #[test]
    fn ids_grow_and_carry_their_time() {
        let d = dir("ids");
        let r = Record::open(&d);
        let ids: Vec<String> = (0..1000).map(|_| r.stamp().0).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        assert!(ids.iter().all(|i| i.len() == 26));
        assert_eq!(ulid(0, 0), "0".repeat(26));
        let (ms, _) = parse_ulid(&ids[0]).unwrap();
        assert!(now_ms() - ms < 5000);
        assert_eq!(id_day(&id_at(86_400_000 * 3 + 5)).unwrap(), "1970-01-04");
        assert_eq!(id_day("0000001766000000-000000000001"), None);
        assert_eq!(iso(1_000), "1970-01-01T00:00:01Z");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn lines_are_written_to_the_days_file_and_ids_continue_after_a_restart() {
        let d = dir("write");
        let r = Record::open(&d);
        let a = log(&r, json!({"vm": "aaaa", "event": "connect"}));
        let b = log(
            &r,
            json!({"vm": "bbbb", "event": "connect", "decision": "refuse"}),
        );
        r.flush();
        let file = d.join(format!("{}.jsonl", day_of(now_ms())));
        assert_eq!(fs::read_to_string(&file).unwrap().lines().count(), 2);
        let mode =
            |p: &Path| std::os::unix::fs::MetadataExt::mode(&fs::metadata(p).unwrap()) & 0o777;
        assert_eq!(mode(&file), 0o640);
        assert_eq!(mode(&d), 0o750);
        assert_eq!(
            r.read_after(None, None, false, 10).unwrap(),
            vec![a.clone(), b.clone()]
        );
        assert_eq!(
            r.read_after(None, Some("bbbb"), false, 10).unwrap(),
            vec![b.clone()]
        );
        assert_eq!(r.read_after(None, None, true, 10).unwrap(), vec![b.clone()]);
        assert_eq!(
            r.read_after(a["id"].as_str(), None, false, 10).unwrap(),
            vec![b.clone()]
        );
        assert_eq!(r.read_after(None, None, false, 1).unwrap(), vec![a.clone()]);
        assert_eq!(r.read_last(None, None, 1).unwrap(), vec![b.clone()]);

        // A restart continues above the last id, even if the clock went back:
        // a line from a day ahead is the last one.
        let ahead = id_at(now_ms() + 86_400_000 * 2);
        let file = d.join(format!("{}.jsonl", id_day(&ahead).unwrap()));
        fs::write(&file, format!("{}\n", json!({"id": ahead, "vm": "aaaa"}))).unwrap();
        let again = Record::open(&d);
        let c = log(&again, json!({"vm": "aaaa"}));
        assert!(c["id"].as_str().unwrap() > ahead.as_str());
        again.flush();
        assert_eq!(again.read_last(None, None, 1).unwrap(), vec![c]);
        assert_eq!(
            again
                .read_after(b["id"].as_str(), None, false, 10)
                .unwrap()
                .len(),
            2
        );
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_record_that_cant_be_written_loses_lines_and_counts_them() {
        let d = dir("broken");
        fs::create_dir_all(&d).unwrap();
        // A file where the record's directory should be.
        let bad = d.join("record");
        fs::write(&bad, "not a directory").unwrap();
        let r = Record::open(&bad);
        for _ in 0..5 {
            log(&r, json!({"vm": "aaaa"}));
        }
        r.flush();
        assert_eq!(r.lost(), 5);
        // Said once, the other four are counted for the next report.
        assert_eq!(r.trouble.unsaid.load(Ordering::Relaxed), 4);

        // It's tried again on the next line: with the file gone, they land.
        fs::remove_file(&bad).unwrap();
        let line = log(&r, json!({"vm": "bbbb"}));
        r.flush();
        assert_eq!(r.lost(), 5);
        assert_eq!(r.read_after(None, None, false, 10).unwrap(), vec![line]);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_full_queue_drops_and_counts_without_waiting() {
        let d = dir("full");
        let r = Record::open_with(&d, 2);
        // Stop the writer by taking the channel's far end: send until full.
        let started = Instant::now();
        for _ in 0..10_000 {
            log(&r, json!({"vm": "aaaa"}));
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        r.flush();
        let written = r.read_after(None, None, false, 100_000).unwrap().len() as u64;
        assert_eq!(written + r.lost(), 10_000);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn days_past_keep_days_are_deleted() {
        let d = dir("prune");
        fs::create_dir_all(&d).unwrap();
        let r = Record::open(&d);
        let now = 100 * 86_400_000 + 3_600_000;
        for day in [0u64, 9, 10, 11, 99, 100] {
            fs::write(
                d.join(format!("{}.jsonl", day_of(day * 86_400_000))),
                "{}\n",
            )
            .unwrap();
        }
        fs::write(d.join("notes.txt"), "kept").unwrap();
        // 90 days: day 10 is the oldest kept.
        assert_eq!(r.prune(now, 90).unwrap(), 2);
        let mut left: Vec<String> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let want: Vec<String> = [10u64, 11, 99, 100]
            .iter()
            .map(|d| format!("{}.jsonl", day_of(d * 86_400_000)))
            .chain(["notes.txt".to_string()])
            .collect();
        let mut want = want;
        want.sort();
        assert_eq!(left, want);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn one_vms_last_lines_open_only_its_days() {
        let d = dir("span");
        fs::create_dir_all(&d).unwrap();
        // 30 days of a busy VM; "short" only on day 12 and 13.
        for day in 0..30u64 {
            let at = day * 86_400_000;
            let mut text = format!("{}\n", json!({"id": id_at(at), "vm": "busy"}));
            if day == 12 || day == 13 {
                text += &format!("{}\n", json!({"id": id_at(at + 1), "vm": "short"}));
            }
            fs::write(d.join(format!("{}.jsonl", day_of(at))), text).unwrap();
        }
        let r = Record::open(&d);
        let opened = || OPENED.with(|o| o.replace(0));
        opened();
        assert_eq!(r.read_last(None, Some("short"), 200).unwrap().len(), 2);
        assert_eq!(opened(), 2, "its two days, not the thirty");
        assert!(r.read_last(None, Some("nobody"), 200).unwrap().is_empty());
        assert_eq!(opened(), 0, "an unknown VM opens nothing");
        // A line logged now moves the VM's span to today.
        log(&r, json!({"vm": "short"}));
        r.flush();
        assert_eq!(r.read_last(None, Some("short"), 200).unwrap().len(), 3);
        let _ = fs::remove_dir_all(d);
    }
}
