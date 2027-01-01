//! Ticket rooms (docs/design/rooms.md), through the real `Regisseur` against
//! the fake host, whose `mime room` keeps rooms in files and logs each call.

use super::parking_tests::{count, events};
use super::*;

const WORKER_ROOM: &str = r#"
[[mime.rooms]]
for = ["worker"]
members = [
  { who = "agent", post = ["question", "progress", "reply"], wake = ["answer", "note"] },
  { who = "human", post = ["answer", "note"] },
  { who = "proposer", read = true, wake = ["question"] },
MORE]

[[mime.rooms]]
for = ["lead"]
members = [
  { who = "agent", post = ["question", "reply"], wake = ["answer"] },
  { who = "human", post = ["answer", "note"] },
]
"#;

/// The templates, with no named role.
pub(super) fn plain() -> String {
    WORKER_ROOM.replace("MORE", "")
}

/// The templates, with the lead reading every worker ticket's room.
fn with_lead() -> String {
    WORKER_ROOM.replace(
        "MORE",
        "  { who = \"lead\", read = true, wake = [\"question\"] },\n",
    )
}

type Members = BTreeMap<String, String>;

impl Lab {
    /// The room as the fake mime holds it: whether it's closed, and each
    /// member's rights as `post|read|wake`.
    fn room(&self, name: &str) -> Option<(bool, Members)> {
        let dir = self.dir.join("fake/rooms").join(name);
        if !dir.is_dir() {
            return None;
        }
        let mut members = Members::new();
        for e in std::fs::read_dir(dir.join("members")).into_iter().flatten() {
            let e = e.unwrap();
            members.insert(
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(e.path())
                    .unwrap()
                    .trim()
                    .to_string(),
            );
        }
        Some((dir.join("closed").exists(), members))
    }

    fn members(&self, name: &str) -> Members {
        self.room(name).expect("the room").1
    }

    /// The `mime room` calls so far, but `ls`.
    fn room_calls(&self) -> Vec<String> {
        self.fake("room.log").lines().map(String::from).collect()
    }
}

