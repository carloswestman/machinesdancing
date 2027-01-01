//! Schedules through the real `Regisseur`, on the test clock: a run written
//! at its time, once, skipped or not, followed, and ended by `nothing-to-do`.
//! The clock starts on Tuesday 2023-11-14 at 22:13:20Z.

use super::*;

const DAY: Duration = Duration::from_secs(86_400);

/// A daily schedule at 07:00 UTC, a channel for `nothing-to-do`, and the
/// lead (which delivers messages) to follow the runs.
fn schedule(state: &str) -> String {
    format!(
        r#"
[[mime.channels]]
from = "worker"
to = "system"
types = ["nothing-to-do"]

[[schedules]]
name = "qc"
template = "schedules/check.md"
cron = "0 7 * * *"
state = "{state}"
followed_by = "lead"
"#
    )
}

async fn lab(name: &str, state: &str) -> Lab {
    let mut lab = Lab::with(name, 60, true, &schedule(state), 3).await;
    // The first pass only notes where the schedule starts.
    lab.r.pass().await;
    assert!(lab.r.tickets.is_empty());
    lab
}

/// The events seen since the last call, of a kind.
fn events(sub: &mut broadcast::Receiver<Value>, kind: &str) -> Vec<Value> {
    let mut out = vec![];
    while let Ok(e) = sub.try_recv() {
        if e["event"] == kind {
            out.push(e);
        }
    }
    out
}

