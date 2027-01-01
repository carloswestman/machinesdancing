//! Schedules through the real `Regisseur`, on the test clock: a run written
//! at its time, once, skipped or not, followed, and ended by `nothing-to-do`.
//! The clock starts on Tuesday 2023-11-14 at 22:13:20Z.

use super::*;

const DAY: Duration = Duration::from_secs(86_400);

/// A channel for `nothing-to-do`; the lead (which delivers messages) is there
/// to follow the runs.
fn schedule(_state: &str) -> String {
    String::from(
        r#"
[[mime.channels]]
from = "worker"
to = "system"
types = ["nothing-to-do"]
"#,
    )
}

/// A daily schedule at 07:00 UTC, as the web app writes it.
fn daily(state: &str) -> Value {
    json!({"op": "write-schedule", "via": "viewer", "name": "qc", "title": "Check {date}",
        "role": "worker", "cron": "0 7 * * *", "tz": "UTC", "state": state,
        "followed_by": "lead", "text": "Look at {date}, and fix the worst."})
}

const KEY: &str = "0 7 * * * | UTC";

/// Puts a schedule file in the work repo, as a human's push does, and syncs.
async fn push_schedule(lab: &Lab, name: &str, raw: &str) {
    let seed = lab.dir.join("seed");
    std::fs::create_dir_all(seed.join("schedules")).unwrap();
    std::fs::write(seed.join("schedules").join(format!("{name}.md")), raw).unwrap();
    let remote = lab.dir.join("remote.git");
    for args in [
        vec!["add", "."],
        vec![
            "-c",
            "user.name=h",
            "-c",
            "user.email=h@h",
            "commit",
            "--quiet",
            "-m",
            "by hand",
        ],
        vec!["push", "--quiet", remote.to_str().unwrap(), "main"],
    ] {
        let o = std::process::Command::new("git")
            .current_dir(&seed)
            .args(&args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    lab.r.work.as_ref().unwrap().sync("x").await.unwrap();
}

async fn lab(name: &str, state: &str) -> Lab {
    let mut lab = Lab::with(name, 60, true, &schedule(state), 3).await;
    let a = lab.ask(daily(state)).await;
    assert_eq!(a["ok"], true, "{a}");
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
    // What the `schedules` op says of it.
    let listed = lab.ask(json!({"op": "schedules"})).await;
    assert_eq!(listed["schedules"][0]["next"], "2023-11-16T07:00:00Z");
    assert_eq!(listed["schedules"][0]["last"], "2023-11-15T07:00:00Z");
    assert_eq!(listed["schedules"][0]["last_ticket"], "qc-20231115-0700");
    assert_eq!(
        listed["schedules"][0]["runs"][0]["ticket"],
        "qc-20231115-0700"
    );
    assert_eq!(listed["schedules"][0]["runs"][0]["state"], "draft");
    assert_eq!(
        listed["schedules"][0]["text"],
        "Look at {date}, and fix the worst."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_schedule_file_in_the_work_repo_runs_at_its_time() {
    let mut lab = Lab::with("file", 60, true, &schedule("draft"), 3).await;
    push_schedule(
        &lab,
        "qc",
        "---\ntitle: \"Check {date}\"\nrole: worker\ncron: \"0 7 * * *\"\nstate: draft\n---\n\nLook at {date}.\n",
    )
    .await;
    lab.r.pass().await;
    assert!(lab.r.tickets.is_empty());
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    assert!(lab.file("qc-20231115-0700").contains("Look at 2023-11-15."));
    assert!(
        lab.file("qc-20231115-0700")
            .contains("origin: \"schedule:qc\"")
    );
}

fn pause(op: &str) -> Value {
    json!({"op": op, "via": "viewer", "schedule": "qc"})
}

fn on_disk(lab: &Lab) -> String {
    std::fs::read_to_string(lab.dir.join("work/schedules/qc.md")).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_pause_resume_and_delete_through_the_viewer_ops_and_refusals_say_why() {
    let mut lab = lab("ops", "draft").await;
    let file = on_disk(&lab);
    assert!(file.contains("cron: \"0 7 * * *\""), "{file}");
    assert!(file.contains("paused: false"), "{file}");
    let log = |lab: &Lab| {
        let o = std::process::Command::new("git")
            .current_dir(lab.dir.join("remote.git"))
            .args(["log", "--format=%s", "-5"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    assert!(log(&lab).contains("schedule qc: written"), "{}", log(&lab));

    // Only the viewer's.
    let a = lab
        .ask(json!({"op": "pause-schedule", "schedule": "qc"}))
        .await;
    assert_eq!(a["ok"], false);
    assert!(a["error"].as_str().unwrap().contains("viewer socket only"));

    let with = |k: &str, v: Value| {
        let mut d = daily("draft");
        d[k] = v;
        d
    };
    for (req, says) in [
        (with("cron", json!("0 7 * *")), "five fields"),
        (with("cron", json!("61 7 * * *")), "cron"),
        (with("tz", json!("Mars/Olympus")), "IANA"),
        (with("state", json!("in-flight")), "queued or draft"),
        (with("state", json!(null)), "state"),
        (with("followed_by", json!("worker")), "delivers messages"),
        (with("followed_by", json!("nobody")), "not a role"),
        (with("role", json!("nobody")), "nobody"),
        (with("repo", json!("nope")), "repo"),
        (with("title", json!(" ")), "title"),
        (with("name", json!("Bad_Name")), "id"),
        (with("name", json!(null)), "name"),
        (with("extra", json!(1)), "extra"),
    ] {
        let a = lab.ask(req.clone()).await;
        assert_eq!(a["ok"], false, "{req}");
        let e = a["error"].as_str().unwrap();
        assert!(e.contains(says), "{req}: {e}");
    }
    for op in ["pause-schedule", "resume-schedule", "delete-schedule"] {
        let mut req = pause(op);
        req["schedule"] = json!("nope");
        let a = lab.ask(req).await;
        assert_eq!(a["ok"], false);
        assert!(a["error"].as_str().unwrap().contains("no schedule nope"));
    }

    assert_eq!(lab.ask(pause("pause-schedule")).await["ok"], true);
    assert!(on_disk(&lab).contains("paused: true"));
    let listed = lab.ask(json!({"op": "schedules"})).await;
    assert_eq!(listed["schedules"][0]["paused"], true);
    assert_eq!(listed["schedules"][0]["next"], Value::Null);
    // An edit keeps it paused.
    let a = lab.ask(with("title", json!("Other {date}"))).await;
    assert_eq!(a["ok"], true, "{a}");
    assert!(on_disk(&lab).contains("paused: true"));
    assert!(on_disk(&lab).contains("Other {date}"));
    assert_eq!(lab.ask(pause("resume-schedule")).await["ok"], true);
    assert!(on_disk(&lab).contains("paused: false"));
    assert!(log(&lab).contains("schedule qc: resumed"), "{}", log(&lab));

    assert_eq!(lab.ask(pause("delete-schedule")).await["ok"], true);
    assert!(!lab.dir.join("work/schedules/qc.md").exists());
    assert!(!lab.r.scheduled.contains_key("qc"));
    let listed = lab.ask(json!({"op": "schedules"})).await;
    assert_eq!(listed["schedules"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_or_resumed_schedule_or_a_changed_cron_starts_from_now() {
    let mut lab = lab("fromnow", "draft").await;
    lab.r.clock.advance(Duration::from_secs(9 * 3600));
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231115-0700"]);
    let discard = |t: &str| json!({"op": "discard", "via": "viewer", "ticket": t});
    assert_eq!(lab.ask(discard("qc-20231115-0700")).await["ok"], true);
    let mut sub = lab.r.events.subscribe();

    // A changed cron: it is 08:43 on the 15th, 08:00 has passed, and doesn't run.
    lab.r.clock.advance(Duration::from_secs(30 * 60 + 3600));
    let mut d = daily("draft");
    d["cron"] = json!("0 8 * * *");
    assert_eq!(lab.ask(d).await["ok"], true);
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
    assert!(events(&mut sub, "schedule.skipped").is_empty());
    // The next 08:00 does.
    lab.r.clock.advance(DAY);
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231116-0800"]);
    assert_eq!(lab.ask(discard("qc-20231116-0800")).await["ok"], true);

    // Paused across a time, resumed after it: that time doesn't run.
    assert_eq!(lab.ask(pause("pause-schedule")).await["ok"], true);
    lab.r.clock.advance(DAY);
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
    lab.r.clock.advance(Duration::from_secs(600));
    assert_eq!(lab.ask(pause("resume-schedule")).await["ok"], true);
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
    assert!(events(&mut sub, "schedule.skipped").is_empty());
    lab.r.clock.advance(DAY);
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231118-0800"]);
    assert_eq!(lab.ask(discard("qc-20231118-0800")).await["ok"], true);

    // A template changed applies from the next run and moves no timing.
    let mut d = daily("draft");
    d["cron"] = json!("0 8 * * *");
    d["text"] = json!("New words for {date}.");
    assert_eq!(lab.ask(d).await["ok"], true);
    lab.r.clock.advance(DAY);
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231119-0800"]);
    assert!(
        lab.file("qc-20231119-0800")
            .contains("New words for 2023-11-19.")
    );

    // Deleted, and added again under the name: from now, not from before.
    assert_eq!(lab.ask(pause("delete-schedule")).await["ok"], true);
    lab.r.clock.advance(3 * DAY);
    lab.r.pass().await;
    let mut d = daily("draft");
    d["cron"] = json!("0 8 * * *");
    assert_eq!(lab.ask(d).await["ok"], true);
    lab.r.pass().await;
    assert_eq!(ids(&lab), ["qc-20231119-0800"]);
    assert!(lab.r.scheduled["qc"].ran.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_schedule_makes_no_runs_and_records_no_skips() {
    let mut lab = lab("paused", "draft").await;
    assert_eq!(lab.ask(pause("pause-schedule")).await["ok"], true);
    let mut sub = lab.r.events.subscribe();
    lab.r.clock.advance(3 * DAY);
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
    assert!(events(&mut sub, "schedule.skipped").is_empty());
    assert!(events(&mut sub, "schedule.ran").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_file_makes_no_runs_and_is_reported() {
    let mut lab = Lab::with("broken", 60, true, &schedule("draft"), 3).await;
    let mut sub = lab.r.events.subscribe();
    push_schedule(
        &lab,
        "qc",
        "---\ntitle: x\ncron: \"not a cron\"\nstate: queued\n---\n",
    )
    .await;
    lab.r.pass().await;
    lab.r.clock.advance(3 * DAY);
    lab.r.pass().await;
    assert!(ids(&lab).is_empty());
    let invalid = events(&mut sub, "schedule.invalid");
    assert_eq!(invalid.len(), 1, "said once: {invalid:?}");
    assert_eq!(invalid[0]["schedule"], "qc");
    assert!(invalid[0]["error"].as_str().unwrap().contains("cron"));
    let listed = lab.ask(json!({"op": "schedules"})).await;
    assert_eq!(listed["schedules"][0]["name"], "qc");
    assert!(
        listed["schedules"][0]["error"]
            .as_str()
            .unwrap()
            .contains("cron")
    );
    // It can be written over, to mend it.
    assert_eq!(lab.ask(daily("draft")).await["ok"], true);
    assert!(lab.r.schedules["qc"].is_ok());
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
            timing: KEY.into(),
            ..Default::default()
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
            timing: KEY.into(),
            ..Default::default()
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
    assert_eq!(lab.ask(daily("queued")).await["ok"], true);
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
