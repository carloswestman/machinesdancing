//! Parking: the policy (which agents are parked, in which states, after how
//! long idle) and the choices it makes, as decisions without effects
//! (docs/design/parking.md). The handshakes that act on them are in
//! `serve.rs` and `runner.rs`.

use serde::{Deserialize, Deserializer};

use crate::state::{Agent, Status};
use crate::ticket::State;

/// An agent woken less than this long ago isn't parked early: no thrashing.
pub const NO_EARLY_SECONDS: u64 = 10 * 60;
/// Where the VMs' disks are.
pub const VM_DIR: &str = "/var/lib/vms";
/// Below this much free space on the VMs' disk, nothing is parked.
pub const MIN_FREE_BYTES: u64 = 10 << 30;
/// What `parked_reason` says when an agent was parked to make room.
pub const MAKING_ROOM: &str = "making-room";
/// What it says when the host restarted under an active agent.
pub const HOST_RESTART: &str = "host-restart";

/// A role's parking policy: how long idle, per real state. A key left out
/// isn't parked. No table at all, nothing is.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Parking {
    /// The ticket is in flight, and the agent is between turns.
    #[serde(default, deserialize_with = "duration")]
    pub in_flight: Option<u64>,
    /// The ticket is in review, and the agent is between turns.
    #[serde(default, deserialize_with = "duration")]
    pub review: Option<u64>,
    /// The agent's `waiting_for_answer` is set.
    #[serde(default, deserialize_with = "duration")]
    pub question: Option<u64>,
}

/// `30s`, `10m` or `1h`, in seconds.
pub fn parse_duration(s: &str) -> Result<u64, String> {
    let bad = || format!("{s:?} isn't a duration: write 30s, 10m or 1h");
    let (n, unit) = s.split_at(s.len().saturating_sub(1));
    let n: u64 = n.parse().map_err(|_| bad())?;
    let mult = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return Err(bad()),
    };
    if n == 0 {
        return Err(format!("{s:?}: a duration of nothing would park at once"));
    }
    n.checked_mul(mult).ok_or_else(bad)
}

fn duration<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    let s = String::deserialize(d)?;
    parse_duration(&s)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

impl Parking {
    /// Whether it parks anything.
    pub fn any(&self) -> bool {
        self.in_flight.is_some() || self.review.is_some() || self.question.is_some()
    }

    /// The key that parks `a` now, if one does: the agent is active and
    /// between turns, in the state the key names, and has been since `after`
    /// seconds before `now` (both in epoch seconds), counted from when its
    /// last turn ended.
    pub fn due(&self, ticket: State, a: &Agent, now: u64) -> Option<&'static str> {
        if a.status != Status::Active || a.in_turn || a.ready_counts() {
            return None;
        }
        let idle = now.saturating_sub(a.idle_since?);
        let keys = [
            ("question", self.question, a.asked.is_some()),
            ("review", self.review, ticket == State::Review),
            ("in-flight", self.in_flight, ticket == State::InFlight),
        ];
        keys.into_iter()
            .find(|(_, after, here)| *here && after.is_some_and(|s| idle >= s))
            .map(|(k, ..)| k)
    }
}

/// An agent that may be parked early, to make room: what the chooser sees.
pub struct Candidate<'a> {
    pub agent: &'a Agent,
    /// Its role has a parking policy.
    pub has_policy: bool,
}

/// Who to park to make room for a wake: the agent idle longest that is
/// between turns and whose role has a policy, and wasn't woken in the last
/// ten minutes. Never one in a turn.
pub fn to_make_room<'a>(candidates: &[Candidate<'a>], now: u64) -> Option<&'a Agent> {
    candidates
        .iter()
        .filter(|c| c.has_policy)
        .map(|c| c.agent)
        .filter(|a| a.status == Status::Active && !a.in_turn && !a.ready_counts())
        .filter(|a| {
            a.woken_at
                .is_none_or(|w| now.saturating_sub(w) >= NO_EARLY_SECONDS)
        })
        .filter_map(|a| a.idle_since.map(|i| (i, a)))
        .min_by_key(|(i, a)| (*i, a.vm.clone()))
        .map(|(_, a)| a)
}

/// When the host booted, in epoch seconds (`btime` in `/proc/stat`); 0 if
/// that can't be read.
pub fn boot_time() -> u64 {
    std::fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())
        })
        .unwrap_or(0)
}

