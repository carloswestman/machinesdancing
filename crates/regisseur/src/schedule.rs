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
use serde::Deserialize;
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

/// One `[[schedules]]` of `instance.toml`, as written.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub name: String,
    /// A ticket file in the instance repo.
    pub template: String,
    /// Five fields: minute hour day month weekday.
    pub cron: String,
    /// An IANA zone.
    #[serde(default = "utc")]
    pub tz: String,
    /// `queued` or `draft`: required.
    pub state: String,
    /// A role that delivers messages: its running lead follows each run.
    #[serde(default)]
    pub followed_by: Option<String>,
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

/// What a template says: a ticket without an id or a state.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub title: String,
    pub repo: Option<String>,
    pub role: Option<String>,
    pub text: String,
}

impl Template {
    /// Reads a template file's text: front matter of `title`, and optionally
    /// `repo` and `role`, then the text.
    pub fn parse(raw: &str) -> Result<Template, String> {
        let (fields, text) = ticket::front(raw)?;
        // What an author writes, checked as the human's write is.
        let mut authored = fields.clone();
        authored["id"] = Value::from("template");
        authored["text"] = Value::from(text.trim());
        ticket::check_authored(&authored)?;
        let get = |k: &str| fields[k].as_str().map(String::from);
        let title = get("title").unwrap_or_default();
        if title.trim().is_empty() {
            return Err("title: it is empty".into());
        }
        Ok(Template {
            title,
            repo: get("repo"),
            role: get("role"),
            text: text.trim().to_string(),
        })
    }

    /// The run's title and text, with `{date}` filled in.
    pub fn fill(&self, date: &str) -> (String, String) {
        (
            self.title.replace("{date}", date),
            self.text.replace("{date}", date),
        )
    }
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
    if !crate::instructions::relative(&s.template) {
        out.push(format!(
            "{who}: template {} must be a path inside the instance repo",
            s.template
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
    fn a_template_has_a_title_and_fills_the_date() {
        let t =
            Template::parse("---\ntitle: \"Check {date}\"\nrole: worker\n---\n\nLook at {date}.\n")
                .unwrap();
        assert_eq!(t.role.as_deref(), Some("worker"));
        assert_eq!(
            t.fill("2027-01-04"),
            ("Check 2027-01-04".into(), "Look at 2027-01-04.".into())
        );
        for bad in [
            "no front matter",
            "---\nrole: worker\n---\n",
            "---\ntitle: x\nstate: queued\n---\n",
            "---\ntitle: x\nrepo: nope\n---\n",
        ] {
            assert!(Template::parse(bad).is_err(), "{bad}");
        }
    }
}