fn ids(lab: &Lab) -> Vec<String> {
    lab.r.tickets.keys().cloned().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_is_written_at_its_time_with_its_id_origin_state_and_date() {
    let mut lab = lab("run", "draft").await;
    let mut sub = lab.r.events.subscribe();
    // Before its time: nothing.
    lab.r.clock.advance(Duration::from_secs(8 * 3600));
    lab.r.pass().await;
    assert!(lab.r.tickets.is_empty());
    // At 07:00 on the 15th.
    lab.r.clock.advance(Duration::from_secs(3600));
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    let file = lab.file("qc-20231115-0700");
    assert!(file.contains("title: \"Check 2023-11-15\""), "{file}");
    assert!(file.contains("role: \"worker\""), "{file}");
    assert!(file.contains("state: draft"), "{file}");
    assert!(file.contains("origin: \"schedule:qc\""), "{file}");
    assert!(file.contains("Look at 2023-11-15, and fix"), "{file}");
    assert_eq!(lab.state("qc-20231115-0700"), State::Draft);
    let ran = events(&mut sub, "schedule.ran");
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0]["schedule"], "qc");
    assert_eq!(ran[0]["time"], "2023-11-15T07:00:00Z");
    assert_eq!(ran[0]["ticket"], "qc-20231115-0700");
    // What the `instance` op says of it.
    let listed = lab.ask(json!({"op": "instance"})).await;
    assert_eq!(listed["schedules"][0]["next"], "2023-11-16T07:00:00Z");
    assert_eq!(listed["schedules"][0]["last"], "2023-11-15T07:00:00Z");
    assert_eq!(listed["schedules"][0]["last_ticket"], "qc-20231115-0700");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_pass_and_a_restart_make_nothing_new() {
    let mut lab = lab("twice", "draft").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    // A restart: what it kept is read again.
    let mut sub = lab.r.events.subscribe();
    lab.r.scheduled = Store::new(&lab.dir.join("state")).unwrap().schedules();
    assert_eq!(
        lab.r.scheduled["qc"].ticket.as_deref(),
        Some("qc-20231115-0700")
    );
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    assert!(events(&mut sub, "schedule.ran").is_empty());
    let mut sub = lab.r.events.subscribe();
    // Even with what it kept lost and the time still due, the id is taken:
    // nothing is made, and it says why.
    lab.r.scheduled.insert(
        "qc".into(),
        Last {
            handled: 0,
            ran: None,
            ticket: None,
        },
    );
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    let why: Vec<String> = events(&mut sub, "schedule.skipped")
        .iter()
        .filter_map(|e| e["why"].as_str().map(String::from))
        .collect();
    assert!(why.iter().any(|w| w.contains("taken already")), "{why:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_is_skipped_while_an_earlier_one_is_open() {
    let mut lab = lab("open", "draft").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    let mut sub = lab.r.events.subscribe();
    lab.r.clock.advance(DAY);
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    let skipped = events(&mut sub, "schedule.skipped");
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0]["time"], "2023-11-16T07:00:00Z");
    assert_eq!(skipped[0]["ticket"], "qc-20231115-0700");
    assert!(skipped[0]["why"].as_str().unwrap().contains("still open"));
    // It isn't said again, nor made later for the time it skipped.
    lab.r.pass().await;
    assert!(events(&mut sub, "schedule.skipped").is_empty());
    // Once the first is closed, the next time's run is made.
    let a = lab
        .ask(json!({"op": "discard", "via": "viewer", "ticket": "qc-20231115-0700"}))
        .await;
    assert_eq!(a["ok"], true, "{a}");
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
    lab.r.clock.advance(DAY);
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231117-0700"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_downtime_only_the_latest_missed_run_is_made() {
    let mut lab = lab("down", "draft").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    lab.ask(json!({"op": "discard", "via": "viewer", "ticket": "qc-20231115-0700"}))
        .await;
    let mut sub = lab.r.events.subscribe();
    // Three days more: the 16th, 17th and 18th came due.
    lab.r.clock.advance(3 * DAY);
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231118-0700"]);
    let skipped: Vec<String> = events(&mut sub, "schedule.skipped")
        .iter()
        .map(|e| e["time"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(skipped, ["2023-11-17T07:00:00Z", "2023-11-16T07:00:00Z"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_discarded_draft_is_not_made_again() {
    let mut lab = lab("discarded", "draft").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    let a = lab
        .ask(json!({"op": "discard", "via": "viewer", "ticket": "qc-20231115-0700"}))
        .await;
    assert_eq!(a["ok"], true, "{a}");
    assert!(ids(&lab).is_empty());
    lab.r.pass().await;
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
    // Not even from a restart that lost what it kept: the id was used.
    lab.r.scheduled.clear();
    lab.r.pass().await;
    lab.r.scheduled.insert(
        "qc".into(),
        Last {
            handled: 0,
            ran: None,
            ticket: None,
        },
    );
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_running_lead_follows_a_run_and_without_one_nothing_happens() {
    // No lead running: the run goes ahead unfollowed.
    let mut lab = lab("nolead", "queued").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("qc-20231115-0700"), State::InFlight);
    assert!(!lab.file("qc-20231115-0700").contains("followers"));

    // A lead running: it follows each run once its agent is spawned.
    let mut lab = Lab::with("lead", 60, true, &schedule("queued"), 3).await;
    let lead = lab.lead("lead-1").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    lab.r.pass().await;
    let file = lab.file("qc-20231115-0700");
    assert!(file.contains("followers: [\"lead-1\"]"), "{file}");
    assert!(file.contains("state: in-flight"), "{file}");
    assert_eq!(
        lab.r.tickets["qc-20231115-0700"]
            .as_ref()
            .unwrap()
            .followers,
        ["lead-1"]
    );

    // The worker says there's nothing to do: the ticket is done with its
    // reason, the VM is removed, and the lead is told, with the reason.
    let worker = lab
        .r
        .agents
        .values()
        .find(|a| a.role == "worker")
        .unwrap()
        .vm
        .clone();
    let m = json!({"id": "01M00000000000000000000098", "from": format!("worker:{worker}"),
        "type": "nothing-to-do", "body": {"text": "all 40 samples match", "refs": ["a/b"]}});
    lab.r.bus(vec![m]).await;
    assert_eq!(lab.state("qc-20231115-0700"), State::Done);
    assert!(
        lab.file("qc-20231115-0700")
            .contains("reason: \"nothing to do: all 40 samples match\"")
    );
    lab.r.pass().await;
    assert!(
        lab.fake("rm.log").contains(&worker),
        "{}",
        lab.fake("rm.log")
    );
    assert!(!lab.r.agents.contains_key(&worker));
    let told: Vec<String> = lab
        .sent("progress")
        .into_iter()
        .filter(|(to, ..)| *to == lead)
        .map(|(_, _, b)| b["text"].as_str().unwrap().to_string())
        .collect();
    assert!(
        told.iter().any(|t| t.contains("qc-20231115-0700 is done")
            && t.contains("nothing to do: all 40 samples match")),
        "{told:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_to_do_is_refused_on_a_ticket_no_schedule_made() {
    let mut lab = lab("refused", "draft").await;
    lab.write("plain", "worker", "queued").await;
    lab.r.pass().await;
    assert_eq!(lab.state("plain"), State::InFlight);
    let worker = lab.r.agents.values().next().unwrap().vm.clone();
    let m = json!({"id": "01M00000000000000000000097", "from": format!("worker:{worker}"),
        "type": "nothing-to-do", "body": {"text": "nothing"}});
    lab.r.bus(vec![m]).await;
    assert_eq!(lab.state("plain"), State::InFlight);
    assert!(lab.r.agents.contains_key(&worker));
    let told = lab.sent("not-ready");
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, worker);
    let reason = told[0].2["reason"].as_str().unwrap();
    assert!(
        reason.contains("nothing-to-do is for a ticket a schedule made"),
        "{reason}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_schedule_origin_is_not_a_proposer() {
    assert_eq!(ticket::proposer("schedule:qc"), None);
    assert_eq!(
        ticket::proposer("worker:cfb213e9"),
        Some(("worker", "cfb213e9"))
    );
    assert_eq!(ticket::schedule_of("schedule:qc"), Some("qc"));
    assert_eq!(ticket::schedule_of("worker:cfb213e9"), None);

    // A run's listing says no ticket proposed it, and a draft run counts
    // for no proposer's cap.
    let mut lab = lab("origin", "draft").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    let listed = lab.r.listing(Some("qc-20231115-0700"));
    assert_eq!(listed[0]["origin"], "schedule:qc");
    assert_eq!(listed[0]["origin_ticket"], Value::Null);
}
