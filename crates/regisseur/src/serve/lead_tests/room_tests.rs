//! Ticket rooms (docs/design/rooms.md), through the real `Regisseur` against
//! the fake host, whose `mime room` keeps rooms in files and logs each call.

use super::parking_tests::events;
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
