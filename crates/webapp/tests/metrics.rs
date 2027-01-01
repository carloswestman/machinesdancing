//! The aggregates, from a fixture of events and record lines shaped like the
//! real ones: tickets from before regisseur's #84 (no `ticket.seen`, no budget,
//! no `kind`, no token split) and from after it, a range, and a tool that's down.

use serde_json::{Value, json};
use webapp::metrics::{Range, State, parse_time};

const NOW: &str = "2026-11-29T12:00:00Z";

fn now() -> i64 {
    parse_time(NOW).unwrap()
}

fn ev(n: u32, at: &str, mut e: Value) -> Value {
    e["id"] = json!(format!("{n:026}"));
    e["at"] = json!(at);
    e["v"] = json!(1);
    e
}

/// A ticket from before #84, on the 24th: no `ticket.seen`, no budget, no `by`,
/// no `kind`, one total for tokens.
fn pre84() -> Vec<Value> {
    let t = "old-ticket";
    vec![
        ev(
            1,
            "2026-11-24T08:00:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "queued", "to": "in-flight", "why": "spawned"}),
        ),
        ev(
            2,
            "2026-11-24T08:00:01Z",
            json!({"event": "agent.spawned", "vm": "vm-old", "ticket": t, "role": "worker", "repo": "r"}),
        ),
        ev(
            3,
            "2026-11-24T08:01:00Z",
            json!({"event": "turn.started", "vm": "vm-old", "ticket": t, "turn": 1}),
        ),
        ev(
            4,
            "2026-11-24T08:11:00Z",
            json!({"event": "turn.ended", "vm": "vm-old", "ticket": t, "role": "worker", "turn": 1, "seconds": 600, "failed": false, "tokens": 100, "usage": {"input_tokens": 60}, "asked": null, "ready": false}),
        ),
        // A turn cut short by a restart: started, never ended, then the next one starts.
        ev(
            5,
            "2026-11-24T08:12:00Z",
            json!({"event": "turn.started", "vm": "vm-old", "ticket": t, "turn": 2}),
        ),
        ev(
            6,
            "2026-11-24T08:20:00Z",
            json!({"event": "turn.started", "vm": "vm-old", "ticket": t, "turn": 2}),
        ),
        ev(
            7,
            "2026-11-24T08:25:00Z",
            json!({"event": "turn.ended", "vm": "vm-old", "ticket": t, "role": "worker", "turn": 2, "seconds": 300, "failed": true, "tokens": null, "usage": null, "asked": null, "ready": false}),
        ),
        ev(
            8,
            "2026-11-24T08:26:00Z",
            json!({"event": "not-ready", "ticket": t, "vm": "vm-old", "reason": "no pull request"}),
        ),
        ev(
            9,
            "2026-11-24T08:30:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "in-flight", "to": "blocked", "why": "budget"}),
        ),
        ev(
            10,
            "2026-11-24T09:00:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "blocked", "to": "done", "by": "human"}),
        ),
    ]
}