/// Free bytes on the filesystem holding `path`.
pub fn free_bytes(path: &std::path::Path) -> Result<u64, String> {
    let s = rustix::fs::statvfs(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(s.f_bavail.saturating_mul(s.f_frsize))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn agent() -> Agent {
        serde_json::from_value(serde_json::json!({
            "vm": "aaaa0001", "ticket": "t", "role": "worker", "repo": "o/r",
            "branch": "ticket/t", "workspace": "/w", "harness": "claude-code",
            "status": "active", "started": "",
        }))
        .unwrap()
    }

    #[test]
    fn only_a_ready_that_counts_holds_an_agent() {
        let p: Parking = toml::from_str("review = \"10m\"").unwrap();
        let mut a = agent();
        a.idle_since = Some(0);
        a.ready = Some(crate::state::Ready {
            id: "01A".into(),
            pull_request: "u".into(),
            head: "h".into(),
        });
        // Unchecked and newer than any review: it's to be checked first.
        assert_eq!(p.due(State::Review, &a, 700), None);
        // Overtaken by a review, or checked: it holds nothing.
        a.review_sent = Some("01B".into());
        assert_eq!(p.due(State::Review, &a, 700), Some("review"));
        assert!(
            to_make_room(
                &[Candidate {
                    agent: &a,
                    has_policy: true
                }],
                10_000
            )
            .is_some()
        );
        a.review_sent = None;
        a.checked = Some("01A".into());
        assert_eq!(p.due(State::Review, &a, 700), Some("review"));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("30s"), Ok(30));
        assert_eq!(parse_duration("10m"), Ok(600));
        assert_eq!(parse_duration("1h"), Ok(3600));
        for bad in ["", "10", "m", "10x", "-5m", "0m", "1.5h", "10 m"] {
            assert!(parse_duration(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_policy_names_only_real_states() {
        let p: Parking = toml::from_str("review = \"10m\"\nquestion = \"30s\"").unwrap();
        assert_eq!(
            (p.review, p.question, p.in_flight),
            (Some(600), Some(30), None)
        );
        let e = toml::from_str::<Parking>("idle = \"10m\"")
            .unwrap_err()
            .to_string();
        assert!(e.contains("unknown field `idle`"), "{e}");
        let e = toml::from_str::<Parking>("review = \"soon\"")
            .unwrap_err()
            .to_string();
        assert!(e.contains("isn't a duration"), "{e}");
    }

    #[test]
    fn parks_after_the_duration_and_not_before_and_only_named_keys() {
        let p = Parking {
            review: Some(600),
            ..Default::default()
        };
        let mut a = agent();
        // No turn has ended: never idle.
        assert_eq!(p.due(State::Review, &a, 10_000), None);
        a.idle_since = Some(1000);
        assert_eq!(p.due(State::Review, &a, 1599), None);
        assert_eq!(p.due(State::Review, &a, 1600), Some("review"));
        // A state the policy doesn't name.
        assert_eq!(p.due(State::InFlight, &a, 9999), None);
        // In a turn, or not active.
        a.in_turn = true;
        assert_eq!(p.due(State::Review, &a, 9999), None);
        a.in_turn = false;
        a.status = Status::Parked;
        assert_eq!(p.due(State::Review, &a, 9999), None);
        // A question counts whatever the ticket's state.
        a.status = Status::Active;
        a.asked = Some("01Q".into());
        let q = Parking {
            question: Some(30),
            ..Default::default()
        };
        assert_eq!(q.due(State::InFlight, &a, 1030), Some("question"));
        assert!(!Parking::default().any());
    }

    #[test]
    fn making_room_picks_the_longest_idle_eligible_agent() {
        let now = 100_000;
        let mut a = agent();
        a.vm = "aaaa0001".into();
        a.idle_since = Some(now - 500);
        let mut b = agent();
        b.vm = "aaaa0002".into();
        b.idle_since = Some(now - 900);
        let mut busy = agent();
        busy.vm = "aaaa0003".into();
        busy.idle_since = Some(now - 5000);
        busy.in_turn = true;
        let mut fresh = agent();
        fresh.vm = "aaaa0004".into();
        fresh.idle_since = Some(now - 4000);
        fresh.woken_at = Some(now - 60);
        let mut nopolicy = agent();
        nopolicy.vm = "aaaa0005".into();
        nopolicy.idle_since = Some(now - 9000);
        let all = |has: bool| {
            [&a, &b, &busy, &fresh]
                .into_iter()
                .map(|x| Candidate {
                    agent: x,
                    has_policy: has,
                })
                .chain([Candidate {
                    agent: &nopolicy,
                    has_policy: false,
                }])
                .collect::<Vec<_>>()
        };
        assert_eq!(to_make_room(&all(true), now).unwrap().vm, "aaaa0002");
        assert!(to_make_room(&all(false), now).is_none());
        // Woken ten minutes ago: eligible again.
        fresh.woken_at = Some(now - 600);
        let cands = [Candidate {
            agent: &fresh,
            has_policy: true,
        }];
        assert!(to_make_room(&cands, now).is_some());
    }
}
