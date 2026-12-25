//! The host's slots (jete's `max_vms`), shared with whatever else runs VMs
//! on it: a refusal is "no slot", not a failure. The fake host refuses `run`
//! and `start` (exit 75) once as many VMs run as its `max_vms` file says.

use super::parking_tests::{count, events};
use super::*;

/// Another instance's VM, or one started by hand: running, not an agent's.
fn hand_vm(lab: &Lab) {
    let vms = lab.dir.join("fake/vms");
    let mut text = std::fs::read_to_string(&vms).unwrap_or_default();
    text.push_str("bbbb0001\n");
    std::fs::write(vms, text).unwrap();
}

fn free_hand_vm(lab: &Lab) {
    let vms = lab.dir.join("fake/vms");
    let text = std::fs::read_to_string(&vms).unwrap();
    std::fs::write(vms, text.replace("bbbb0001\n", "")).unwrap();
}

fn host_max(lab: &Lab, max: usize, advertised: bool) {
    std::fs::write(lab.dir.join("fake/max_vms"), max.to_string()).unwrap();
    if advertised {
        std::fs::write(lab.dir.join("fake/ls-max"), max.to_string()).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_keeps_the_ticket_queued_with_one_event_and_it_starts_when_a_slot_frees() {
    let mut lab = Lab::with("host-refuses", 60, false, "", 3).await;
    let mut rx = lab.r.events.subscribe();
    hand_vm(&lab);
    host_max(&lab, 1, false);

    lab.write("w-1", "worker", "queued").await;
    for _ in 0..4 {
        lab.r.pass().await;
    }
    assert_eq!(lab.state("w-1"), State::Queued);
    assert!(lab.r.agents.is_empty());
    // Tried, refused, and quiet about it: not blocked, no error.
    assert!(!lab.fake("run-attempts").is_empty());
    let es = events(&mut rx);
    assert_eq!(count(&es, "ticket.waiting-for-host"), 1, "{es:?}");
    assert_eq!(count(&es, "error"), 0, "{es:?}");
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["tickets"][0]["waiting"], "waits for a slot on the host");
    assert_eq!(ls["tickets"][0]["waits"], "slots");

    free_hand_vm(&lab);
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-1"), State::InFlight);
    assert_eq!(lab.r.agents.len(), 1);
    assert_eq!(count(&events(&mut rx), "ticket.waiting-for-host"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_hosts_free_slots_read_first_nothing_is_tried_and_ls_shows_them() {
    let mut lab = Lab::with("host-reads", 60, false, "", 3).await;
    hand_vm(&lab);
    host_max(&lab, 1, true);

    lab.write("w-1", "worker", "queued").await;
    for _ in 0..3 {
        lab.r.pass().await;
    }
    assert_eq!(lab.state("w-1"), State::Queued);
    assert!(lab.fake("run-attempts").is_empty(), "tried with no slot");
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["slots"]["host"], json!({"max": 1, "used": 1}));

    free_hand_vm(&lab);
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-1"), State::InFlight);
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["slots"]["host"], json!({"max": 1, "used": 1}));
    assert_eq!(ls["slots"]["used"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_wake_waits_quietly_and_wakes_when_a_slot_frees() {
    let mut lab = Lab::with(
        "host-wake",
        60,
        false,
        "\n[roles.worker.parking]\nin-flight = \"1h\"\n",
        3,
    )
    .await;
    let mut rx = lab.r.events.subscribe();
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    hand_vm(&lab);
    host_max(&lab, 1, false);

    lab.message(&a, "01N00000000000000000000001").await;
    events(&mut rx);
    for _ in 0..3 {
        lab.r.pass().await;
    }
    assert_eq!(lab.status(&a), Status::Parked, "woken with no slot");
    assert!(lab.lines("start.log").is_empty());
    let es = events(&mut rx);
    assert_eq!(count(&es, "error"), 0, "{es:?}");
    assert_eq!(count(&es, "agent.wake-failing"), 0, "{es:?}");
    assert!(lab.r.wake_tries.is_empty());

    free_hand_vm(&lab);
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.status(&a), Status::Active);
}

#[tokio::test(flavor = "multi_thread")]
async fn ls_says_whether_a_queued_ticket_waits_for_the_cap_or_for_the_hosts_slots() {
    // max_agents 1, the host's slots free: the cap holds the second back.
    let mut lab = Lab::with("waits-cap", 60, false, "", 1).await;
    host_max(&lab, 3, true);
    lab.worker("w-1").await;
    lab.write("w-2", "worker", "queued").await;
    for _ in 0..3 {
        lab.r.pass().await;
    }
    assert_eq!(lab.state("w-2"), State::Queued);
    let ls = lab.ask(json!({"op": "ls"})).await;
    let w2 = ls["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "w-2")
        .unwrap();
    assert_eq!(w2["waits"], "cap", "{ls}");
    let w1 = ls["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "w-1")
        .unwrap();
    assert!(w1.get("waits").is_none());

    // Every slot in use, the cap not reached: the slots hold it back.
    let mut lab = Lab::with("waits-slots", 60, false, "", 3).await;
    hand_vm(&lab);
    host_max(&lab, 1, true);
    lab.write("w-1", "worker", "queued").await;
    for _ in 0..3 {
        lab.r.pass().await;
    }
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["tickets"][0]["waits"], "slots", "{ls}");
}