/// A ticket from after #84, on the 27th.
fn post84() -> Vec<Value> {
    let t = "new-ticket";
    vec![
        ev(
            20,
            "2026-11-27T08:00:00Z",
            json!({"event": "ticket.seen", "ticket": t, "state": "queued"}),
        ),
        ev(
            21,
            "2026-11-27T08:10:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "queued", "to": "in-flight", "why": "spawned", "by": "regisseur"}),
        ),
        ev(
            22,
            "2026-11-27T08:10:01Z",
            json!({"event": "agent.spawned", "vm": "vm-new", "ticket": t, "role": "worker", "repo": "r", "budget": {"turns": 30, "tokens": 1000, "turn_minutes": 20}}),
        ),
        ev(
            23,
            "2026-11-27T08:11:00Z",
            json!({"event": "turn.started", "vm": "vm-new", "ticket": t, "turn": 1}),
        ),
        ev(
            24,
            "2026-11-27T08:41:00Z",
            json!({"event": "turn.ended", "vm": "vm-new", "ticket": t, "role": "worker", "turn": 1, "seconds": 1800, "failed": false, "tokens": 400, "tokens_in": 100, "tokens_out": 50, "tokens_cache_write": 50, "tokens_cache_read": 200, "usage": {}, "asked": "Q1", "ready": false}),
        ),
        ev(
            25,
            "2026-11-27T10:05:00Z",
            json!({"event": "turn.started", "vm": "vm-new", "ticket": t, "turn": 2}),
        ),
        ev(
            26,
            "2026-11-27T10:15:00Z",
            json!({"event": "turn.ended", "vm": "vm-new", "ticket": t, "role": "worker", "turn": 2, "seconds": 600, "failed": false, "tokens": 300, "tokens_in": 100, "tokens_out": 100, "tokens_cache_write": 0, "tokens_cache_read": 100, "usage": {}, "asked": null, "ready": false}),
        ),
        ev(
            27,
            "2026-11-27T10:16:00Z",
            json!({"event": "not-ready", "ticket": t, "vm": "vm-new", "reason": "nudge", "kind": "nudge"}),
        ),
        ev(
            28,
            "2026-11-27T10:20:00Z",
            json!({"event": "not-ready", "ticket": t, "vm": "vm-new", "reason": "tests fail", "kind": "check"}),
        ),
        ev(
            29,
            "2026-11-27T10:30:00Z",
            json!({"event": "message", "type": "ready-for-review", "from": "worker:vm-new", "message": "M9", "vm": "vm-new", "ticket": t}),
        ),
        ev(
            30,
            "2026-11-27T10:31:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "in-flight", "to": "review", "why": "ready-for-review", "by": "regisseur"}),
        ),
        ev(
            31,
            "2026-11-27T11:31:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "review", "to": "in-flight", "why": "changes requested", "by": "regisseur"}),
        ),
        ev(
            32,
            "2026-11-27T11:40:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "in-flight", "to": "blocked", "why": "budget", "by": "regisseur", "kind": "budget-tokens"}),
        ),
        ev(
            33,
            "2026-11-27T12:00:00Z",
            json!({"event": "ticket.state", "ticket": t, "from": "blocked", "to": "done", "why": "merged", "by": "regisseur"}),
        ),
    ]
}

fn mime() -> Vec<Value> {
    let m = |n: u32, at: &str, mut l: Value| {
        l["id"] = json!(format!("{n:026}"));
        l["at"] = json!(at);
        l
    };
    vec![
        m(
            1,
            "2026-11-27T08:41:00Z",
            json!({"from": "worker:vm-new", "to": "human", "type": "question", "refs": [], "outcome": "accepted", "body": {"text": "which?"}}),
        ),
        // An hour waiting, answered by naming the question.
        m(
            2,
            "2026-11-27T09:41:00Z",
            json!({"from": "human", "to": "worker:vm-new", "type": "answer", "refs": ["00000000000000000000000001"], "outcome": "accepted", "via": "viewer", "body": {"text": "this"}}),
        ),
        m(
            3,
            "2026-11-27T09:50:00Z",
            json!({"from": "worker:vm-new", "to": "ghost", "type": "progress", "refs": [], "outcome": "refused", "reason": "no such recipient", "body": {}}),
        ),
        m(
            4,
            "2026-11-28T09:50:00Z",
            json!({"from": "worker:vm-new", "to": "ghost", "type": "progress", "refs": [], "outcome": "refused", "reason": "no such recipient", "body": {}}),
        ),
        m(
            5,
            "2026-11-29T09:50:00Z",
            json!({"from": "x", "to": "system", "type": "oops", "refs": [], "outcome": "refused", "reason": "unknown type", "body": {}}),
        ),
    ]
}

fn loaded() -> State {
    let mut s = State::default();
    for e in pre84().iter().chain(post84().iter()) {
        s.fold_regisseur(e);
    }
    for l in mime() {
        s.fold_mime(&l);
    }
    s.regisseur.loaded = true;
    s.mime.loaded = true;
    s
}

fn barre() -> Value {
    json!({"available": true, "needs": ["barre"], "unavailable": [], "total": 0, "per_day": []})
}

fn report(s: &State, r: Range) -> Value {
    s.report(r, now(), barre())
}

fn day<'a>(list: &'a Value, d: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|x| x["day"] == d)
        .unwrap()
}

