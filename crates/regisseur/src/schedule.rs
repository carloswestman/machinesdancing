//! Schedules (docs/design/schedules.md): a ticket template on a timer. This
//! is the calendar part, with no effects: what a cron and a zone say about
//! times, and what a run's ticket says. Regisseur's pass (`serve.rs`) does
//! the rest.
//!
//! Cron is `croner`'s and zones are `chrono-tz`'s: neither is written here.
//! Times are epoch seconds, in UTC; the zone matters only to the cron and to
//! how a run's id and date are written.

use chrono::{DateTime, TimeZone, Utc};
use chrono_tz::Tz;
use croner::Cron;
use croner::parser::{CronParser, Seconds, Year};
use serde_json::Value;

use crate::ticket;

/// The states a run may be written in.
pub const STATES: &[&str] = &["queued", "draft"];

/// The most ids a schedule's name leaves room for: `<name>-yyyymmdd-hhmm`
/// is a ticket id, at most 64 characters.
const MAX_NAME: usize = 64 - "-yyyymmdd-hhmm".len();

/// The most missed times one pass goes back over, so a cron of every minute
/// after a long downtime doesn't walk a year of minutes.
pub const MAX_MISSED: usize = 1000;

/// One schedule: the file `schedules/<name>.md` in the work repo. Its front
/// matter is the timing and the template's fields; its body is the template's
/// text.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    /// The file's name: the ids' prefix.
    pub name: String,
    /// The template's title; `{date}` becomes the run's date.
    pub title: String,
    pub repo: Option<String>,
    pub role: Option<String>,
    /// The template's text; `{date}` too.
    pub text: String,
    /// Five fields: minute hour day month weekday.
    pub cron: String,
    /// An IANA zone.
    pub tz: String,
    /// `queued` or `draft`.
    pub state: String,
    /// A role that delivers messages: its running lead follows each run.
    pub followed_by: Option<String>,
    /// Makes no runs, and records no skips.
    pub paused: bool,
}

/// The front matter's fields a schedule may have.
const FIELDS: &[&str] = &[
    "title",
    "role",
    "repo",
    "cron",
    "tz",
    "state",
    "followed_by",
    "paused",
];

impl Schedule {
    /// Reads `schedules/<name>.md`: the error says what's wrong, for the human.
    /// Everything that needs no more than the file is checked here; the
    /// instance's roles and repos are `Instance::check_schedule`'s.
    pub fn parse(name: &str, raw: &str) -> Result<Schedule, String> {
        let (fields, text) = ticket::front(raw)?;
        let map = fields.as_object().cloned().unwrap_or_default();
        if let Some(k) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!(
                "{k}: not a field of a schedule ({})",
                FIELDS.join(", ")
            ));
        }
        let text = text.trim().to_string();
        Self::from_fields(name, &fields, text)
    }

    /// From a file's fields, or a `write-schedule` request's.
    pub fn from_fields(name: &str, fields: &Value, text: String) -> Result<Schedule, String> {
        // What an author writes of a ticket, checked as the human's write is.
        let mut authored = serde_json::Map::new();
        for k in ["title", "repo", "role"] {
            if !fields[k].is_null() {
                authored.insert(k.into(), fields[k].clone());
            }
        }
        authored.insert("id".into(), Value::from(name));
        authored.insert("text".into(), Value::from(text.as_str()));
        ticket::check_authored(&Value::Object(authored))?;
        let string = |k: &str| -> Result<Option<String>, String> {
            match &fields[k] {
                Value::Null => Ok(None),
                Value::String(s) => Ok(Some(s.clone())),
                _ => Err(format!("{k}: it must be text")),
            }
        };
        let paused = match &fields["paused"] {
            Value::Null => false,
            Value::Bool(b) => *b,
            _ => return Err("paused: it must be true or false".into()),
        };
        let title = string("title")?.unwrap_or_default();
        if title.trim().is_empty() {
            return Err("title: it is empty".into());
        }
        let s = Schedule {
            name: name.to_string(),
            title,
            repo: string("repo")?,
            role: string("role")?,
            text,
            cron: string("cron")?.ok_or("cron: it is required")?,
            tz: string("tz")?.unwrap_or_else(utc),
            state: string("state")?.ok_or("state: it is required: queued or draft")?,
            followed_by: string("followed_by")?.filter(|f| !f.is_empty()),
            paused,
        };
        match problems(&s).into_iter().next() {
            Some(e) => Err(e),
            None => Ok(s),
        }
    }

    /// The file, as written by regisseur.
    pub fn render(&self) -> String {
        let mut out = format!("---\ntitle: {}\n", ticket::yaml_str(&self.title));
        if let Some(r) = &self.role {
            out.push_str(&format!("role: {}\n", ticket::yaml_str(r)));
        }
        if let Some(r) = &self.repo {
            out.push_str(&format!("repo: {}\n", ticket::yaml_str(r)));
        }
        out.push_str(&format!(
            "cron: {}\ntz: {}\nstate: {}\n",
            ticket::yaml_str(&self.cron),
            ticket::yaml_str(&self.tz),
            self.state
        ));
        if let Some(f) = &self.followed_by {
            out.push_str(&format!("followed_by: {}\n", ticket::yaml_str(f)));
        }
        out.push_str(&format!("paused: {}\n---\n", self.paused));
        if !self.text.trim().is_empty() {
            out.push_str(&format!("\n{}\n", self.text.trim()));
        }
        out
    }

    /// What the timing is: a change of it starts the schedule from now.
    pub fn timing_key(&self) -> String {
        format!("{} | {}", self.cron, self.tz)
    }

    /// The run's title and text, with `{date}` filled in.
    pub fn fill(&self, date: &str) -> (String, String) {
        (
            self.title.replace("{date}", date),
            self.text.replace("{date}", date),
        )
    }
}

