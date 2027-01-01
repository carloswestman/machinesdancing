//! The dashboard's numbers (docs/design/web-app.md, "W3: what each dashboard
//! number is made of"). Built once on start from the last 30 days of
//! regisseur's event record, mime's record and barre's refusals, read in
//! pages, then kept current from each tool's `follow`. `GET /api/metrics` answers from what is
//! held here and reads no record.
//!
//! Events from before regisseur's #84 lack some fields (`ticket.seen`, the
//! budget, `kind`, the token split). Nothing is guessed for them: what can't
//! be computed is counted in `gaps` and the page says so.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::App;

/// How much is read on start: the longest range.
pub const WINDOW_DAYS: i64 = 30;
/// Lines asked for per page.
const PAGE: usize = 1000;
pub(crate) const DAY_MS: i64 = 86_400_000;

// ---- Time ----

/// An RFC 3339 time as milliseconds since the epoch.
pub fn parse_time(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, se) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut rest = &s[19..];
    let mut ms = 0;
    if let Some(frac) = rest.strip_prefix('.') {
        let n = frac.bytes().take_while(u8::is_ascii_digit).count();
        let digits = &frac[..n];
        let three: String = digits.chars().chain("000".chars()).take(3).collect();
        ms = three.parse().ok()?;
        rest = &frac[n..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        r if r.len() == 6 && (r.starts_with('+') || r.starts_with('-')) => {
            let sign = if r.starts_with('-') { -1 } else { 1 };
            let oh: i64 = r.get(1..3)?.parse().ok()?;
            let om: i64 = r.get(4..6)?.parse().ok()?;
            sign * (oh * 60 + om) * 60_000
        }
        _ => return None,
    };
    let days = days_from_civil(y, mo, d);
    Some(days * DAY_MS + ((h * 60 + mi) * 60 + se) * 1000 + ms - offset)
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The UTC day of a time, `YYYY-MM-DD`.
pub fn day_of(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(DAY_MS));
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub fn iso(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let rem = secs.rem_euclid(DAY_MS / 1000);
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        day_of(ms),
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// ---- The range ----

/// A range: the last N UTC days, today included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    Day,
    Week,
    Month,
}

impl Range {
    pub fn parse(s: &str) -> Option<Range> {
        match s {
            "1d" => Some(Range::Day),
            "7d" => Some(Range::Week),
            "30d" => Some(Range::Month),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Range::Day => "1d",
            Range::Week => "7d",
            Range::Month => "30d",
        }
    }
    fn days(self) -> i64 {
        match self {
            Range::Day => 1,
            Range::Week => 7,
            Range::Month => 30,
        }
    }
    /// The start of the first day of the range.
    fn start(self, now: i64) -> i64 {
        now.div_euclid(DAY_MS) * DAY_MS - (self.days() - 1) * DAY_MS
    }
}

// ---- What is held ----

#[derive(Clone, Default, Debug)]
struct Budget {
    turns: Option<u64>,
    tokens: Option<u64>,
}

#[derive(Default, Debug)]
struct Agent {
    ticket: String,
    budget: Option<Budget>,
    turns: u64,
    tokens: u64,
}

#[derive(Default, Debug)]
struct Transition {
    at: i64,
    to: String,
}

#[derive(Default, Debug)]
struct Ticket {
    seen_at: Option<i64>,
    transitions: Vec<Transition>,
    first_in_flight: Option<i64>,
    last_done: Option<i64>,
    /// When it last ended (done or cancelled).
    last_end: Option<i64>,
    seconds: u64,
    vms: BTreeSet<String>,
    /// Turns and tokens by day.
    by_day: BTreeMap<String, (u64, u64)>,
    last_event: i64,
    /// The events of the timeline (`TIMELINE`), oldest first, as recorded.
    events: Vec<Value>,
    /// Whether the oldest were dropped for `TIMELINE_MAX`.
    events_cut: bool,
}

/// The events `GET /api/tickets/:id/events` gives.
const TIMELINE: &[&str] = &[
    "ticket.seen",
    "ticket.state",
    "agent.spawned",
    "agent.removed",
    "agent.parked",
    "agent.woken",
    "agent.wake-failing",
    "turn.started",
    "turn.ended",
    "not-ready",
    "review",
    "review.posted",
    "ask.dismissed",
    "conflict",
    "branch.updated",
    "error",
];
/// The most events held for one ticket; a ticket of 20 turns has about 80.
const TIMELINE_MAX: usize = 2000;

#[derive(Default, Debug)]
struct Day {
    turns: u64,
    seconds: u64,
    tokens: u64,
    tokens_in: u64,
    tokens_out: u64,
    tokens_cache_write: u64,
    tokens_cache_read: u64,
    /// Turns with a split / with a total but no split / with no number.
    turns_split: u64,
    turns_unsplit: u64,
    turns_no_tokens: u64,
    check: u64,
    nudge: u64,
    /// `not-ready` events from before `kind` existed: only the check wrote them.
    check_unkinded: u64,
    /// Ready-for-reviews regisseur accepted: `ticket.state` from `in-flight` to `review`.
    ready_ok: u64,
    refused: u64,
    reasons: BTreeMap<String, u64>,
    vms: BTreeSet<String>,
    blocked: BTreeMap<String, u64>,
}

/// One thing that went wrong, kept to list with its ticket.
#[derive(Debug)]
struct Problem {
    at: i64,
    /// "block", "failed-ready" or "mime-refused".
    kind: &'static str,
    reason: String,
    ticket: Option<String>,
    /// For a mime refusal, the µVM that sent it: its ticket is found when reporting.
    vm: Option<String>,
}

/// The most problems held; older ones are dropped.
const PROBLEMS_MAX: usize = 5000;

#[derive(Debug)]
struct Question {
    vm: String,
    endpoint: String,
    /// The room it was asked in, if it was: an answer there closes it by `re`, refs, or order.
    room: Option<String>,
    at: i64,
    answered: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct SourceState {
    /// A page or a stream of it was read at least once.
    pub loaded: bool,
    /// Whether the tool answers now.
    pub up: bool,
    pub error: Option<String>,
    pub last_id: Option<String>,
}

/// What the app keeps of one room's posts: when the last was accepted, and the posts that open
/// or close an ask (a question, a `propose-…`, the human's answers), as `room_waits` reads them.
#[derive(Default, Debug)]
struct RoomLog {
    last: Option<String>,
    asks: Vec<Value>,
}

#[derive(Default, Debug)]
pub struct State {
    tickets: BTreeMap<String, Ticket>,
    agents: BTreeMap<String, Agent>,
    days: BTreeMap<String, Day>,
    questions: BTreeMap<String, Question>,
    /// What each room's posts add up to (`GET /api/rooms`), by room name.
    rooms: BTreeMap<String, RoomLog>,
    /// The id of the latest accepted ready-for-review, by the pull request it names.
    ready: BTreeMap<String, String>,
    /// The proposals no longer waiting, by id: the reviews regisseur posted (`review.posted`) and
    /// what the human dismissed (`ask.dismissed`).
    posted: BTreeSet<String>,
    problems: Vec<Problem>,
    /// VMs with a turn started and not ended.
    open_turns: BTreeSet<String>,
    interrupted: u64,
    /// The first moment an event with a #84 field was seen.
    post84_since: Option<i64>,
    pub regisseur: SourceState,
    pub mime: SourceState,
    pub barre: SourceState,
    /// barre's refused connections of the window, oldest first. All of them:
    /// the instance's are picked out when it reports, since a VM's events can
    /// come after barre's first line for it.
    barre_refusals: Vec<Value>,
    /// The VMs this instance has had in the window, as regisseur's events and
    /// mime's lines name them, and when each was last named (ms). What
    /// barre's lines are filtered by (docs/design/instances.md, "The web app").
    owned: BTreeMap<String, i64>,
    folded: u64,
}

pub(crate) fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str()
}

impl State {
    fn own(&mut self, vm: &str, at: i64) {
        let seen = self.owned.entry(vm.to_string()).or_insert(at);
        *seen = (*seen).max(at);
    }

    /// Whether this instance has had the VM in the window.
    pub fn owns(&self, vm: &str) -> bool {
        self.owned.contains_key(vm)
    }

    /// The VMs this instance has had in the window.
    pub fn owned_vms(&self) -> BTreeSet<String> {
        self.owned.keys().cloned().collect()
    }

    fn day(&mut self, ms: i64) -> &mut Day {
        self.days.entry(day_of(ms)).or_default()
    }

    fn problem(&mut self, p: Problem) {
        if self.problems.len() >= PROBLEMS_MAX {
            self.problems.remove(0);
        }
        self.problems.push(p);
    }

    fn post84(&mut self, at: i64) {
        if self.post84_since.is_none_or(|p| at < p) {
            self.post84_since = Some(at);
        }
    }

    /// One event of regisseur's record.
    pub fn fold_regisseur(&mut self, e: &Value) {
        if let Some(id) = s(e, "id") {
            self.regisseur.last_id = Some(id.to_string());
        }
        let Some(at) = s(e, "at").and_then(parse_time) else {
            return;
        };
        self.folded += 1;
        if let Some(vm) = s(e, "vm") {
            self.own(vm, at);
        }
        let ticket = s(e, "ticket").map(String::from);
        if let Some(t) = &ticket {
            let t = self.tickets.entry(t.clone()).or_default();
            t.last_event = t.last_event.max(at);
            if s(e, "event").is_some_and(|n| TIMELINE.contains(&n)) {
                if t.events.len() >= TIMELINE_MAX {
                    t.events.remove(0);
                    t.events_cut = true;
                }
                t.events.push(e.clone());
            }
        }
        match s(e, "event") {
            Some("review.posted") => {
                if let Some(p) = s(e, "proposal") {
                    self.posted.insert(p.to_string());
                }
            }
            Some("ask.dismissed") => {
                if let Some(p) = s(e, "message") {
                    self.posted.insert(p.to_string());
                }
            }
            Some("ticket.seen") => {
                self.post84(at);
                if let Some(t) = ticket {
                    let t = self.tickets.entry(t).or_default();
                    t.seen_at = Some(t.seen_at.map_or(at, |p| p.min(at)));
                }
            }
            Some("ticket.state") => {
                let (Some(t), Some(to)) = (ticket.clone(), s(e, "to")) else {
                    return;
                };
                if e.get("by").is_some() && e.get("why").is_some() {
                    self.post84(at);
                }
                // An accepted ready-for-review is the one that moved its ticket from
                // `in-flight` to `review` (regisseur's own change, not a human's edit):
                // a refused one leaves the ticket in `in-flight`.
                if to == "review"
                    && s(e, "from") == Some("in-flight")
                    && s(e, "by") != Some("human")
                {
                    self.day(at).ready_ok += 1;
                }
                if to == "blocked" {
                    let k = s(e, "kind").unwrap_or("unknown").to_string();
                    *self.day(at).blocked.entry(k.clone()).or_default() += 1;
                    let why = s(e, "why").map_or(k.clone(), String::from);
                    self.problem(Problem {
                        at,
                        kind: "block",
                        reason: if why == k { k } else { format!("{k}: {why}") },
                        ticket: ticket.clone(),
                        vm: None,
                    });
                }
                let tk = self.tickets.entry(t).or_default();
                match to {
                    "in-flight" if tk.first_in_flight.is_none() => tk.first_in_flight = Some(at),
                    "done" => {
                        tk.last_done = Some(at);
                        tk.last_end = Some(at);
                    }
                    "cancelled" => tk.last_end = Some(at),
                    _ => {}
                }
                tk.transitions.push(Transition {
                    at,
                    to: to.to_string(),
                });
            }
            Some("agent.spawned") => {
                let (Some(vm), Some(t)) = (s(e, "vm"), ticket) else {
                    return;
                };
                let budget = e.get("budget").filter(|b| b.is_object()).map(|b| Budget {
                    turns: b["turns"].as_u64(),
                    tokens: b["tokens"].as_u64(),
                });
                if budget.is_some() {
                    self.post84(at);
                }
                self.tickets
                    .entry(t.clone())
                    .or_default()
                    .vms
                    .insert(vm.into());
                let a = self.agents.entry(vm.into()).or_default();
                a.ticket = t;
                a.budget = budget;
            }
            Some("agent.removed") => {
                if let Some(vm) = s(e, "vm")
                    && self.open_turns.remove(vm)
                {
                    self.interrupted += 1;
                }
            }
            Some("turn.started") => {
                if let Some(vm) = s(e, "vm")
                    && !self.open_turns.insert(vm.to_string())
                {
                    // The earlier turn never ended: a restart cut it short.
                    self.interrupted += 1;
                }
            }
            Some("turn.ended") => self.fold_turn(e, at, ticket),
            Some("not-ready") => {
                self.problem(Problem {
                    at,
                    kind: "failed-ready",
                    reason: s(e, "reason").unwrap_or("no reason given").to_string(),
                    ticket: ticket.clone(),
                    vm: None,
                });
                let d = self.day(at);
                match s(e, "kind") {
                    Some("nudge") => d.nudge += 1,
                    Some(_) => d.check += 1,
                    None => {
                        d.check += 1;
                        d.check_unkinded += 1;
                    }
                }
            }
            _ => {}
        }
    }

    fn fold_turn(&mut self, e: &Value, at: i64, ticket: Option<String>) {
        let vm = s(e, "vm").map(String::from);
        if let Some(vm) = &vm {
            self.open_turns.remove(vm);
        }
        let secs = e["seconds"].as_u64().unwrap_or(0);
        let total = e["tokens"].as_u64();
        let split = [
            "tokens_in",
            "tokens_out",
            "tokens_cache_write",
            "tokens_cache_read",
        ]
        .map(|k| e[k].as_u64());
        let has_split = split.iter().any(Option::is_some);
        if has_split {
            self.post84(at);
        }
        let day_key = day_of(at);
        let d = self.days.entry(day_key.clone()).or_default();
        d.turns += 1;
        d.seconds += secs;
        match total {
            Some(n) => {
                d.tokens += n;
                if has_split {
                    d.turns_split += 1;
                } else {
                    d.turns_unsplit += 1;
                }
            }
            None => d.turns_no_tokens += 1,
        }
        d.tokens_in += split[0].unwrap_or(0);
        d.tokens_out += split[1].unwrap_or(0);
        d.tokens_cache_write += split[2].unwrap_or(0);
        d.tokens_cache_read += split[3].unwrap_or(0);
        if let Some(vm) = &vm {
            d.vms.insert(vm.clone());
        }
        if let Some(t) = ticket {
            let tk = self.tickets.entry(t.clone()).or_default();
            tk.seconds += secs;
            let e = tk.by_day.entry(day_key).or_default();
            e.0 += 1;
            e.1 += total.unwrap_or(0);
            if let Some(vm) = vm {
                tk.vms.insert(vm.clone());
                let a = self.agents.entry(vm).or_default();
                if a.ticket.is_empty() {
                    a.ticket = t;
                }
                a.turns += 1;
                a.tokens += total.unwrap_or(0);
            }
        }
    }

    /// One line of mime's record.
    pub fn fold_mime(&mut self, l: &Value) {
        if let Some(id) = s(l, "id") {
            self.mime.last_id = Some(id.to_string());
        }
        let Some(at) = s(l, "at").and_then(parse_time) else {
            return;
        };
        self.folded += 1;
        // mime names an agent `ROLE:VM`; the VMs of an instance's mime are its own.
        for end in ["from", "to"] {
            if let Some((_, vm)) = s(l, end).and_then(|e| e.split_once(':')) {
                self.own(vm, at);
            }
        }
        if s(l, "outcome") == Some("refused") {
            let reason = s(l, "reason").unwrap_or("no reason given").to_string();
            let vm = s(l, "from").map(|f| f.split_once(':').map_or(f, |(_, vm)| vm).to_string());
            self.problem(Problem {
                at,
                kind: "mime-refused",
                reason: reason.clone(),
                ticket: None,
                vm,
            });
            let d = self.day(at);
            d.refused += 1;
            // A day's distinct reasons are bounded.
            let key = if d.reasons.contains_key(&reason) || d.reasons.len() < 50 {
                reason
            } else {
                "other reasons".to_string()
            };
            *d.reasons.entry(key).or_default() += 1;
            return;
        }
        let (Some(id), Some(from), Some(to)) = (s(l, "id"), s(l, "from"), s(l, "to")) else {
            return;
        };
        let room = to.strip_prefix("room:");
        if let Some(room) = room {
            self.fold_room_post(room, l);
        }
        if s(l, "type") == Some("ready-for-review")
            && let Some(pr) = l["body"]["pull_request"].as_str()
        {
            self.ready.insert(pr.to_string(), id.to_string());
        }
        match s(l, "type") {
            Some("question") if to == "human" || room.is_some() => {
                let vm = from.split_once(':').map_or(from, |(_, vm)| vm);
                self.questions.insert(
                    id.to_string(),
                    Question {
                        vm: vm.to_string(),
                        endpoint: from.to_string(),
                        room: room.map(str::to_string),
                        at,
                        answered: None,
                    },
                );
            }
            Some("answer") if from == "human" => {
                let mut refs: Vec<&str> = l["refs"]
                    .as_array()
                    .map(|r| r.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                // In a room, `re` names a question too (as `room_waits` reads it).
                if room.is_some() {
                    refs.extend(s(l, "re"));
                }
                if refs.is_empty() {
                    // From a shell, with no refs: the agent's earlier questions, or the room's.
                    for (qid, q) in self.questions.iter_mut() {
                        let same = match room {
                            Some(r) => q.room.as_deref() == Some(r),
                            None => q.room.is_none() && q.endpoint == to,
                        };
                        if same && q.answered.is_none() && qid.as_str() < id {
                            q.answered = Some(at);
                        }
                    }
                } else {
                    for r in refs {
                        if let Some(q) = self.questions.get_mut(r)
                            && q.answered.is_none()
                        {
                            q.answered = Some(at);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// One accepted post to a room.
    fn fold_room_post(&mut self, room: &str, l: &Value) {
        let r = self.rooms.entry(room.to_string()).or_default();
        r.last = l["at"].as_str().map(str::to_string);
        let ty = s(l, "type").unwrap_or_default();
        let human = l["from"] == "human";
        if (human && (ty == "answer" || ty == "note"))
            || (!human && (ty == "question" || ty.starts_with("propose-")))
        {
            r.asks.push(json!({
                "id": l["id"], "type": l["type"], "from": l["from"],
                "refs": l["refs"], "re": l["re"], "pull_request": l["body"]["pull_request"],
            }));
            if human {
                // Answered asks are no longer needed: keep the open ones.
                r.asks = crate::api::open_asks(&r.asks)
                    .into_iter()
                    .cloned()
                    .collect();
            }
        }
    }

    /// A room's last accepted post (RFC 3339) and what it waits on the human for, from what
    /// has been read of the record.
    pub fn room_summary(
        &self,
        room: &str,
        tickets: Option<&[Value]>,
    ) -> (Option<String>, Option<Value>) {
        match self.rooms.get(room) {
            Some(r) => (
                r.last.clone(),
                crate::api::room_waits(&r.asks, |q| {
                    let ready = q["pull_request"]
                        .as_str()
                        .and_then(|pr| self.ready.get(pr))
                        .map(String::as_str);
                    let posted = q["id"].as_str().is_some_and(|i| self.posted.contains(i));
                    crate::api::review_stands(q, tickets, ready, posted)
                }),
            ),
            None => (None, None),
        }
    }

    /// Forgets what is older than the window, so a process that stays up
    /// doesn't grow without bound.
    pub fn prune(&mut self, now: i64) {
        let keep = now - (WINDOW_DAYS + 5) * DAY_MS;
        let day = day_of(keep);
        self.days.retain(|d, _| *d >= day);
        self.questions.retain(|_, q| q.at >= keep);
        self.barre_refusals
            .retain(|l| s(l, "at").and_then(parse_time).is_none_or(|at| at >= keep));
        self.owned.retain(|_, at| *at >= keep);
        let dropped: Vec<String> = self
            .tickets
            .iter()
            .filter(|(_, t)| t.last_event < keep)
            .map(|(k, _)| k.clone())
            .collect();
        for k in dropped {
            if let Some(t) = self.tickets.remove(&k) {
                for vm in t.vms {
                    self.agents.remove(&vm);
                    self.open_turns.remove(&vm);
                }
            }
        }
    }

    /// A ticket's timeline: its events as recorded, oldest first, and whether
    /// the oldest were dropped. `None` for a ticket no event was folded for.
    pub fn timeline(&self, id: &str) -> Option<(Vec<Value>, bool)> {
        self.tickets
            .get(id)
            .map(|t| (t.events.clone(), t.events_cut))
    }

    fn source(&self, name: &str) -> &SourceState {
        match name {
            "mime" => &self.mime,
            "barre" => &self.barre,
            _ => &self.regisseur,
        }
    }

    /// One line of barre's record: only its refusals are kept.
    pub fn fold_barre(&mut self, l: &Value) {
        if let Some(id) = s(l, "id") {
            self.barre.last_id = Some(id.to_string());
        }
        self.folded += 1;
        if l["decision"] == "refuse" {
            self.barre_refusals.push(l.clone());
        }
    }

    /// barre's section of the report: its refusals in the days.
    fn barre_report(&self, days: &[String], now: i64) -> Value {
        if self.barre.loaded {
            let mine: Vec<Value> = self
                .barre_refusals
                .iter()
                .filter(|l| s(l, "vm").is_some_and(|vm| self.owns(vm)))
                .cloned()
                .collect();
            barre_section(&mine, days, now)
        } else {
            barre_down(self.barre.error.as_deref().unwrap_or("not read yet"))
        }
    }

    /// The numbers for `range`, as of `now`. `barre` is barre's section,
    /// built apart (see [`barre_section`]).
    pub fn report(&self, range: Range, now: i64, barre: Value) -> Value {
        let start = range.start(now);
        let first_day = day_of(start);
        let days: Vec<String> = (0..range.days())
            .map(|i| day_of(start + i * DAY_MS))
            .collect();
        let in_range = |d: &str| d >= first_day.as_str();
        let empty = Day::default();
        let day = |d: &str| self.days.get(d).unwrap_or(&empty);

        // A section is available when every tool it needs has been read.
        let section = |needs: &[&str], body: Value| -> Value {
            let down: Vec<&str> = needs
                .iter()
                .copied()
                .filter(|n| !self.source(n).loaded)
                .collect();
            let mut v = if down.is_empty() { body } else { json!({}) };
            v["needs"] = json!(needs);
            v["available"] = json!(down.is_empty());
            v["unavailable"] = json!(down);
            v
        };

        let throughput_days: Vec<Value> = days
            .iter()
            .map(|d| {
                let n = self
                    .tickets
                    .values()
                    .filter(|t| t.last_done.is_some_and(|x| day_of(x) == *d))
                    .count();
                json!({"day": d, "done": n})
            })
            .collect();
        let done_total: u64 = throughput_days
            .iter()
            .map(|d| d["done"].as_u64().unwrap_or(0))
            .sum();

        // Cycle time.
        let mut cycles = Vec::new();
        let (mut no_start, mut with_cycle) = (0u64, 0u64);
        for (id, t) in &self.tickets {
            let Some(done) = t.last_done.filter(|d| *d >= start) else {
                continue;
            };
            let (from, basis) = match (t.seen_at, t.first_in_flight) {
                (Some(a), _) => (Some(a), "seen"),
                (None, Some(a)) => (Some(a), "in-flight"),
                _ => (None, "none"),
            };
            let (agent_s, human_s) = (t.seconds as i64 * 1000, self.human_wait(t, now));
            let cycle = from.map(|f| (done - f).max(0));
            match cycle {
                Some(_) => with_cycle += 1,
                None => no_start += 1,
            }
            cycles.push(json!({
                "ticket": id, "done_at": iso(done), "start_basis": basis,
                "cycle_s": cycle.map(|c| c / 1000),
                "agent_s": agent_s / 1000,
                "human_s": human_s / 1000,
                "other_s": cycle.map(|c| ((c - agent_s - human_s).max(0)) / 1000),
            }));
        }
        let mut sorted: Vec<i64> = cycles
            .iter()
            .filter_map(|c| c["cycle_s"].as_i64())
            .collect();
        sorted.sort_unstable();
        let median = sorted.get(sorted.len() / 2).copied();
        let from_inflight = cycles
            .iter()
            .filter(|c| c["start_basis"] == "in-flight")
            .count();

        // Tokens and turns.
        let mut per_day = Vec::new();
        let mut gaps = [0u64; 3];
        let mut tot = [0u64; 6];
        for d in &days {
            let x = day(d);
            let (mut bt, mut bk, mut unknown) = (0u64, 0u64, 0u64);
            for vm in &x.vms {
                match self.agents.get(vm).and_then(|a| a.budget.as_ref()) {
                    Some(b) => {
                        bt += b.turns.unwrap_or(0);
                        bk += b.tokens.unwrap_or(0);
                    }
                    None => unknown += 1,
                }
            }
            gaps[0] += x.turns_unsplit;
            gaps[1] += x.turns_no_tokens;
            gaps[2] += unknown;
            for (i, n) in [
                x.tokens_in,
                x.tokens_out,
                x.tokens_cache_write,
                x.tokens_cache_read,
                x.turns,
                x.tokens,
            ]
            .into_iter()
            .enumerate()
            {
                tot[i] += n;
            }
            per_day.push(json!({
                "day": d, "turns": x.turns, "tokens": x.tokens, "agent_seconds": x.seconds,
                "tokens_in": x.tokens_in, "tokens_out": x.tokens_out,
                "tokens_cache_write": x.tokens_cache_write,
                "tokens_cache_read": x.tokens_cache_read,
                "budget_turns": bt, "budget_tokens": bk, "agents_without_budget": unknown,
            }));
        }
        let mut per_ticket = Vec::new();
        for (id, t) in &self.tickets {
            let (mut turns, mut tokens) = (0u64, 0u64);
            for (d, (n, k)) in &t.by_day {
                if in_range(d) {
                    turns += n;
                    tokens += k;
                }
            }
            if turns == 0 {
                continue;
            }
            let (mut all_turns, mut all_tokens) = (0u64, 0u64);
            for (n, k) in t.by_day.values() {
                all_turns += n;
                all_tokens += k;
            }
            let budgets: Vec<Option<&Budget>> = t
                .vms
                .iter()
                .map(|vm| self.agents.get(vm).and_then(|a| a.budget.as_ref()))
                .collect();
            let known = !budgets.is_empty() && budgets.iter().all(Option::is_some);
            let sum = |f: fn(&Budget) -> Option<u64>| {
                known.then(|| budgets.iter().flatten().filter_map(|b| f(b)).sum::<u64>())
            };
            per_ticket.push(json!({
                "ticket": id, "turns": turns, "tokens": tokens,
                "turns_total": all_turns, "tokens_total": all_tokens,
                "budget_turns": sum(|b| b.turns), "budget_tokens": sum(|b| b.tokens),
                "state": t.transitions.last().map(|x| x.to.as_str()),
            }));
        }

        // Blocked reasons.
        let mut by_kind: BTreeMap<String, u64> = BTreeMap::new();
        for d in &days {
            for (k, n) in &day(d).blocked {
                *by_kind.entry(k.clone()).or_default() += n;
            }
        }

        let blocks_per_day: Vec<Value> = days
            .iter()
            .map(|d| json!({"day": d, "blocks": day(d).blocked.values().sum::<u64>()}))
            .collect();

        // Each problem with its ticket, newest first. A refused message names its
        // µVM, not a ticket: the ticket is the one that µVM served.
        let mut problems: Vec<&Problem> = self
            .problems
            .iter()
            .filter(|p| p.at >= start && p.at <= now)
            .collect();
        problems.sort_by_key(|p| std::cmp::Reverse(p.at));
        let mut problems: Vec<(i64, Value)> = problems
            .into_iter()
            .map(|p| {
                let ticket = p.ticket.clone().or_else(|| {
                    p.vm.as_ref()
                        .and_then(|vm| self.agents.get(vm))
                        .map(|a| a.ticket.clone())
                        .filter(|t| !t.is_empty())
                });
                (
                    p.at,
                    json!({"kind": p.kind, "reason": p.reason, "ticket": ticket, "day": day_of(p.at)}),
                )
            })
            .collect();
        // Each refusal barre still keeps, with the ticket of its µVM.
        for r in barre["list"].as_array().into_iter().flatten() {
            let Some(at) = s(r, "at").and_then(parse_time) else {
                continue;
            };
            if at < start || at > now {
                continue;
            }
            let ticket = s(r, "vm")
                .and_then(|vm| self.agents.get(vm))
                .map(|a| a.ticket.clone())
                .filter(|t| !t.is_empty());
            let reason = s(r, "reason").unwrap_or_default();
            problems.push((
                at,
                json!({"kind": "barre-refused", "reason": reason, "ticket": ticket, "day": day_of(at)}),
            ));
        }
        problems.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let problems: Vec<Value> = problems.into_iter().map(|(_, v)| v).collect();

        // Failed ready-for-review.
        let failed: Vec<Value> = days
            .iter()
            .map(|d| {
                let x = day(d);
                json!({"day": d, "check": x.check, "nudge": x.nudge, "accepted": x.ready_ok})
            })
            .collect();
        let check_unkinded: u64 = days.iter().map(|d| day(d).check_unkinded).sum();

        // Refusals.
        let mut reasons: BTreeMap<String, u64> = BTreeMap::new();
        let mime_days: Vec<Value> = days
            .iter()
            .map(|d| {
                for (r, n) in &day(d).reasons {
                    *reasons.entry(r.clone()).or_default() += n;
                }
                json!({"day": d, "refused": day(d).refused})
            })
            .collect();
        let mut reasons: Vec<(String, u64)> = reasons.into_iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

        let src = |n: &str| {
            let x = self.source(n);
            json!({"loaded": x.loaded, "available": x.up, "error": x.error})
        };
        let pre84 = self.post84_since.is_none_or(|p| p > start);
        json!({
            "range": range.name(),
            "days": days,
            "from": iso(start),
            "now": iso(now),
            "sources": {"regisseur": src("regisseur"), "mime": src("mime"), "barre": src("barre")},
            // Before this moment the events lack the fields #84 added.
            "post84_since": self.post84_since.map(iso),
            "range_has_pre84_events": pre84,
            "interrupted_turns": self.interrupted,
            "throughput": section(&["regisseur"], json!({"per_day": throughput_days, "total": done_total})),
            "cycle": section(&["regisseur", "mime"], json!({
                "tickets": cycles, "median_cycle_s": median,
                "with_cycle": with_cycle, "without_start": no_start,
                "start_in_flight": from_inflight,
            })),
            "usage": section(&["regisseur"], json!({
                "per_day": per_day, "per_ticket": per_ticket,
                "totals": {"turns": tot[4], "tokens": tot[5], "tokens_in": tot[0], "tokens_out": tot[1],
                    "tokens_cache_write": tot[2], "tokens_cache_read": tot[3]},
                "gaps": {"turns_without_split": gaps[0], "turns_without_tokens": gaps[1],
                    "agent_days_without_budget": gaps[2]},
            })),
            "blocked": section(&["regisseur"], json!({
                "by_kind": by_kind,
                "per_day": blocks_per_day,
            })),
            "problems": section(&["regisseur", "mime"], json!({"list": problems})),
            "failed_ready": section(&["regisseur"], json!({
                "per_day": failed,
                "check_before_kind": check_unkinded,
            })),
            "refusals": {
                "mime": section(&["mime"], json!({
                    "per_day": mime_days,
                    "by_reason": reasons.iter().take(10).map(|(r, n)| json!({"reason": r, "count": n})).collect::<Vec<_>>(),
                    "total": mime_days_total(&mime_days),
                })),
                "barre": barre,
            },
        })
    }

    /// Milliseconds a ticket waited for the human: its questions, to their
    /// answers (to now if open and the ticket goes on; to the end if it ended),
    /// and its time in review.
    fn human_wait(&self, t: &Ticket, now: i64) -> i64 {
        let end = t.last_end.unwrap_or(now);
        let mut total = 0;
        for q in self.questions.values().filter(|q| t.vms.contains(&q.vm)) {
            let to = q.answered.unwrap_or(end).min(end.max(q.at));
            total += (to - q.at).max(0);
        }
        let mut review_from: Option<i64> = None;
        for x in &t.transitions {
            match (review_from, x.to.as_str()) {
                (None, "review") => review_from = Some(x.at),
                (Some(f), "review") => review_from = Some(f),
                (Some(f), _) => {
                    total += (x.at - f).max(0);
                    review_from = None;
                }
                _ => {}
            }
        }
        if let Some(f) = review_from {
            total += (end.max(f) - f).max(0);
        }
        total
    }
}

fn mime_days_total(days: &[Value]) -> u64 {
    days.iter()
        .map(|d| d["refused"].as_u64().unwrap_or(0))
        .sum()
}

// ---- barre ----

/// barre's refused connections: `refused` are its lines with `decision:
/// refuse`, from its record, oldest first.
pub fn barre_section(refused: &[Value], days: &[String], now: i64) -> Value {
    let refused: Vec<&Value> = refused
        .iter()
        .filter(|l| l["decision"] == "refuse")
        .collect();
    let per_day: Vec<Value> = days
        .iter()
        .map(|d| {
            let n = refused
                .iter()
                .filter(|l| {
                    s(l, "at")
                        .and_then(parse_time)
                        .is_some_and(|t| day_of(t) == *d)
                })
                .count();
            json!({"day": d, "refused": n})
        })
        .collect();
    let total: u64 = per_day
        .iter()
        .map(|d| d["refused"].as_u64().unwrap_or(0))
        .sum();
    json!({
        "available": true, "needs": ["barre"], "unavailable": [],
        "list": refusal_list(&refused),
        "now": iso(now), "total": total, "per_day": per_day,
    })
}

/// What barre's line was headed for, as the web app words it: the name (with
/// its port unless a lookup), else the address and what the client asked for.
fn barre_target(l: &Value) -> String {
    let text = |k: &str| match &l[k] {
        Value::String(x) => x.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let name = text("name");
    if !name.is_empty() {
        let port = text("port");
        return if !port.is_empty() && port != "0" && l["event"] != "dns" {
            format!("{name}:{port}")
        } else {
            name
        };
    }
    let asked = Some(text("sni"))
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| text("host"));
    let dest = text("dest");
    if asked.is_empty() || asked == dest {
        dest
    } else if dest.is_empty() {
        format!("({asked})")
    } else {
        format!("{dest} ({asked})")
    }
}

/// Each refusal once, oldest first: a lookup is asked twice (A and AAAA), and
/// lines from one µVM for one name and reason within 2 s are one refusal.
fn refusal_list(refused: &[&Value]) -> Vec<Value> {
    let mut last: BTreeMap<String, i64> = BTreeMap::new();
    let mut out = Vec::new();
    for l in refused {
        let Some(at) = s(l, "at").and_then(parse_time) else {
            continue;
        };
        let reason = s(l, "reason").unwrap_or(if l["event"] == "dns" {
            "name not allowed"
        } else {
            ""
        });
        let target = barre_target(l);
        if l["event"] == "dns" {
            let key = format!(
                "{}\0{}\0{reason}",
                s(l, "vm").unwrap_or(""),
                s(l, "name").unwrap_or("")
            );
            let before = last.insert(key, at);
            if before.is_some_and(|b| (at - b).abs() <= 2000) {
                continue;
            }
        }
        let text = if reason.is_empty() {
            target
        } else {
            format!("{target}: {reason}")
        };
        out.push(json!({"at": s(l, "at"), "vm": s(l, "vm"), "reason": text}));
    }
    out
}

fn barre_down(error: &str) -> Value {
    json!({"available": false, "needs": ["barre"], "unavailable": ["barre"], "error": error})
}

// ---- Keeping it ----

pub struct Metrics {
    state: Mutex<State>,
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics::new()
    }
}

impl Metrics {
    pub fn new() -> Metrics {
        Metrics {
            state: Mutex::new(State::default()),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }

    pub async fn report(&self, _app: &App, range: Range) -> Value {
        let now = now_ms();
        let days: Vec<String> = (0..range.days())
            .map(|i| day_of(range.start(now) + i * DAY_MS))
            .collect();
        self.with(|s| {
            let barre = s.barre_report(&days, now);
            s.report(range, now, barre)
        })
    }
}

/// Builds each instance's aggregates and keeps them current, for its two
/// tools and barre, until the process ends. A tool that's down is retried;
/// its numbers say it is.
pub async fn run(app: Arc<App>) {
    let mut tasks = Vec::new();
    for i in 0..app.instances.len() {
        for tool in ["regisseur", "mime"] {
            tasks.push(tokio::spawn(keep(app.clone(), i, tool, 0)));
        }
        // barre's record, of each host of the pool.
        for host in 0..app.barres.hosts.len() {
            tasks.push(tokio::spawn(keep(app.clone(), i, "barre", host)));
        }
    }
    for t in tasks {
        let _ = t.await;
    }
}

async fn keep(app: Arc<App>, instance: usize, tool: &'static str, host: usize) {
    let inst = &app.instances[instance];
    let (up, page_op) = match tool {
        "mime" => (&inst.mime, "log"),
        "barre" => (&app.barres.hosts[host].upstream, "log"),
        _ => (&inst.regisseur, "events"),
    };
    // Only the home host's barre is the source the report speaks of: another
    // host that can't be reached is said on the Dashboard's line for it, and
    // the numbers go on with what the others gave.
    let reports = host == 0;
    let key = if tool == "regisseur" {
        "events"
    } else {
        "lines"
    };
    // barre's lines are many and only its refusals count: it sends those.
    let only = tool == "barre";
    let fold = |s: &mut State, v: &Value| match tool {
        "mime" => s.fold_mime(v),
        "barre" => s.fold_barre(v),
        _ => s.fold_regisseur(v),
    };
    let set = |f: &dyn Fn(&mut SourceState)| {
        if !reports {
            return;
        }
        inst.metrics.with(|s| {
            f(match tool {
                "mime" => &mut s.mime,
                "barre" => &mut s.barre,
                _ => &mut s.regisseur,
            })
        })
    };
    let mut after = Some(crate::sse::ulid_ago(Duration::from_millis(
        (WINDOW_DAYS * DAY_MS) as u64,
    )));
    let mut wait = app.retry;
    loop {
        // The record in pages, until one is short.
        let error = 'work: {
            loop {
                let mut req = json!({"op": page_op, "limit": PAGE});
                req["after"] = json!(after);
                if only {
                    req["refused"] = json!(true);
                }
                let reply = match up.call(&req).await {
                    Ok(r) => r,
                    Err(e) => break 'work format!("{e:?}"),
                };
                let items = reply[key].as_array().map_or(&[][..], |a| a.as_slice());
                inst.metrics.with(|s| {
                    for i in items {
                        fold(s, i);
                    }
                });
                if let Some(id) = items.last().and_then(|i| s(i, "id")) {
                    after = Some(id.to_string());
                }
                wait = app.retry;
                set(&|x| {
                    x.loaded = true;
                    x.up = true;
                    x.error = None;
                });
                if items.len() < PAGE {
                    break;
                }
            }
            // Then what is appended.
            let mut req = json!({"op": "follow"});
            req["after"] = json!(after);
            if only {
                req["refused"] = json!(true);
            }
            let mut opened = match up.open(&req).await {
                Ok(o) => o,
                Err(e) => break 'work format!("{e:?}"),
            };
            loop {
                match opened.lines.next().await {
                    Ok(Some(line)) if line["ok"] == false => {
                        break 'work s(&line, "error").unwrap_or("failed").to_string();
                    }
                    Ok(Some(line)) => {
                        inst.metrics.with(|s| {
                            fold(s, &line);
                            if s.folded % 512 == 0 {
                                s.prune(now_ms());
                            }
                        });
                        if let Some(id) = s(&line, "id") {
                            after = Some(id.to_string());
                        }
                    }
                    Ok(None) => break 'work format!("{tool} closed the stream"),
                    Err(e) => break 'work format!("{e:?}"),
                }
            }
        };
        set(&|x| {
            x.up = false;
            x.error = Some(error.clone());
        });
        tokio::time::sleep(wait).await;
        if up.is_remote() {
            wait = crate::sse::backoff(wait, app.retry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_time("2026-03-01T00:00:00.5Z"),
            Some(parse_time("2026-03-01T00:00:00Z").unwrap() + 500)
        );
        let t = parse_time("2026-03-01T00:00:00Z").unwrap();
        assert_eq!(day_of(t), "2026-03-01");
        assert_eq!(day_of(t - 1), "2026-02-28");
        assert_eq!(
            parse_time("2026-03-01T02:00:00+02:00"),
            Some(t),
            "offsets are applied"
        );
        assert_eq!(iso(t + 3_661_000), "2026-03-01T01:01:01Z");
        assert_eq!(parse_time("garbage"), None);
        assert_eq!(parse_time("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn the_timeline_holds_parked_and_woken() {
        let mut st = State::default();
        for (i, name) in ["agent.parked", "agent.woken", "agent.wake-failing"]
            .iter()
            .enumerate()
        {
            st.fold_regisseur(&json!({"id": format!("{i}"), "at": format!("2026-12-17T19:0{i}:00Z"), "event": name, "vm": "v", "ticket": "t-a", "reason": "review"}));
        }
        let (events, _) = st.timeline("t-a").unwrap();
        assert_eq!(events.len(), 3, "agent.wake-failing is on the Timeline");
    }

    #[test]
    fn accepted_counts_state_changes() {
        let mut st = State::default();
        let d = "2026-11-29T";
        let ev = [
            json!({"at": format!("{d}19:00:00Z"), "event": "message", "type": "ready-for-review", "ticket": "a"}),
            json!({"at": format!("{d}19:00:01Z"), "event": "ticket.state", "ticket": "a", "from": "in-flight", "to": "review", "by": "regisseur"}),
            json!({"at": format!("{d}19:30:10Z"), "event": "message", "type": "ready-for-review", "ticket": "b"}),
            json!({"at": format!("{d}19:30:11Z"), "event": "not-ready", "ticket": "b", "kind": "check", "reason": "head"}),
            json!({"at": format!("{d}20:15:04Z"), "event": "message", "type": "ready-for-review", "ticket": "c"}),
            json!({"at": format!("{d}20:15:05Z"), "event": "not-ready", "ticket": "c", "reason": "head"}),
            json!({"at": format!("{d}21:00:00Z"), "event": "not-ready", "ticket": "d", "kind": "nudge"}),
            json!({"at": format!("{d}22:00:00Z"), "event": "ticket.state", "ticket": "e", "from": "in-flight", "to": "review", "by": "human"}),
            json!({"at": format!("{d}22:00:01Z"), "event": "ticket.state", "ticket": "a", "from": "review", "to": "in-flight", "by": "regisseur"}),
        ];
        for e in &ev {
            st.fold_regisseur(e);
        }
        let day = st.days.get("2026-11-29").expect("day");
        assert_eq!((day.check, day.nudge, day.ready_ok), (2, 1, 1));
    }
}