#[test]
fn throughput_is_tickets_done_by_the_day_of_their_last_done() {
    let r = report(&loaded(), Range::Week);
    let t = &r["throughput"];
    assert_eq!(day(&t["per_day"], "2026-11-24")["done"], 1);
    assert_eq!(day(&t["per_day"], "2026-11-27")["done"], 1);
    assert_eq!(day(&t["per_day"], "2026-11-28")["done"], 0);
    assert_eq!(t["total"], 2);
}

#[test]
fn a_reopened_ticket_counts_once_at_its_last_done() {
    let mut s = loaded();
    s.fold_regisseur(&ev(40, "2026-11-28T08:00:00Z", json!({"event": "ticket.state", "ticket": "new-ticket", "from": "done", "to": "queued", "why": "reopened", "by": "human"})));
    s.fold_regisseur(&ev(41, "2026-11-29T08:00:00Z", json!({"event": "ticket.state", "ticket": "new-ticket", "from": "in-flight", "to": "done", "why": "merged", "by": "regisseur"})));
    let r = report(&s, Range::Week);
    assert_eq!(day(&r["throughput"]["per_day"], "2026-11-27")["done"], 0);
    assert_eq!(day(&r["throughput"]["per_day"], "2026-11-29")["done"], 1);
    assert_eq!(r["throughput"]["total"], 2);
}

#[test]
fn the_range_is_the_last_n_utc_days_today_included() {
    let s = loaded();
    let one = report(&s, Range::Day);
    assert_eq!(one["days"], json!(["2026-11-29"]));
    assert_eq!(one["throughput"]["total"], 0);
    let week = report(&s, Range::Week);
    assert_eq!(week["days"].as_array().unwrap().len(), 7);
    assert_eq!(week["days"][0], "2026-11-23");
    // The 24th is inside 7 days and out of 5 (Range has no 5d: look at 1d and 30d).
    let month = report(&s, Range::Month);
    assert_eq!(month["days"].as_array().unwrap().len(), 30);
    assert_eq!(month["throughput"]["total"], 2);
    assert_eq!(week["range"], "7d");
}