fn utc() -> String {
    "UTC".into()
}

/// A schedule's cron and zone, parsed.
pub struct Timing {
    cron: Cron,
    tz: Tz,
}

impl Timing {
    /// Five fields, no seconds or year or nicknames, and a zone that exists.
    pub fn parse(cron: &str, tz: &str) -> Result<Timing, String> {
        let tz: Tz = tz
            .parse()
            .map_err(|_| format!("tz {tz:?} is not an IANA time zone (like Europe/Paris)"))?;
        if cron.split_whitespace().count() != 5 {
            return Err(format!(
                "cron {cron:?} must have five fields: minute hour day month weekday"
            ));
        }
        let cron = CronParser::builder()
            .seconds(Seconds::Disallowed)
            .year(Year::Disallowed)
            .build()
            .parse(cron)
            .map_err(|e| format!("cron {cron:?}: {e}"))?;
        Ok(Timing { cron, tz })
    }

    fn at(&self, t: i64) -> Option<DateTime<Tz>> {
        self.tz.timestamp_opt(t, 0).single()
    }

    /// The latest scheduled time at or before `t`.
    pub fn latest(&self, t: i64) -> Option<i64> {
        let at = self.at(t)?;
        self.cron
            .find_previous_occurrence(&at, true)
            .ok()
            .map(|d| d.timestamp())
    }

    /// The scheduled time before `t`, not at it.
    pub fn before(&self, t: i64) -> Option<i64> {
        let at = self.at(t)?;
        self.cron
            .find_previous_occurrence(&at, false)
            .ok()
            .map(|d| d.timestamp())
    }

    /// The first scheduled time after `t`.
    pub fn after(&self, t: i64) -> Option<i64> {
        let at = self.at(t)?;
        self.cron
            .find_next_occurrence(&at, false)
            .ok()
            .map(|d| d.timestamp())
    }

    /// The scheduled times after `since` and before `until`, newest first,
    /// and whether there were more than `MAX_MISSED`.
    pub fn between(&self, since: i64, until: i64) -> (Vec<i64>, bool) {
        let mut out = vec![];
        let mut at = until;
        while let Some(t) = self.before(at) {
            if t <= since {
                break;
            }
            if out.len() == MAX_MISSED {
                return (out, true);
            }
            out.push(t);
            at = t;
        }
        (out, false)
    }

    /// The run at `t`: its id, and its date (`2027-01-04`), in the schedule's zone.
    pub fn stamp(&self, name: &str, t: i64) -> Option<(String, String)> {
        let at = self.at(t)?;
        Some((
            format!("{name}-{}", at.format("%Y%m%d-%H%M")),
            at.format("%Y-%m-%d").to_string(),
        ))
    }
}

/// `t` as RFC 3339 in UTC, for events.
pub fn rfc3339(t: i64) -> String {
    Utc.timestamp_opt(t, 0).single().map_or_else(
        || t.to_string(),
        |d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    )
}