const AGENT: &str = "progress,question,reply|true|answer,note";
const HUMAN: &str = "answer,note|true|";

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_tickets_first_agent_makes_the_room_with_the_templates_members() {
    let mut lab = Lab::with("room-first", 60, false, &plain(), 3).await;
    // Queued, with no agent yet: no room.
    lab.write("w-1", "worker", "queued").await;
    assert!(lab.room("ticket:w-1").is_none());
    lab.r.pass().await;
    lab.r.pass().await;
    let vm = lab.r.agents.values().next().unwrap().vm.clone();
    let members = lab.members("ticket:w-1");
    assert_eq!(
        members,
        Members::from([
            (format!("worker:{vm}"), AGENT.to_string()),
            ("human".into(), HUMAN.into()),
        ])
    );
    assert!(!lab.room("ticket:w-1").unwrap().0);
    assert_eq!(lab.room_calls()[0], "create ticket:w-1");
    // Passes that change nothing call nothing.
    let calls = lab.room_calls().len();
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.room_calls().len(), calls);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_proposer_joins_the_room_and_leaves_when_it_stops() {
    let mut lab = Lab::with("room-proposer", 60, false, &plain(), 3).await;
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead.clone());
    // The lead's own room: itself and the human.
    let lead_room = lab.members("ticket:lead-1");
    assert_eq!(
        lead_room.keys().collect::<Vec<_>>(),
        ["human", &format!("lead:{lead}")]
    );
    lab.r
        .propose(&propose(&format!("lead:{lead}"), "p-1", "worker"))
        .await;
    lab.ask(json!({"op": "queue", "via": "viewer", "ticket": "p-1"}))
        .await;
    lab.r.pass().await;
    lab.r.pass().await;
    let w = lab
        .r
        .agents
        .values()
        .find(|a| a.ticket == "p-1")
        .unwrap()
        .vm
        .clone();
    assert_eq!(
        lab.members("ticket:p-1"),
        Members::from([
            (format!("worker:{w}"), AGENT.to_string()),
            ("human".into(), HUMAN.into()),
            (format!("lead:{lead}"), "|true|question".into()),
        ])
    );
    // The proposer stops: it leaves the room.
    lab.r.remove(&lead).await;
    lab.r.pass().await;
    assert_eq!(
        lab.members("ticket:p-1").keys().collect::<Vec<_>>(),
        ["human", &format!("worker:{w}")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_named_roles_agents_join_and_a_stopped_agent_leaves() {
    let mut lab = Lab::with("room-named", 60, false, &with_lead(), 3).await;
    let lead = lab.lead("lead-1").await;
    let w = lab.worker("w-1").await;
    let lead_member = format!("lead:{lead}");
    let worker_member = format!("worker:{w}");
    let members = lab.members("ticket:w-1");
    assert_eq!(members[&lead_member], "|true|question");
    assert_eq!(members[&worker_member], AGENT);
    // A stopped (blocked) agent leaves; the room stays open.
    lab.r.agents.get_mut(&w).unwrap().status = Status::Blocked {
        reason: "x".into(),
        kind: "other".into(),
    };
    lab.r.pass().await;
    assert!(!lab.members("ticket:w-1").contains_key(&worker_member));
    assert!(!lab.room("ticket:w-1").unwrap().0);
    // The named role's agent removed: it leaves every worker room.
    lab.r.remove(&lead).await;
    lab.r.pass().await;
    assert!(!lab.members("ticket:w-1").contains_key(&lead_member));
    assert!(lab.members("ticket:w-1").contains_key("human"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_done_or_cancelled_tickets_room_is_closed() {
    let mut lab = Lab::with("room-closed", 60, false, &plain(), 3).await;
    lab.worker("w-1").await;
    assert!(!lab.room("ticket:w-1").unwrap().0);
    let a = lab
        .ask(json!({"op": "stop", "ticket": "w-1", "via": "viewer"}))
        .await;
    assert_eq!(a["ok"], true, "{a}");
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-1"), State::Cancelled);
    assert!(lab.room("ticket:w-1").unwrap().0, "closed");
    // Closed once, and left alone after.
    let calls = lab.room_calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("close")).count(), 1);
    lab.r.pass().await;
    assert_eq!(lab.room_calls(), calls);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_with_mimes_state_differing_one_pass_makes_it_match() {
    let mut lab = Lab::with("room-heal", 60, false, &with_lead(), 3).await;
    let lead = lab.lead("lead-1").await;
    let w = lab.worker("w-1").await;
    let right = lab.members("ticket:w-1");
    let rooms = lab.dir.join("fake/rooms/ticket:w-1/members");
    // A member missing, an extra one, and one with the wrong rights.
    std::fs::remove_file(rooms.join("human")).unwrap();
    std::fs::write(rooms.join("worker:bbbb0099"), "question|true|\n").unwrap();
    std::fs::write(rooms.join(format!("worker:{w}")), "question|true|\n").unwrap();
    assert_ne!(lab.members("ticket:w-1"), right);
    lab.r.pass().await;
    assert_eq!(lab.members("ticket:w-1"), right);
    assert!(
        lab.members("ticket:w-1")
            .contains_key(&format!("lead:{lead}"))
    );
    // Mime lost the room altogether: it's made again, with its members.
    std::fs::remove_dir_all(lab.dir.join("fake/rooms/ticket:w-1")).unwrap();
    lab.r.pass().await;
    assert_eq!(lab.members("ticket:w-1"), right);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_room_call_is_an_event_and_tried_again_next_pass() {
    let mut lab = Lab::with("room-fail", 60, false, &plain(), 3).await;
    let mut rx = lab.r.events.subscribe();
    std::fs::write(lab.dir.join("fake/room-fail"), "").unwrap();
    let w = lab.worker("w-1").await;
    // The agent is there; the room isn't, and nothing was fatal.
    assert!(lab.r.agents.contains_key(&w));
    assert!(lab.room("ticket:w-1").is_none());
    let es = events(&mut rx);
    let errs: Vec<&Value> = es
        .iter()
        .filter(|e| {
            e["event"] == "error"
                && e["error"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("mime room create ticket:w-1"))
        })
        .collect();
    assert!(!errs.is_empty(), "{es:?}");
    assert!(
        errs[0]["error"]
            .as_str()
            .unwrap()
            .contains("the room call failed")
    );
    // Next pass, mime answers.
    std::fs::remove_file(lab.dir.join("fake/room-fail")).unwrap();
    lab.r.pass().await;
    assert_eq!(lab.members("ticket:w-1").len(), 2);
    // And a mime that can't list rooms is an event too.
    std::fs::write(lab.dir.join("fake/room-ls-fail"), "").unwrap();
    lab.r.pass().await;
    let es = events(&mut rx);
    assert!(
        es.iter().any(|e| e["error"]
            .as_str()
            .is_some_and(|s| s.starts_with("listing mime's rooms"))),
        "{es:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_instance_without_templates_makes_no_room_call() {
    let mut lab = Lab::new("room-none", 60, false).await;
    lab.lead("lead-1").await;
    lab.worker("w-1").await;
    lab.r.pass().await;
    assert!(lab.fake("room.log").is_empty());
    assert!(lab.fake("room-ls.log").is_empty());
    assert!(!lab.dir.join("fake/rooms").exists());
}

/// The templates, with followers that read and are woken by questions.
fn with_follower() -> String {
    WORKER_ROOM.replace(
        "MORE",
        "  { who = \"follower\", read = true, wake = [\"question\"] },\n",
    )
}

fn follow(op: &str, ticket: &str, lead: &str) -> Value {
    json!({"op": op, "via": "viewer", "ticket": ticket, "lead": lead})
}

#[tokio::test(flavor = "multi_thread")]
async fn follow_writes_followers_and_each_refusal_says_why() {
    let mut lab = Lab::with("follow-ops", 60, false, &with_follower(), 3).await;
    let mut rx = lab.r.events.subscribe();
    lab.worker("w-1").await;
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead.clone());
    lab.write("w-2", "worker", "queued").await;

    let a = lab.ask(follow("add-follower", "w-2", "lead-1")).await;
    assert_eq!(a["ok"], true, "{a}");
    assert!(
        lab.file("w-2").contains("followers: [\"lead-1\"]\n"),
        "{}",
        lab.file("w-2")
    );
    assert_eq!(lab.r.tickets["w-2"].as_ref().unwrap().followers, ["lead-1"]);
    // Committed to the work repo as the human's change, via the viewer.
    let log = std::process::Command::new("git")
        .current_dir(lab.dir.join("work"))
        .args(["log", "-1", "--format=%s"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&log.stdout).contains("w-2: followed by lead-1"));
    let ev: Vec<Value> = events(&mut rx)
        .into_iter()
        .filter(|e| e["event"] == "ticket.followers")
        .collect();
    assert_eq!(ev.len(), 1);
    assert_eq!(
        (ev[0]["via"].as_str(), ev[0]["by"].as_str()),
        (Some("viewer"), Some("human"))
    );
    // Idempotent: no second commit, no second event.
    let head = lab.file("w-2");
    assert_eq!(
        lab.ask(follow("add-follower", "w-2", "lead-1")).await["ok"],
        true
    );
    assert_eq!(lab.file("w-2"), head);
    assert_eq!(count(&events(&mut rx), "ticket.followers"), 0);

    let refused = |a: &Value, why: &str| {
        assert_eq!(a["ok"], false, "{a}");
        assert!(a["error"].as_str().unwrap().contains(why), "{a}");
    };
    // Itself; a ticket of a role that doesn't deliver messages; a lead that isn't running.
    refused(
        &lab.ask(follow("add-follower", "lead-1", "lead-1")).await,
        "itself",
    );
    refused(
        &lab.ask(follow("add-follower", "w-2", "w-1")).await,
        "delivers messages",
    );
    refused(
        &lab.ask(follow("add-follower", "w-2", "nope")).await,
        "no ticket nope",
    );
    refused(
        &lab.ask(follow("add-follower", "nope", "lead-1")).await,
        "no ticket nope",
    );
    lab.write("lead-2", "lead", "queued").await;
    refused(
        &lab.ask(follow("add-follower", "w-2", "lead-2")).await,
        "isn't running",
    );
    // A ticket done or cancelled.
    let c = lab
        .ask(json!({"op": "stop", "ticket": "w-1", "via": "viewer"}))
        .await;
    assert_eq!(c["ok"], true, "{c}");
    refused(
        &lab.ask(follow("add-follower", "w-1", "lead-1")).await,
        "cancelled already",
    );
    // Only the viewer socket.
    let a = lab
        .ask(json!({"op": "add-follower", "ticket": "w-2", "lead": "lead-1"}))
        .await;
    refused(&a, "viewer socket only");

    // Unfollow removes it, and is idempotent too; the field goes with the last one.
    assert_eq!(
        lab.ask(follow("remove-follower", "w-2", "lead-1")).await["ok"],
        true
    );
    assert!(
        !lab.file("w-2").contains("followers"),
        "{}",
        lab.file("w-2")
    );
    assert_eq!(
        lab.ask(follow("remove-follower", "w-2", "lead-1")).await["ok"],
        true
    );
    assert_eq!(count(&events(&mut rx), "ticket.followers"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_takes_three_followers_and_refuses_a_fourth() {
    let mut lab = Lab::with("follow-four", 60, false, &with_follower(), 3).await;
    lab.write("w-1", "worker", "draft").await;
    // The limit is the ticket's: three ids on the file, whether or not they run.
    let raw = lab.file("w-1").replacen(
        "state: draft\n",
        "state: draft\nfollowers: [a-1, a-2, a-3]\n",
        1,
    );
    std::fs::write(lab.dir.join("work/tickets/w-1.md"), raw).unwrap();
    let work = lab.dir.join("work");
    let remote = lab.dir.join("remote.git").to_string_lossy().into_owned();
    for args in [
        &["add", "."][..],
        &["commit", "-q", "-m", "followers"],
        &["push", "-q", remote.as_str(), "HEAD:main"],
    ] {
        sh(&work, args);
    }
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead);
    let a = lab.ask(follow("add-follower", "w-1", "lead-1")).await;
    assert_eq!(a["ok"], false, "{a}");
    assert!(
        a["error"].as_str().unwrap().contains("3 followers already"),
        "{a}"
    );
    // Following one already there is no fourth.
    assert!(lab.ask(follow("remove-follower", "w-1", "a-1")).await["ok"] == true);
    assert_eq!(
        lab.ask(follow("add-follower", "w-1", "lead-1")).await["ok"],
        true
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follower_joins_the_room_and_leaves_when_unfollowed_or_when_its_lead_stops() {
    let mut lab = Lab::with("follow-room", 60, false, &with_follower(), 3).await;
    let w = lab.worker("w-1").await;
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead.clone());
    let me = format!("lead:{lead}");
    assert!(!lab.members("ticket:w-1").contains_key(&me));
    assert_eq!(
        lab.ask(follow("add-follower", "w-1", "lead-1")).await["ok"],
        true
    );
    lab.r.pass().await;
    assert_eq!(
        lab.members("ticket:w-1"),
        Members::from([
            (format!("worker:{w}"), AGENT.to_string()),
            ("human".into(), HUMAN.into()),
            (me.clone(), "|true|question".into()),
        ])
    );
    // Unfollowed: it leaves.
    assert_eq!(
        lab.ask(follow("remove-follower", "w-1", "lead-1")).await["ok"],
        true
    );
    lab.r.pass().await;
    assert!(!lab.members("ticket:w-1").contains_key(&me));
    // Followed again, then its lead ticket's agent stops: it leaves, the entry stays.
    assert_eq!(
        lab.ask(follow("add-follower", "w-1", "lead-1")).await["ok"],
        true
    );
    lab.r.pass().await;
    assert!(lab.members("ticket:w-1").contains_key(&me));
    lab.r.remove(&lead).await;
    lab.r.pass().await;
    assert!(!lab.members("ticket:w-1").contains_key(&me));
    assert_eq!(lab.r.tickets["w-1"].as_ref().unwrap().followers, ["lead-1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_follower_member_the_op_records_and_the_room_is_unchanged() {
    let mut lab = Lab::with("follow-none", 60, false, &plain(), 3).await;
    lab.worker("w-1").await;
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead.clone());
    assert_eq!(
        lab.ask(follow("add-follower", "w-1", "lead-1")).await["ok"],
        true
    );
    lab.r.pass().await;
    assert!(
        !lab.members("ticket:w-1")
            .contains_key(&format!("lead:{lead}"))
    );
    assert_eq!(lab.r.tickets["w-1"].as_ref().unwrap().followers, ["lead-1"]);
    assert!(!crate::rooms::has_follower(
        lab.r.instance.as_ref().unwrap()
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn notify_proposer_tells_a_running_follower_as_it_tells_a_proposer() {
    let mut lab = Lab::with("follow-notify", 60, true, &with_follower(), 3).await;
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead.clone());
    lab.write("w-1", "worker", "draft").await;
    assert_eq!(
        lab.ask(follow("add-follower", "w-1", "lead-1")).await["ok"],
        true
    );
    lab.r.notify().await;
    assert!(lab.sent("progress").is_empty());
    lab.ask(json!({"op": "queue", "via": "viewer", "ticket": "w-1"}))
        .await;
    lab.r.notify().await;
    let t = lab.r.tickets["w-1"].as_ref().unwrap().clone();
    let pr = "https://github.com/o/r/pull/7";
    lab.r
        .set(&t, State::Review, Some(pr.into()), None, "ready for review")
        .await
        .unwrap();
    lab.r.notify().await;
    let url = "https://github.com/o/work/blob/HEAD/tickets/w-1.md";
    let told = lab.sent("progress");
    assert_eq!(told.len(), 2, "{}", lab.fake("sent.log"));
    assert_eq!(told[0].0, lead);
    assert_eq!(told[0].2["text"], "w-1 is queued");
    assert_eq!(told[1].2["text"], "w-1 is in review: pull request #7");
    assert_eq!(told[1].1, vec![url.to_string(), pr.to_string()]);
    // A follower whose lead has stopped is told nothing.
    lab.r.remove(&lead).await;
    lab.r
        .set(
            &lab.r.tickets["w-1"].as_ref().unwrap().clone(),
            State::Done,
            None,
            None,
            "merged",
        )
        .await
        .unwrap();
    lab.r.notify().await;
    assert_eq!(lab.sent("progress").len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leads_listing_says_which_tickets_it_follows() {
    let mut lab = Lab::with("follow-ls", 60, false, &with_follower(), 3).await;
    lab.worker("w-1").await;
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead);
    lab.ask(follow("add-follower", "w-1", "lead-1")).await;
    let ls = lab.ask(json!({"op": "ls"})).await;
    let row = |id: &str| {
        ls["tickets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["ticket"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row("w-1")["followers"], json!(["lead-1"]));
    assert_eq!(row("lead-1")["follows"], json!(["w-1"]));
    assert!(row("lead-1")["followers"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_attached_late_is_told_where_the_ticket_stands() {
    let mut lab = Lab::with("follow-catch-up", 60, true, &with_follower(), 3).await;
    let lead = lab.lead("lead-1").await;
    lab.r.hosts[0].vms.running.insert(lead.clone());
    let pr = "https://github.com/o/r/pull/7";
    let url = |id: &str| format!("https://github.com/o/work/blob/HEAD/tickets/{id}.md");
    // In flight: nothing.
    lab.worker("w-1").await;
    assert_eq!(
        lab.ask(follow("add-follower", "w-1", "lead-1")).await["ok"],
        true
    );
    assert!(lab.sent("progress").is_empty());
    // In review: the notice, with the pull request, once.
    lab.write("w-2", "worker", "queued").await;
    let t = lab.r.tickets["w-2"].as_ref().unwrap().clone();
    lab.r
        .set(&t, State::Review, Some(pr.into()), None, "ready")
        .await
        .unwrap();
    lab.r.notify().await;
    assert!(lab.sent("progress").is_empty());
    assert_eq!(
        lab.ask(follow("add-follower", "w-2", "lead-1")).await["ok"],
        true
    );
    let told = lab.sent("progress");
    assert_eq!(told.len(), 1, "{}", lab.fake("sent.log"));
    assert_eq!(told[0].0, lead);
    assert_eq!(told[0].2["text"], "w-2 is in review: pull request #7");
    assert_eq!(told[0].1, vec![url("w-2"), pr.to_string()]);
    // Attached again: nothing more.
    lab.ask(follow("add-follower", "w-2", "lead-1")).await;
    lab.r.notify().await;
    assert_eq!(lab.sent("progress").len(), 1);
    // Blocked: the notice with its reason.
    lab.write("w-3", "worker", "queued").await;
    let t = lab.r.tickets["w-3"].as_ref().unwrap().clone();
    lab.r
        .set(&t, State::Blocked, None, Some("stuck".into()), "stuck")
        .await
        .unwrap();
    lab.r.notify().await;
    let before = lab.sent("progress").len();
    lab.ask(follow("add-follower", "w-3", "lead-1")).await;
    let told = lab.sent("progress");
    assert_eq!(told.len(), before + 1);
    assert!(
        told[before].2["text"]
            .as_str()
            .unwrap()
            .starts_with("w-3 is blocked"),
        "{told:?}"
    );
}