#[test]
fn cycle_time_is_split_into_agent_time_and_waiting_for_the_human() {
    let r = report(&loaded(), Range::Week);
    let c = &r["cycle"];
    let new = c["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "new-ticket")
        .unwrap();
    // From `ticket.seen` at 08:00 to done at 12:00.
    assert_eq!(new["start_basis"], "seen");
    assert_eq!(new["cycle_s"], 4 * 3600);
    assert_eq!(new["agent_s"], 2400);
    // The question: 08:41 to 09:41. Review: 10:31 to 11:31.
    assert_eq!(new["human_s"], 7200);
    assert_eq!(new["other_s"], 4 * 3600 - 2400 - 7200);
}

#[test]
fn a_ticket_from_before_84_starts_at_in_flight_and_says_so() {
    let r = report(&loaded(), Range::Week);
    let old = r["cycle"]["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "old-ticket")
        .unwrap();
    assert_eq!(old["start_basis"], "in-flight");
    assert_eq!(old["cycle_s"], 3600);
    assert_eq!(r["cycle"]["start_in_flight"], 1);
    assert_eq!(r["post84_since"], "2026-11-27T08:00:00Z");
    assert_eq!(r["range_has_pre84_events"], true);
    assert_eq!(
        report(&loaded(), Range::Day)["range_has_pre84_events"],
        false
    );
}

#[test]
fn an_open_question_counts_to_now_while_the_ticket_goes_on() {
    let mut s = State::default();
    let t = "t";
    s.fold_regisseur(&ev(
        1,
        "2026-11-29T08:00:00Z",
        json!({"event": "ticket.seen", "ticket": t, "state": "queued"}),
    ));
    s.fold_regisseur(&ev(2, "2026-11-29T08:01:00Z", json!({"event": "agent.spawned", "vm": "v", "ticket": t, "role": "worker", "repo": "r", "budget": {"turns": 1, "tokens": 1, "turn_minutes": 1}})));
    s.fold_regisseur(&ev(3, "2026-11-29T09:00:00Z", json!({"event": "ticket.state", "ticket": t, "from": "in-flight", "to": "done", "why": "x", "by": "regisseur"})));
    s.fold_mime(&json!({"id": "1", "at": "2026-11-29T08:30:00Z", "from": "worker:v", "to": "human", "type": "question", "outcome": "accepted"}));
    s.regisseur.loaded = true;
    s.mime.loaded = true;
    let r = report(&s, Range::Day);
    // Never answered, and the ticket ended at 09:00: counted to the end, not to now.
    assert_eq!(r["cycle"]["tickets"][0]["human_s"], 1800);
}

#[test]
fn room_questions_count_in_the_cycle_and_answers_close_them_as_the_rooms_list_does() {
    let mut s = State::default();
    let t = "t";
    s.fold_regisseur(&ev(
        1,
        "2026-11-29T08:00:00Z",
        json!({"event": "ticket.seen", "ticket": t, "state": "queued"}),
    ));
    s.fold_regisseur(&ev(2, "2026-11-29T08:01:00Z", json!({"event": "agent.spawned", "vm": "v", "ticket": t, "role": "worker", "repo": "r", "budget": {"turns": 1, "tokens": 1, "turn_minutes": 1}})));
    s.fold_regisseur(&ev(3, "2026-11-29T09:00:00Z", json!({"event": "ticket.state", "ticket": t, "from": "in-flight", "to": "done", "why": "x", "by": "regisseur"})));
    let post = |id: &str, at: &str, from: &str, ty: &str| json!({"id": id, "at": at, "from": from, "to": "room:ticket:t", "type": ty, "outcome": "accepted"});
    // Two questions, then an answer naming none: it closes both (08:30).
    s.fold_mime(&post("m1", "2026-11-29T08:10:00Z", "worker:v", "question"));
    s.fold_mime(&post("m2", "2026-11-29T08:20:00Z", "worker:v", "question"));
    s.fold_mime(&post("m3", "2026-11-29T08:30:00Z", "human", "answer"));
    // A third, answered by `re` at 08:50.
    s.fold_mime(&post("m4", "2026-11-29T08:40:00Z", "worker:v", "question"));
    let mut a = post("m5", "2026-11-29T08:50:00Z", "human", "answer");
    a["re"] = json!("m4");
    s.fold_mime(&a);
    s.regisseur.loaded = true;
    s.mime.loaded = true;
    // 20 + 10 + 10 minutes.
    assert_eq!(
        report(&s, Range::Day)["cycle"]["tickets"][0]["human_s"],
        2400
    );
    // The room's own summary agrees: nothing open.
    assert!(s.room_summary("ticket:t", None).1.is_none());
}

#[test]
fn tokens_and_turns_per_day_and_per_ticket_against_their_budgets() {
    let r = report(&loaded(), Range::Week);
    let u = &r["usage"];
    let d = day(&u["per_day"], "2026-11-27");
    assert_eq!(
        (d["turns"].as_u64(), d["tokens"].as_u64()),
        (Some(2), Some(700))
    );
    assert_eq!(d["tokens_cache_read"], 300);
    assert_eq!(
        (d["budget_turns"].as_u64(), d["budget_tokens"].as_u64()),
        (Some(30), Some(1000))
    );
    let d = day(&u["per_day"], "2026-11-24");
    assert_eq!(
        (d["turns"].as_u64(), d["tokens"].as_u64()),
        (Some(2), Some(100))
    );
    assert_eq!(d["agents_without_budget"], 1);
    let new = u["per_ticket"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "new-ticket")
        .unwrap();
    assert_eq!(new["budget_tokens"], 1000);
    assert_eq!(new["tokens_total"], 700);
    let old = u["per_ticket"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "old-ticket")
        .unwrap();
    assert!(
        old["budget_tokens"].is_null(),
        "no limit was recorded: none is guessed"
    );
    // What can't be computed is counted.
    assert_eq!(u["gaps"]["turns_without_split"], 1);
    assert_eq!(u["gaps"]["turns_without_tokens"], 1);
    assert_eq!(r["interrupted_turns"], 1);
}

#[test]
fn blocked_reasons_by_kind_with_unknown_for_the_old_ones() {
    let r = report(&loaded(), Range::Week);
    assert_eq!(
        r["blocked"]["by_kind"],
        json!({"budget-tokens": 1, "unknown": 1})
    );
}

#[test]
fn failed_ready_for_review_keeps_check_and_nudge_apart() {
    let r = report(&loaded(), Range::Week);
    let f = &r["failed_ready"];
    let d = day(&f["per_day"], "2026-11-27");
    assert_eq!(
        (
            d["check"].as_u64(),
            d["nudge"].as_u64(),
            d["accepted"].as_u64()
        ),
        (Some(1), Some(1), Some(1))
    );
    // Before #84 only the check wrote a `not-ready` event: counted as a check, and said.
    assert_eq!(day(&f["per_day"], "2026-11-24")["check"], 1);
    assert_eq!(f["check_before_kind"], 1);
}

#[test]
fn mimes_refusals_by_day_and_reason() {
    let r = report(&loaded(), Range::Week);
    let m = &r["refusals"]["mime"];
    assert_eq!(m["total"], 3);
    assert_eq!(day(&m["per_day"], "2026-11-27")["refused"], 1);
    assert_eq!(
        m["by_reason"][0],
        json!({"reason": "no such recipient", "count": 2})
    );
    assert_eq!(
        report(&loaded(), Range::Day)["refusals"]["mime"]["total"],
        1
    );
    assert_eq!(r["refusals"]["barre"]["available"], true);
}

#[test]
fn a_tool_that_was_never_read_is_said_and_the_rest_work() {
    let mut s = loaded();
    s.mime.loaded = false;
    s.mime.error = Some("mime's viewer socket: no such file".into());
    let r = report(&s, Range::Week);
    assert_eq!(r["refusals"]["mime"]["available"], false);
    assert_eq!(r["refusals"]["mime"]["unavailable"], json!(["mime"]));
    assert_eq!(r["cycle"]["available"], false, "cycle time needs both");
    assert_eq!(r["cycle"]["unavailable"], json!(["mime"]));
    assert_eq!(r["throughput"]["available"], true);
    assert_eq!(r["usage"]["available"], true);
    assert_eq!(r["throughput"]["total"], 2);
    assert_eq!(
        r["sources"]["mime"]["error"],
        "mime's viewer socket: no such file"
    );
    let mut s = loaded();
    s.regisseur.loaded = false;
    let r = report(&s, Range::Week);
    assert_eq!(r["usage"]["available"], false);
    assert_eq!(r["refusals"]["mime"]["available"], true);
}

#[test]
fn old_days_are_pruned() {
    let mut s = loaded();
    s.prune(parse_time("2027-03-01T00:00:00Z").unwrap());
    let r = s.report(
        Range::Month,
        parse_time("2027-03-01T00:00:00Z").unwrap(),
        barre(),
    );
    assert_eq!(r["throughput"]["total"], 0);
}

#[test]
fn problems_list_with_tickets_and_blocks_per_day() {
    let r = report(&loaded(), Range::Week);
    assert_eq!(day(&r["blocked"]["per_day"], "2026-11-27")["blocks"], 1);
    let list = r["problems"]["list"].as_array().unwrap();
    let of = |k: &str| list.iter().filter(|p| p["kind"] == k).collect::<Vec<_>>();
    assert_eq!(of("block").len(), 2);
    assert!(of("block").iter().all(|p| p["ticket"].is_string()));
    assert!(
        of("failed-ready")
            .iter()
            .all(|p| p["ticket"].is_string() && p["day"].is_string())
    );
    assert_eq!(of("mime-refused").len(), 3);
}

#[test]
fn barre_refusals_are_problems_one_per_row_with_their_ticket() {
    let dns = |at: &str, qtype: &str| {
        json!({"event": "dns", "at": at, "vm": "vm-new", "name": "www.cnn.com", "qtype": qtype,
            "decision": "refuse", "reason": "name not allowed", "answer": "NXDOMAIN"})
    };
    let lines = vec![
        dns("2026-11-28T10:00:00.100Z", "A"),
        dns("2026-11-28T10:00:00.130Z", "AAAA"),
        json!({"event": "connection", "at": "2026-11-28T11:00:00Z", "vm": "vm-old", "dest": "203.0.113.5", "port": 443,
            "decision": "refuse", "reason": "no rule for this address and port"}),
        json!({"event": "dns", "at": "2026-11-28T12:00:00Z", "vm": "vm-new", "name": "ok.example", "decision": "allow"}),
    ];
    let days: Vec<String> = ["2026-11-27", "2026-11-28", "2026-11-29"]
        .map(String::from)
        .to_vec();
    let barre = webapp::metrics::barre_section(&lines, &days, now());
    let r = loaded().report(Range::Week, now(), barre);
    assert_eq!(
        r["refusals"]["barre"]["per_day"][1]["refused"], 3,
        "the chart keeps counting lines"
    );
    let list = r["problems"]["list"].as_array().unwrap();
    let barre: Vec<&Value> = list
        .iter()
        .filter(|p| p["kind"] == "barre-refused")
        .collect();
    assert_eq!(barre.len(), 2);
    let cnn = barre
        .iter()
        .find(|p| p["reason"] == "www.cnn.com: name not allowed")
        .unwrap();
    assert_eq!(cnn["day"], "2026-11-28");
    assert!(cnn["ticket"].is_string());
    let conn = barre
        .iter()
        .find(|p| p["reason"] == "203.0.113.5: no rule for this address and port");
    assert!(conn.is_some_and(|p| p["ticket"].is_string()), "{barre:?}");
}

#[test]
fn a_proposed_review_regisseur_posted_stops_waiting_in_the_rooms_summary() {
    let mut s = State::default();
    let pr = "https://github.com/o/r/pull/7";
    s.fold_mime(&json!({"id": "P1", "at": "2026-11-29T08:10:00Z", "from": "lead:v", "to": "room:ticket:lead",
        "type": "propose-review", "outcome": "accepted", "body": {"pull_request": pr}}));
    let tickets = [json!({"ticket": "w", "state": "review", "pull_request": pr})];
    let waits = |s: &State| s.room_summary("ticket:lead", Some(&tickets)).1;
    assert_eq!(waits(&s).unwrap()["message"], "P1");
    s.fold_regisseur(&ev(
        1,
        "2026-11-29T08:20:00Z",
        json!({"event": "review.posted", "ticket": "w", "proposal": "P1", "verdict": "changes",
            "edited": false, "via": "viewer"}),
    ));
    assert!(waits(&s).is_none(), "posted: it no longer waits");
}

#[test]
fn a_dismissed_proposal_stops_waiting_in_the_rooms_summary() {
    let mut s = State::default();
    let pr = "https://github.com/o/r/pull/7";
    s.fold_mime(&json!({"id": "P1", "at": "2026-11-29T08:10:00Z", "from": "lead:v", "to": "room:ticket:lead",
        "type": "propose-review", "outcome": "accepted", "body": {"pull_request": pr}}));
    s.fold_mime(&json!({"id": "P2", "at": "2026-11-29T08:11:00Z", "from": "lead:v", "to": "room:ticket:lead",
        "type": "propose-ticket", "outcome": "accepted", "body": {"id": "x"}}));
    s.fold_mime(&json!({"id": "Q1", "at": "2026-11-29T08:12:00Z", "from": "lead:v", "to": "room:ticket:lead",
        "type": "question", "outcome": "accepted", "body": {"text": "?"}}));
    let tickets = [json!({"ticket": "w", "state": "review", "pull_request": pr})];
    let waits = |s: &State| s.room_summary("ticket:lead", Some(&tickets)).1;
    assert_eq!(waits(&s).unwrap()["message"], "P1");
    s.fold_regisseur(&ev(
        1,
        "2026-11-29T08:20:00Z",
        json!({"event": "ask.dismissed", "ticket": "lead", "message": "P1", "via": "viewer", "by": "human"}),
    ));
    assert_eq!(
        waits(&s).unwrap()["message"],
        "P2",
        "the review no longer waits"
    );
    s.fold_regisseur(&ev(
        2,
        "2026-11-29T08:21:00Z",
        json!({"event": "ask.dismissed", "ticket": "lead", "message": "P2", "via": "viewer", "by": "human"}),
    ));
    assert_eq!(
        waits(&s).unwrap()["message"],
        "Q1",
        "nor the proposed ticket; the question stays"
    );
}