/// What is wrong with a schedule's own fields, all of it, none needing the
/// rest of the instance.
pub fn problems(s: &Schedule) -> Vec<String> {
    let mut out = vec![];
    if !crate::is_name(&s.name) || s.name.len() > MAX_NAME {
        out.push(format!(
            "schedule name {:?} must be lowercase letters, digits and dashes, at most {MAX_NAME} of them: it starts its tickets' ids",
            s.name
        ));
    }
    let who = format!("schedule {}", s.name);
    if let Err(e) = Timing::parse(&s.cron, &s.tz) {
        out.push(format!("{who}: {e}"));
    }
    if !STATES.contains(&s.state.as_str()) {
        out.push(format!(
            "{who}: state {:?} must be {}",
            s.state,
            STATES.join(" or ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> i64 {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp()
    }

    #[test]
    fn five_fields_and_a_zone_that_exists() {
        assert!(Timing::parse("0 7 * * 1-5", "UTC").is_ok());
        assert!(Timing::parse("0 7 * * 1-5", "Europe/Paris").is_ok());
        for bad in [
            "",
            "0 7 * *",
            "0 0 7 * * *",
            "@daily",
            "61 7 * * *",
            "x 7 * * *",
        ] {
            assert!(Timing::parse(bad, "UTC").is_err(), "{bad}");
        }
        assert!(Timing::parse("0 7 * * *", "Mars/Olympus").is_err());
    }

    #[test]
    fn times_and_ids_are_in_the_schedules_zone() {
        let t = Timing::parse("0 7 * * 1-5", "Europe/Paris").unwrap();
        // 07:00 in Paris in January is 06:00Z.
        let now = ts("2027-01-04T12:00:00Z");
        let due = t.latest(now).unwrap();
        assert_eq!(rfc3339(due), "2027-01-04T06:00:00Z");
        let (id, date) = t.stamp("qc", due).unwrap();
        assert_eq!(
            (id.as_str(), date.as_str()),
            ("qc-20270104-0700", "2027-01-04")
        );
        // At the time itself counts; before it doesn't.
        assert_eq!(t.latest(due), Some(due));
        assert_eq!(rfc3339(t.latest(due - 1).unwrap()), "2027-01-01T06:00:00Z");
        assert_eq!(rfc3339(t.after(due).unwrap()), "2027-01-05T06:00:00Z");
    }

    #[test]
    fn the_times_between_are_newest_first() {
        let t = Timing::parse("0 7 * * *", "UTC").unwrap();
        let (got, more) = t.between(ts("2027-01-01T07:00:00Z"), ts("2027-01-05T07:00:00Z"));
        let got: Vec<String> = got.into_iter().map(rfc3339).collect();
        assert_eq!(
            got,
            [
                "2027-01-04T07:00:00Z",
                "2027-01-03T07:00:00Z",
                "2027-01-02T07:00:00Z"
            ]
        );
        assert!(!more);
        let every = Timing::parse("* * * * *", "UTC").unwrap();
        let (got, more) = every.between(0, ts("2027-01-05T07:00:00Z"));
        assert_eq!(got.len(), MAX_MISSED);
        assert!(more);
    }

    #[test]
    fn a_schedule_file_is_read_checked_and_written_back() {
        let raw = "---\ntitle: \"Check {date}\"\nrole: worker\ncron: \"0 7 * * 1-5\"\nstate: queued\nfollowed_by: lead\n---\n\nLook at {date}.\n";
        let s = Schedule::parse("qc", raw).unwrap();
        assert_eq!((s.tz.as_str(), s.paused), ("UTC", false));
        assert_eq!(s.followed_by.as_deref(), Some("lead"));
        assert_eq!(
            s.fill("2027-01-04"),
            ("Check 2027-01-04".into(), "Look at 2027-01-04.".into())
        );
        assert_eq!(Schedule::parse("qc", &s.render()).unwrap(), s);
        for bad in [
            "no front matter",
            "---\ncron: \"0 7 * * *\"\nstate: queued\n---\n",
            "---\ntitle: x\nstate: queued\n---\n",
            "---\ntitle: x\ncron: \"0 7 * * *\"\n---\n",
            "---\ntitle: x\ncron: \"0 7 * * *\"\nstate: done\n---\n",
            "---\ntitle: x\ncron: \"0 7 * *\"\nstate: queued\n---\n",
            "---\ntitle: x\ncron: \"0 7 * * *\"\nstate: queued\ntz: Mars/Olympus\n---\n",
            "---\ntitle: x\ncron: \"0 7 * * *\"\nstate: queued\npaused: maybe\n---\n",
            "---\ntitle: x\ncron: \"0 7 * * *\"\nstate: queued\nrepo: nope\n---\n",
            "---\ntitle: x\ncron: \"0 7 * * *\"\nstate: queued\nwhat: 1\n---\n",
        ] {
            assert!(Schedule::parse("qc", bad).is_err(), "{bad}");
        }
        assert!(Schedule::parse("Bad_Name", raw).is_err());
    }
}
