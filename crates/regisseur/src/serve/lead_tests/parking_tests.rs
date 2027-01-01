//! Parking and waking, through the real `Regisseur` and real runners,
//! against the same fake host as the lead's tests. Time is regisseur's
//! test clock: a test moves it (`lab.r.clock.advance(..)`), it never sleeps
//! to let time pass.

use super::*;

/// Parks a worker after a second idle.
const SHORT: &str = "\n[roles.worker.parking]\nin-flight = \"1s\"\n";
/// Parks a worker after an hour: only parking early parks it in a test.
const LONG: &str = "\n[roles.worker.parking]\nin-flight = \"1h\"\n";

fn note(id: &str) -> String {
    format!(
        "{}\n",
        json!({"id": id, "from": "human", "type": "note", "body": {"text": "hi"}})
    )
}

impl Lab {
    /// Queues a worker ticket and passes until its agent is there; its VM.
    pub(super) async fn worker(&mut self, id: &str) -> String {
        self.write(id, "worker", "queued").await;
        self.r.pass().await;
        self.r.pass().await;
        self.r
            .agents
            .values()
            .find(|a| a.ticket == id)
            .expect("an agent")
            .vm
            .clone()
    }

    /// Hands regisseur what the runners report until one matches `f`; that
    /// one too.
    pub(super) async fn until(&mut self, f: impl Fn(&Report) -> bool) {
        loop {
            let rep = self.recv().await;
            let hit = f(&rep);
            self.r.report(rep).await;
            if hit {
                return;
            }
        }
    }

    pub(super) async fn recv(&mut self) -> Report {
        tokio::time::timeout(Duration::from_secs(10), self.reports.recv())
            .await
            .expect("no report within 10 s")
            .expect("the runner ended")
    }

    /// A note in the agent's inbox.
    pub(super) fn deliver(&self, vm: &str, id: &str) {
        self.deliver_as(vm, id, "note");
    }

    pub(super) fn deliver_as(&self, vm: &str, id: &str, ty: &str) {
        let dir = self.dir.join("fake/inbox").join(vm);
        std::fs::create_dir_all(&dir).unwrap();
        let m = json!({"id": id, "from": "human", "type": ty, "body": {"text": "hi"}});
        std::fs::write(dir.join(id), format!("{m}\n")).unwrap();
    }

    /// Hands regisseur what its wait on `vm`'s inbox read.
    pub(super) async fn read(&mut self, vm: &str) {
        self.until(|r| matches!(r, Report::Inbox { vm: v, .. } if v == vm))
            .await;
    }

    /// Asks it to park, as if its policy said so, and goes through the
    /// handshake: parked when this returns.
    pub(super) async fn park(&mut self, vm: &str) {
        let a = self.r.agents[vm].clone();
        self.r.ask_to_park(&a, "in-flight");
        assert!(self.r.asking.contains_key(vm), "it wasn't asked to park");
        self.until(|r| matches!(r, Report::ParkReady { .. } | Report::Busy { .. }))
            .await;
        assert_eq!(self.r.agents[vm].status, Status::Parked);
    }

    /// Delivers a note and hands regisseur what its wait on the inbox read.
    pub(super) async fn message(&mut self, vm: &str, id: &str) {
        self.deliver(vm, id);
        self.until(|r| matches!(r, Report::Inbox { vm: v, .. } if v == vm))
            .await;
    }

    pub(super) fn lines(&self, file: &str) -> Vec<String> {
        self.fake(file).lines().map(String::from).collect()
    }

    pub(super) fn status(&self, vm: &str) -> Status {
        self.r.agents[vm].status.clone()
    }
}

pub(super) fn events(rx: &mut broadcast::Receiver<Value>) -> Vec<Value> {
    let mut out = vec![];
    while let Ok(e) = rx.try_recv() {
        out.push(e);
    }
    out
}

pub(super) fn count(es: &[Value], name: &str) -> usize {
    es.iter().filter(|e| e["event"] == name).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn parks_after_the_duration_not_before_and_only_for_roles_with_a_policy() {
    let mut lab = Lab::with("after", 60, false, SHORT, 3).await;
    let mut rx = lab.r.events.subscribe();
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    // Not idle for a second yet.
    lab.r.clock.advance(Duration::from_millis(500));
    lab.r.pass().await;
    assert!(lab.r.asking.is_empty());
    assert_eq!(lab.status(&vm), Status::Active);

    // Idle for longer than the second: due.
    lab.r.clock.advance(Duration::from_secs(2));
    lab.r.pass().await;
    assert_eq!(lab.r.asking.get(&vm).map(String::as_str), Some("in-flight"));
    lab.until(|r| matches!(r, Report::ParkReady { .. })).await;

    // Stopped, recorded, said.
    assert_eq!(lab.status(&vm), Status::Parked);
    assert_eq!(
        lab.r.agents[&vm].parked_reason.as_deref(),
        Some("in-flight")
    );
    assert!(lab.r.agents[&vm].parked_since.is_some());
    assert_eq!(lab.lines("stop.log"), std::slice::from_ref(&vm));
    assert_eq!(lab.lines("stopped"), std::slice::from_ref(&vm));
    let es = events(&mut rx);
    let parked = es.iter().find(|e| e["event"] == "agent.parked").unwrap();
    assert_eq!(parked["vm"], vm.as_str());
    assert_eq!(parked["ticket"], "w-1");
    assert_eq!(parked["reason"], "in-flight");
    // It's saved as such.
    let saved = lab.r.store.agents().unwrap();
    assert_eq!(saved[&vm].status, Status::Parked);

    // A lead has no policy: never parked, however long it idles.
    let lead = lab.lead("lead-1").await;
    lab.until_turn().await;
    lab.r.clock.advance(Duration::from_secs(86_400));
    lab.r.pass().await;
    assert!(lab.r.asking.is_empty());
    assert_eq!(lab.status(&lead), Status::Active);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_park_request_during_a_turn_is_answered_busy_and_nothing_is_stopped() {
    let mut lab = Lab::with("busy", 60, false, SHORT, 3).await;
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    let vm = lab.worker("w-1").await;
    // Its turn is running, and held.
    lab.until(|r| matches!(r, Report::Progress(p) if p.in_turn))
        .await;

    // Regisseur's view is stale: it thinks the agent is between turns.
    let a = lab.r.agents[&vm].clone();
    lab.r.ask_to_park(&a, "in-flight");
    // The answer comes only once the turn is over (below: `turned` is set
    // before `busy`, and no `park-ready` comes at all).
    assert!(lab.lines("stop.log").is_empty());

    // The turn finishes undisturbed; then the answer is `busy`.
    std::fs::remove_file(lab.dir.join("fake/hold")).unwrap();
    let mut turned = false;
    loop {
        match lab.recv().await {
            r @ Report::Busy { .. } => {
                lab.r.report(r).await;
                break;
            }
            Report::ParkReady { .. } => panic!("parked after a turn it hadn't seen"),
            r => {
                turned |= matches!(r, Report::Turn { .. });
                lab.r.report(r).await;
            }
        }
    }
    assert!(turned, "the turn didn't end before busy");
    assert!(lab.r.asking.is_empty());
    assert_eq!(lab.status(&vm), Status::Active);
    assert!(lab.lines("stop.log").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_in_the_handshake_wakes_the_agent_right_after_it_is_parked() {
    let mut lab = Lab::with("race", 60, false, SHORT, 3).await;
    let mut rx = lab.r.events.subscribe();
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.r.clock.advance(Duration::from_secs(2));
    lab.r.parking_pass();
    // park-ready arrives; regisseur hasn't acted on it yet.
    let ready = loop {
        match lab.recv().await {
            r @ Report::ParkReady { .. } => break r,
            r => lab.r.report(r).await,
        }
    };
    // The message comes now: regisseur reads it, and hasn't acted on that either.
    lab.deliver(&vm, "01N00000000000000000000001");
    let needed = loop {
        match lab.recv().await {
            r @ Report::Inbox { .. } => break r,
            r => lab.r.report(r).await,
        }
    };
    assert!(
        lab.fake("prompts/2").is_empty(),
        "a turn started while parking"
    );
    lab.r.report(ready).await;
    assert_eq!(lab.status(&vm), Status::Parked);
    lab.r.report(needed).await;
    lab.r.pass().await;

    // Woken: started, credentials, attached, active, and the turn has the message.
    assert_eq!(lab.status(&vm), Status::Active);
    assert_eq!(lab.lines("start.log").len(), 1);
    assert!(lab.lines("start.log")[0].starts_with(&format!("start {vm} api.anthropic.com@claude")));
    assert!(lab.fake("creds.log").lines().last().unwrap().contains(&vm));
    assert!(lab.dir.join("fake/attach").read_dir().unwrap().count() >= 2);
    let es = events(&mut rx);
    assert_eq!(count(&es, "agent.parked"), 1);
    assert_eq!(count(&es, "agent.woken"), 1);
    lab.until_turn().await;
    let prompt = lab.fake("prompts/2");
    assert!(
        prompt.contains("note 01N00000000000000000000001"),
        "{prompt}"
    );
    assert!(lab.r.agents[&vm].woken_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_with_no_free_slot_stays_parked_quietly_and_goes_before_a_queued_ticket() {
    let mut lab = Lab::with("noslot", 60, false, LONG, 1).await;
    let mut rx = lab.r.events.subscribe();
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    // Its slot goes to another ticket; a third waits in the queue.
    let b = lab.worker("w-2").await;
    lab.write("w-3", "worker", "queued").await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-3"), State::Queued);

    lab.message(&a, "01N00000000000000000000001").await;
    events(&mut rx);
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.status(&a), Status::Parked, "woken without a slot");
    assert!(lab.lines("start.log").is_empty());
    let es = events(&mut rx);
    assert_eq!(count(&es, "error"), 0, "{es:?}");
    // The message is still there, for later.
    assert_eq!(lab.r.agents[&a].pending.len(), 1);

    // w-2 ends: its slot goes to the wake, not to w-3.
    let s = lab
        .ask(json!({"op": "stop", "ticket": "w-2", "via": "viewer"}))
        .await;
    assert_eq!(s["ok"], true, "{s}");
    lab.r.pass().await;
    lab.r.pass().await;
    assert!(!lab.r.agents.contains_key(&b));
    assert_eq!(lab.status(&a), Status::Active);
    assert_eq!(lab.state("w-3"), State::Queued);
    assert_eq!(lab.r.running(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn with_every_slot_running_the_longest_idle_agent_is_parked_to_make_room() {
    let mut lab = Lab::with("room", 60, false, LONG, 2).await;
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    let b = lab.worker("w-2").await;
    lab.until_turn().await;
    // b's turn ended 100 seconds ago, c's 50.
    lab.r.clock.advance(Duration::from_secs(50));
    let c = lab.worker("w-3").await;
    lab.until_turn().await;
    lab.r.clock.advance(Duration::from_secs(50));

    lab.message(&a, "01N00000000000000000000001").await;
    lab.r.pass().await;
    // It asked b, the one idle longest, and waits for its answer.
    assert_eq!(
        lab.r.asking.get(&b).map(String::as_str),
        Some("making-room")
    );
    assert!(!lab.r.asking.contains_key(&c));
    lab.until(|r| matches!(r, Report::ParkReady { .. })).await;
    assert_eq!(lab.status(&b), Status::Parked);
    assert_eq!(
        lab.r.agents[&b].parked_reason.as_deref(),
        Some("making-room")
    );
    lab.r.pass().await;
    assert_eq!(lab.status(&a), Status::Active);
    assert_eq!(lab.status(&c), Status::Active);
    assert_eq!(lab.r.running(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_parked_to_make_room_when_none_qualifies() {
    let mut lab = Lab::with("noroom", 60, false, LONG, 2).await;
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    let b = lab.worker("w-2").await;
    lab.until_turn().await;
    let c = lab.worker("w-3").await;
    lab.until_turn().await;
    // b was woken a minute ago; c is in a turn.
    lab.r.agents.get_mut(&b).unwrap().woken_at = Some(lab.r.clock.epoch());
    lab.r.clock.advance(Duration::from_secs(60));
    lab.r.agents.get_mut(&c).unwrap().in_turn = true;
    lab.message(&a, "01N00000000000000000000001").await;
    lab.r.pass().await;
    assert!(lab.r.asking.is_empty());
    assert_eq!(lab.status(&a), Status::Parked);
    assert_eq!(lab.status(&b), Status::Active);
    assert_eq!(lab.status(&c), Status::Active);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_that_keeps_failing_is_shown_and_tried_again_until_it_wakes() {
    let mut lab = Lab::with("fail", 60, false, LONG, 1).await;
    let mut rx = lab.r.events.subscribe();
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    std::fs::write(lab.dir.join("fake/fail-start"), "").unwrap();
    lab.message(&a, "01N00000000000000000000001").await;

    for n in 1..=4 {
        lab.r.pass().await;
        assert_eq!(lab.lines("start.log").len(), n);
        assert_eq!(lab.status(&a), Status::Parked);
        // Backing off: not again at once.
        lab.r.pass().await;
        assert_eq!(lab.lines("start.log").len(), n);
        let t = lab.r.wake_tries.get_mut(&a).unwrap();
        assert_eq!(t.0, n as u32);
        if n >= 3 {
            // After the third, every few minutes.
            assert!(t.1 > lab.r.clock.instant() + Duration::from_secs(WAKE_RETRY - 5));
        }
        // Its next try is due.
        lab.r.clock.advance(Duration::from_secs(WAKE_RETRY));
    }
    // Not blocked: shown, once, and the ticket goes on.
    assert_eq!(lab.state("w-1"), State::InFlight);
    let es = events(&mut rx);
    assert_eq!(count(&es, "agent.wake-failing"), 1);
    assert_eq!(count(&es, "agent.blocked"), 0);
    let ls = lab.r.listing(Some("w-1")).pop().unwrap();
    let failing = &ls["agents"][0]["wake_failing"];
    assert!(
        failing["error"].as_str().unwrap().contains("start failed"),
        "{ls}"
    );
    assert!(failing["since"].is_string(), "{ls}");
    // It holds back no queued ticket: the slot is free for the next one.
    assert_eq!(lab.r.running(), 0);
    let b = lab.worker("w-2").await;
    assert_eq!(lab.status(&b), Status::Active);

    // barre is back, and the slot frees: it wakes, with its message.
    std::fs::remove_file(lab.dir.join("fake/fail-start")).unwrap();
    // Its next try is due (a few minutes on).
    lab.r.clock.advance(Duration::from_secs(WAKE_RETRY));
    lab.r
        .ask(&json!({"op": "stop", "ticket": "w-2", "via": "viewer"}))
        .await;
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.status(&a), Status::Active);
    let es = events(&mut rx);
    let woken = es.iter().find(|e| e["event"] == "agent.woken").unwrap();
    assert!(woken["failing_since"].is_string(), "{woken}");
    assert!(lab.r.wake_failing.is_empty());
    let ls = lab.r.listing(Some("w-1")).pop().unwrap();
    assert!(ls["agents"][0]["wake_failing"].is_null(), "{ls}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_error_every_pass_is_said_once_in_a_while() {
    let lab = Lab::with("quiet", 60, false, LONG, 1).await;
    let mut rx = lab.r.events.subscribe();
    for _ in 0..5 {
        lab.r
            .event(json!({"event": "error", "ticket": "t", "error": "it broke"}));
    }
    lab.r
        .event(json!({"event": "error", "ticket": "t", "error": "it broke otherwise"}));
    lab.r
        .event(json!({"event": "error", "ticket": "u", "error": "it broke"}));
    assert_eq!(count(&events(&mut rx), "error"), 3);
}

/// The host rebooted: these VMs are stopped, and jete says so.
fn rebooted(lab: &Lab, vms: &[&String]) {
    std::fs::write(lab.dir.join("fake/vms"), "").unwrap();
    let all: String = vms.iter().map(|v| format!("{v}\n")).collect();
    std::fs::write(lab.dir.join("fake/stopped"), all).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_reboot_an_active_agent_is_woken_not_blocked_and_gets_its_messages() {
    let mut lab = Lab::with("reboot", 60, false, "", 3).await;
    let mut rx = lab.r.events.subscribe();
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    rebooted(&lab, &[&vm]);
    lab.r.pass().await;
    // Parked as `host-restart`, and woken at once (mime lost it in the
    // reboot: only a running VM can be attached again).
    let es = events(&mut rx);
    let parked = es.iter().find(|e| e["event"] == "agent.parked").unwrap();
    assert_eq!(parked["reason"], "host-restart");
    assert_eq!(count(&es, "agent.woken"), 1);
    assert_eq!(lab.status(&vm), Status::Active);
    assert_eq!(lab.state("w-1"), State::InFlight);
    assert_eq!(lab.lines("start.log").len(), 1);
    assert!(lab.dir.join("fake/attach").read_dir().unwrap().count() >= 2);
    // Its runner is back and takes what arrives.
    lab.deliver(&vm, "01N00000000000000000000001");
    lab.until_turn().await;
    assert!(lab.fake("prompts/2").contains("note 01N"));
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_reboot_an_agent_whose_turn_was_cut_short_is_told_so() {
    let mut lab = Lab::with("cut", 60, false, "", 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.r.agents.get_mut(&vm).unwrap().in_turn = true;
    lab.r.save(&vm);
    rebooted(&lab, &[&vm]);
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Active);
    lab.until_turn().await;
    assert!(
        lab.fake("prompts/2").contains("last turn was cut short"),
        "{}",
        lab.fake("prompts/2")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_reboot_there_are_more_agents_than_slots_and_the_rest_wake_as_slots_free() {
    let mut lab = Lab::with("reboot-slots", 60, false, LONG, 2).await;
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    let b = lab.worker("w-2").await;
    lab.until_turn().await;
    let c = lab.worker("w-3").await;
    lab.until_turn().await;
    // a was parked before the host booted; b and c were running.
    lab.r.clock.advance(Duration::from_secs(1));
    lab.r.clock.reboot();
    rebooted(&lab, &[&a, &b, &c]);
    lab.r.pass().await;
    lab.r.pass().await;
    // Two slots: the first two are woken, the third waits, parked.
    assert_eq!(lab.r.running(), 2);
    assert_eq!(lab.status(&a), Status::Active);
    assert_eq!(lab.status(&b), Status::Active);
    assert_eq!(lab.status(&c), Status::Parked);
    assert_eq!(
        lab.r.agents[&c].parked_reason.as_deref(),
        Some("host-restart")
    );
    assert_eq!(lab.state("w-3"), State::InFlight);
    // A slot frees: the third wakes.
    let s = lab
        .ask(json!({"op": "stop", "ticket": "w-1", "via": "viewer"}))
        .await;
    assert_eq!(s["ok"], true, "{s}");
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.status(&c), Status::Active);
    assert_eq!(lab.r.running(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parked_agent_is_woken_after_a_reboot_only_if_it_was_parked_before_the_boot() {
    let mut lab = Lab::with("boot", 60, false, LONG, 3).await;
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    // Parked after the host booted: a regisseur restart only, left alone.
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.status(&a), Status::Parked);
    assert!(lab.lines("start.log").is_empty());
    // Parked before it booted: woken, so mime knows it again.
    lab.r.clock.advance(Duration::from_secs(1));
    lab.r.clock.reboot();
    lab.r.pass().await;
    assert_eq!(lab.status(&a), Status::Active);
    assert_eq!(lab.lines("start.log").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parked_agent_whose_vm_is_stopped_is_left_as_recorded() {
    let mut lab = Lab::with("asrecorded", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    let before = lab.r.agents[&vm].clone();
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.r.agents[&vm], before);
    assert_eq!(lab.state("w-1"), State::InFlight);
    assert_eq!(lab.lines("stop.log").len(), 1);
    assert!(lab.lines("start.log").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parked_agent_whose_vm_runs_is_stopped_again_or_woken_if_a_message_waits() {
    // A wake cut short, no message: parked again.
    let mut lab = Lab::with("running", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    std::fs::write(lab.dir.join("fake/vms"), format!("{vm}\n")).unwrap();
    std::fs::write(lab.dir.join("fake/stopped"), "").unwrap();
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Parked);
    assert_eq!(lab.lines("stop.log").len(), 2);
    assert_eq!(lab.lines("stopped"), std::slice::from_ref(&vm));

    // The same, with a message waiting: the wake is finished.
    std::fs::write(lab.dir.join("fake/vms"), format!("{vm}\n")).unwrap();
    std::fs::write(lab.dir.join("fake/stopped"), "").unwrap();
    lab.message(&vm, "01N00000000000000000000001").await;
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Active);
    assert_eq!(lab.lines("start.log").len(), 1);
    assert_eq!(lab.lines("vms"), std::slice::from_ref(&vm));
    assert!(lab.lines("stopped").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_whose_vm_is_gone_is_blocked_as_today_parked_or_not() {
    let mut lab = Lab::with("gone", 60, false, LONG, 3).await;
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    let b = lab.worker("w-2").await;
    lab.until_turn().await;
    std::fs::write(lab.dir.join("fake/vms"), "").unwrap();
    std::fs::write(lab.dir.join("fake/stopped"), "").unwrap();
    lab.r.pass().await;
    lab.r.pass().await;
    for (vm, ticket) in [(&a, "w-1"), (&b, "w-2")] {
        let Status::Blocked { kind, .. } = lab.status(vm) else {
            panic!("{ticket}: {:?}", lab.status(vm));
        };
        assert_eq!(kind, "vm-gone");
        assert_eq!(lab.state(ticket), State::Blocked);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn below_the_disk_floor_nothing_is_parked_and_it_says_so_once() {
    let mut lab = Lab::with("disk", 60, false, SHORT, 3).await;
    let mut rx = lab.r.events.subscribe();
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.r.min_free = u64::MAX;
    lab.r.clock.advance(Duration::from_secs(2));
    lab.r.pass().await;
    lab.r.pass().await;
    assert!(lab.r.asking.is_empty());
    assert_eq!(lab.status(&vm), Status::Active);
    assert!(lab.lines("stop.log").is_empty());
    let es = events(&mut rx);
    let skipped: Vec<&Value> = es
        .iter()
        .filter(|e| e["event"] == "parking.skipped")
        .collect();
    assert_eq!(skipped.len(), 1, "{es:?}");
    assert_eq!(skipped[0]["vm"], vm.as_str());
    assert_eq!(skipped[0]["ticket"], "w-1");
    assert!(
        skipped[0]["reason"].as_str().unwrap().contains("floor"),
        "{}",
        skipped[0]
    );
    // With room again, it parks.
    lab.r.min_free = 0;
    lab.r.pass().await;
    lab.until(|r| matches!(r, Report::ParkReady { .. })).await;
    assert_eq!(lab.status(&vm), Status::Parked);
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_the_policy_leaves_parked_agents_waking_on_messages() {
    let mut lab = Lab::with("nopolicy", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    // The instance changes: no policy at all.
    let inst = instance(&lab.dir.join("instance"), 60, false, "", 3).unwrap();
    assert!(!inst.roles["worker"].parking.any());
    lab.r.instance = Some(inst);
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Parked);
    lab.message(&vm, "01N00000000000000000000001").await;
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Active);
    lab.until_turn().await;
    assert!(lab.fake("prompts/2").contains("note 01N"));
}

#[tokio::test(flavor = "multi_thread")]
async fn slots_count_running_agents_and_an_ended_ticket_removes_a_parked_vm() {
    let mut lab = Lab::with("slots", 60, false, LONG, 2).await;
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    let b = lab.worker("w-2").await;
    lab.until_turn().await;
    let ls = lab.ask(json!({"op": "ls"})).await;
    // `slots.hosts` is new: one entry for the one host.
    assert_eq!(ls["slots"]["hosts"].as_array().unwrap().len(), 1);
    assert_eq!(ls["slots"]["hosts"][0]["max"], Value::Null);
    assert_eq!(ls["slots"]["hosts"][0]["reachable"], true);
    assert_eq!(ls["slots"]["max"], 2);
    assert_eq!(ls["slots"]["used"], 2);
    assert_eq!(ls["slots"]["parked"], 0);
    lab.park(&a).await;
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["slots"]["used"], 1);
    assert_eq!(ls["slots"]["parked"], 1);
    let t = ls["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "w-1")
        .unwrap();
    assert_eq!(t["agents"][0]["status"], "parked");
    assert_eq!(t["agents"][0]["parked_reason"], "in-flight");
    assert!(t["agents"][0]["parked_since"].is_string());
    // A queued ticket starts in the freed slot (max 2, one running).
    lab.write("w-3", "worker", "queued").await;
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-3"), State::InFlight);

    // The ticket ends: its parked VM is removed.
    let s = lab
        .ask(json!({"op": "stop", "ticket": "w-1", "via": "viewer"}))
        .await;
    assert_eq!(s["ok"], true, "{s}");
    lab.r.pass().await;
    assert!(!lab.r.agents.contains_key(&a));
    assert!(lab.lines("rm.log").contains(&a));
    assert!(lab.lines("stopped").is_empty());
    assert!(lab.r.agents.contains_key(&b));
}

// ---- A parked agent in review, when main moves ----

impl Lab {
    /// Puts w-1 in review with an open pull request, and moves main.
    fn in_review_and_main_moved(&mut self, vm: &str) {
        let repo = self.r.agents[vm].repo.clone();
        if let Some(Ok(t)) = self.r.tickets.get_mut("w-1") {
            t.state = State::Review;
        }
        self.r.pulls.insert(
            "w-1".into(),
            Some(Pull {
                url: "https://github.com/o/r/pull/1".into(),
                number: 1,
                open: true,
                merged: false,
                head: "abc".into(),
                author: "example-worker[bot]".into(),
            }),
        );
        self.r.bots.insert("example-worker".into(), 1);
        self.r.heads.insert(repo, "0123456789abcdef".into());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parked_agent_behind_main_is_woken_brought_up_and_parked_again() {
    let mut lab = Lab::with("up-to-main", 60, false, LONG, 3).await;
    let mut rx = lab.r.events.subscribe();
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    lab.in_review_and_main_moved(&vm);

    // Never run in its stopped VM: woken for it, first.
    lab.r.rules().await;
    assert!(lab.lines("update.log").is_empty());
    assert!(lab.r.wakes.contains(&vm));
    lab.r.wakes().await;
    assert_eq!(lab.status(&vm), Status::Active);
    lab.r.rules().await;
    assert_eq!(lab.lines("update.log"), std::slice::from_ref(&vm));
    assert_eq!(lab.r.agents[&vm].main.as_deref(), Some("0123456789abcdef"));

    // Nothing came of it: parked again at once, not after its policy's hour.
    lab.until(|r| matches!(r, Report::ParkReady { .. })).await;
    assert_eq!(lab.status(&vm), Status::Parked);
    assert_eq!(lab.r.agents[&vm].parked_reason.as_deref(), Some("review"));
    assert!(lab.r.woken_for.is_empty());
    let es = events(&mut rx);
    assert_eq!(count(&es, "error"), 0, "{es:?}");
    let woken = es.iter().find(|e| e["event"] == "agent.woken").unwrap();
    assert_eq!(woken["for"], "main moved");
    // Up to main now: not woken again.
    lab.r.rules().await;
    assert!(!lab.r.wakes.contains(&vm));
    // No turn was spent on it.
    assert_eq!(lab.r.agents[&vm].turns, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parked_agent_whose_branch_conflicts_with_main_is_woken_and_told() {
    let mut lab = Lab::with("up-conflict", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    lab.in_review_and_main_moved(&vm);
    std::fs::write(lab.dir.join("fake/conflict"), "").unwrap();

    lab.r.rules().await;
    lab.r.wakes().await;
    lab.r.rules().await;
    // Told, and in flight again to fix it: not parked again.
    let sent = lab.sent("conflict");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, vm);
    assert_eq!(lab.state("w-1"), State::InFlight);
    assert!(lab.r.woken_for.is_empty());
    assert!(!lab.r.asking.contains_key(&vm));
    assert_eq!(lab.status(&vm), Status::Active);
}

#[tokio::test(flavor = "multi_thread")]
async fn bringing_a_branch_up_waits_for_a_free_slot_and_makes_no_room() {
    let mut lab = Lab::with("up-wait", 60, false, LONG, 1).await;
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    // w-2 is between turns, so it could be parked to make room.
    lab.worker("w-2").await;
    lab.until_turn().await;
    lab.in_review_and_main_moved(&a);

    lab.r.rules().await;
    lab.r.wakes().await;
    // w-2 holds the only slot: not parked for this, and a stays parked.
    assert!(lab.r.asking.is_empty());
    assert_eq!(lab.status(&a), Status::Parked);
    assert!(lab.r.wakes.contains(&a));
    // It doesn't count as a wake holding the slot for the queue either way;
    // once w-2 ends, it wakes.
    lab.r
        .ask(&json!({"op": "stop", "ticket": "w-2", "via": "viewer"}))
        .await;
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.lines("update.log"), std::slice::from_ref(&a));
}

// ---- A turn cut short is redone with what it was for ----

impl Lab {
    /// Regisseur stops while a turn runs: the turn is killed, its runner gone.
    async fn cut_the_turn(&mut self, vm: &str) {
        self.until(|r| matches!(r, Report::Progress(p) if p.in_turn))
            .await;
        for _ in 0..100 {
            if !self.fake("prompts/1").is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.r.stop_runner(vm);
        tokio::time::sleep(Duration::from_millis(500)).await;
        while let Ok(rep) = self.reports.try_recv() {
            self.r.report(rep).await;
        }
        assert!(self.r.agents[vm].in_turn);
        std::fs::remove_file(self.dir.join("fake/hold")).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_turn_cut_short_is_redone_with_the_preamble_and_its_task() {
    let mut lab = Lab::with("cut-first", 60, false, LONG, 3).await;
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    let vm = lab.worker("w-1").await;
    lab.cut_the_turn(&vm).await;
    assert_eq!(lab.r.agents[&vm].session, None);
    assert_eq!(lab.r.agents[&vm].turn_messages.len(), 1);
    let first = lab.fake("prompts/1");
    let mut rx = lab.r.events.subscribe();
    lab.r.pass().await;
    lab.until_turn().await;
    // The redone turn is said to start, once, with what it's for.
    let es = events(&mut rx);
    let started: Vec<&Value> = es.iter().filter(|e| e["event"] == "turn.started").collect();
    assert_eq!(started.len(), 1, "{es:?}");
    assert_eq!(started[0]["redo"], true);
    assert_eq!(started[0]["turn"], 1);
    assert_eq!(started[0]["for"], json!(["task"]));
    let redo = lab.fake("prompts/2");
    assert!(redo.contains("last turn was cut short"), "{redo}");
    assert!(redo.contains("It was for these messages"), "{redo}");
    assert!(redo.contains("Do it."), "{redo}");
    // The preamble, as the first turn had it.
    let preamble = first.split("\n\n").next().unwrap();
    assert!(redo.contains(preamble), "{redo}");
    assert!(!lab.fake("argv-2").contains("--resume"));
    // Nothing sent twice to mime; the ended turn keeps nothing.
    assert_eq!(lab.sent("task").len(), 1);
    assert!(lab.r.agents[&vm].turn_messages.is_empty());
    assert!(!lab.r.agents[&vm].in_turn);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_turn_cut_short_is_redone_with_its_messages_and_resumes_the_session() {
    let mut lab = Lab::with("cut-later", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.r.agents[&vm].session.as_deref(), Some("s-1"));
    assert!(lab.r.agents[&vm].turn_messages.is_empty());
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    lab.deliver(&vm, "01N00000000000000000000001");
    // The second turn is the one cut.
    lab.until(|r| matches!(r, Report::Progress(p) if p.in_turn))
        .await;
    for _ in 0..100 {
        if !lab.fake("prompts/2").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    lab.r.stop_runner(&vm);
    tokio::time::sleep(Duration::from_millis(500)).await;
    while let Ok(rep) = lab.reports.try_recv() {
        lab.r.report(rep).await;
    }
    std::fs::remove_file(lab.dir.join("fake/hold")).unwrap();
    assert!(lab.r.agents[&vm].in_turn);
    let sent_before = lab.sent("task").len();
    lab.r.pass().await;
    lab.until_turn().await;
    let redo = lab.fake("prompts/3");
    assert!(redo.contains("last turn was cut short"), "{redo}");
    assert!(redo.contains("note 01N"), "{redo}");
    assert!(
        !redo.contains("You are"),
        "no preamble when resumed: {redo}"
    );
    let argv = lab.fake("argv-3");
    assert!(argv.contains("--resume s-1"), "{argv}");
    assert_eq!(lab.sent("task").len(), sent_before);
    assert!(lab.r.agents[&vm].turn_messages.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_turn_that_printed_no_result_is_redone_with_its_task() {
    let mut lab = Lab::with("fail-first", 60, false, LONG, 3).await;
    std::fs::write(lab.dir.join("fake/badout-once"), "").unwrap();
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.until_turn().await;
    let first = lab.fake("prompts/1");
    let redo = lab.fake("prompts/2");
    assert!(redo.contains("ended with an error"), "{redo}");
    assert!(redo.contains("Do it."), "the task: {redo}");
    let preamble = first.split("\n\n").next().unwrap();
    assert!(redo.contains(preamble), "{redo}");
    assert!(!lab.fake("argv-2").contains("--resume"));
    assert_eq!(lab.r.agents[&vm].session.as_deref(), Some("s-1"));
    assert!(lab.r.agents[&vm].turn_messages.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_failed_turn_resumes_its_session_without_the_task_again() {
    let mut lab = Lab::with("fail-later", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.r.agents[&vm].session.as_deref(), Some("s-1"));
    std::fs::write(lab.dir.join("fake/badout-once"), "").unwrap();
    lab.deliver(&vm, "01N00000000000000000000001");
    lab.until_turn().await;
    lab.until_turn().await;
    let redo = lab.fake("prompts/3");
    assert!(redo.contains("ended with an error"), "{redo}");
    assert!(redo.contains("Carry on with your task."), "{redo}");
    assert!(!redo.contains("Do it."), "{redo}");
    assert!(lab.fake("argv-3").contains("--resume s-1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parked_agent_cut_short_wakes_and_redoes_its_messages() {
    let mut lab = Lab::with("cut-parked", 60, false, "", 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    {
        let a = lab.r.agents.get_mut(&vm).unwrap();
        a.in_turn = true;
        a.turn_messages =
            vec![serde_json::from_str(note("01N00000000000000000000009").trim()).unwrap()];
    }
    lab.r.save(&vm);
    rebooted(&lab, &[&vm]);
    lab.r.pass().await;
    lab.until_turn().await;
    let redo = lab.fake("prompts/2");
    assert!(redo.contains("It was for these messages"), "{redo}");
    assert!(redo.contains("note 01N"), "{redo}");
    assert!(lab.fake("argv-2").contains("--resume s-1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_blocked_mid_turn_is_in_no_turn_once_the_runner_has_reported() {
    let mut lab = Lab::with("block-mid", 60, false, LONG, 3).await;
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    let vm = lab.worker("w-1").await;
    lab.until(|r| matches!(r, Report::Progress(p) if p.in_turn))
        .await;
    lab.r.block(&vm, "other", "the human blocked it".into());
    tokio::time::sleep(Duration::from_millis(500)).await;
    while let Ok(rep) = lab.reports.try_recv() {
        lab.r.report(rep).await;
    }
    let a = &lab.r.agents[&vm];
    assert!(matches!(a.status, Status::Blocked { .. }));
    assert!(!a.in_turn);
    assert!(a.turn_messages.is_empty());
    std::fs::remove_file(lab.dir.join("fake/hold")).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn waking_a_parked_agent_copies_no_skills() {
    let mut lab = Lab::with("skills-wake", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.lines("skills.log").len(), 1, "copied at spawn");
    lab.park(&vm).await;
    lab.message(&vm, "01N00000000000000000000001").await;
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Active);
    assert_eq!(lab.lines("start.log").len(), 1, "it was woken");
    assert_eq!(
        lab.lines("skills.log").len(),
        1,
        "{}",
        lab.fake("skills.log")
    );
}

// ---- A ready-for-review counts by message id ----

const REVIEW_POLICY: &str = "\n[roles.worker.parking]\nreview = \"1s\"\n\
    \n[[regisseur.rules]]\non = \"review.submitted\"\ndo = \"send-review\"\n";
pub(super) const PR: &str = "https://github.com/o/r/pull/1";

pub(super) fn ready(id: &str) -> Value {
    json!({"id": id, "from": "worker:v", "type": "ready-for-review",
        "body": {"pull_request": PR, "head": "abc"}})
}

impl Lab {
    /// A worker whose ticket is in review, its pull request at `abc`.
    pub(super) async fn in_review(&mut self) -> String {
        let vm = self.worker("w-1").await;
        let mut ready = ready("01A00000000000000000000001");
        ready["from"] = json!(format!("worker:{vm}"));
        self.r.gh.fake.as_mut().unwrap().pulls = vec![self.pull()];
        self.r.bus(vec![ready]).await;
        self.r.pass().await;
        assert_eq!(self.state("w-1"), State::Review);
        vm
    }

    pub(super) fn pull(&self) -> crate::github::Pull {
        crate::github::Pull {
            url: PR.into(),
            number: 1,
            open: true,
            merged: false,
            head: "abc".into(),
            author: "example-worker[bot]".into(),
        }
    }

    pub(super) fn commits(&self) -> usize {
        let out = Command::new("git")
            .current_dir(self.dir.join("work"))
            .args(["rev-list", "--count", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
    }

    pub(super) fn review(&mut self, id: u64) {
        self.r.reviews.insert(
            "w-1".into(),
            vec![crate::github::Review {
                id,
                url: format!("{PR}#r{id}"),
                author: "someone".into(),
                state: "COMMENTED".into(),
            }],
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ready_in_review_is_checked_changes_no_state_and_parks_the_agent_when_due() {
    let mut lab = Lab::with("ready-in-review", 60, false, REVIEW_POLICY, 3).await;
    let vm = lab.in_review().await;
    let commits = lab.commits();
    let mut ready = ready("01A00000000000000000000002");
    ready["from"] = json!(format!("worker:{vm}"));
    lab.r.bus(vec![ready]).await;
    assert!(lab.r.agents[&vm].ready_counts());
    lab.r.pass().await;
    let a = &lab.r.agents[&vm];
    assert_eq!(a.checked.as_deref(), Some("01A00000000000000000000002"));
    assert!(a.ready.is_none());
    assert_eq!(lab.state("w-1"), State::Review);
    assert_eq!(lab.commits(), commits, "no ticket.state commit");
    assert!(lab.sent("not-ready").is_empty());

    // Checked, so nothing holds it: due once the policy's time has passed
    // since its last turn ended.
    lab.until_turn().await;
    lab.r.clock.advance(Duration::from_secs(5));
    lab.r.agents.get_mut(&vm).unwrap().in_turn = false;
    lab.r.pass().await;
    assert_eq!(lab.r.asking.get(&vm).map(String::as_str), Some("review"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ready_overtaken_by_a_review_is_ignored_and_the_next_one_moves_the_ticket() {
    let mut lab = Lab::with("ready-overtaken", 60, false, REVIEW_POLICY, 3).await;
    let vm = lab.in_review().await;
    let mut late = ready("01A00000000000000000000002");
    late["from"] = json!(format!("worker:{vm}"));
    lab.r.bus(vec![late]).await;
    // A review is sent before the second ready is checked.
    lab.review(7);
    lab.r.rules().await;
    assert_eq!(lab.state("w-1"), State::InFlight);
    let sent = lab.r.agents[&vm].review_sent.clone().unwrap();
    assert!(sent.as_str() > "01A00000000000000000000002");
    assert!(!lab.r.agents[&vm].ready_counts());
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-1"), State::InFlight, "not moved back");
    assert!(lab.r.agents[&vm].checked.as_deref() != Some("01A00000000000000000000002"));

    // The agent's own answer to the review counts.
    let mut next = ready("01Z00000000000000000000003");
    next["from"] = json!(format!("worker:{vm}"));
    lab.r.bus(vec![next]).await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-1"), State::Review);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_ending_in_flight_with_only_an_overtaken_ready_is_nudged() {
    let mut lab = Lab::with("ready-nudge", 60, false, REVIEW_POLICY, 3).await;
    let vm = lab.in_review().await;
    let mut late = ready("01A00000000000000000000002");
    late["from"] = json!(format!("worker:{vm}"));
    lab.r.bus(vec![late]).await;
    lab.review(7);
    lab.r.rules().await;
    assert_eq!(lab.state("w-1"), State::InFlight);
    lab.until_turn().await;
    lab.r.pass().await;
    assert!(
        lab.r.agents[&vm].nudges > 0 || lab.r.agents[&vm].turns > 0,
        "the turn ended"
    );
    assert!(lab.r.agents[&vm].nudges > 0, "nudged");
}

const N1: &str = "01N00000000000000000000001";
const N2: &str = "01N00000000000000000000002";

fn pending_ids(lab: &Lab, vm: &str) -> Vec<String> {
    lab.r.agents[vm]
        .pending
        .iter()
        .filter_map(|m| m["id"].as_str().map(String::from))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_running_agent_becomes_its_next_turn() {
    let mut lab = Lab::with("inbox-running", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.deliver(&vm, N1);
    lab.read(&vm).await;
    // Saved before it was acknowledged, and regisseur's record is the one
    // that has it.
    assert_eq!(pending_ids(&lab, &vm), [N1]);
    let saved = lab.r.store.agents().unwrap();
    assert_eq!(saved[&vm].pending.len(), 1);
    lab.until_turn().await;
    let prompt = lab.fake("prompts/2");
    assert!(prompt.contains(&format!("note {N1}")), "{prompt}");
    // Taken by the turn: out of pending, and seen.
    assert!(pending_ids(&lab, &vm).is_empty());
    assert_eq!(lab.r.agents[&vm].seen.as_deref(), Some(N1));
    assert!(lab.r.agents[&vm].turn_messages.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_parked_agent_wakes_it_and_two_arrive_in_one_turn() {
    let mut lab = Lab::with("inbox-parked", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    lab.deliver(&vm, N1);
    lab.deliver(&vm, N2);
    lab.read(&vm).await;
    if pending_ids(&lab, &vm).len() < 2 {
        lab.read(&vm).await;
    }
    assert_eq!(pending_ids(&lab, &vm), [N1, N2]);
    assert!(lab.fake("prompts/2").is_empty());
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Active);
    lab.until_turn().await;
    let prompt = lab.fake("prompts/2");
    assert!(prompt.contains(&format!("note {N1}")), "{prompt}");
    assert!(prompt.contains(&format!("note {N2}")), "{prompt}");
    assert!(lab.fake("prompts/3").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_arriving_mid_turn_is_the_turn_after() {
    let mut lab = Lab::with("inbox-mid", 60, false, LONG, 3).await;
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    let vm = lab.worker("w-1").await;
    lab.until(|r| matches!(r, Report::Progress(p) if p.in_turn))
        .await;
    for _ in 0..100 {
        if !lab.fake("prompts/1").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    lab.deliver(&vm, N1);
    lab.read(&vm).await;
    assert_eq!(pending_ids(&lab, &vm), [N1]);
    assert!(lab.fake("prompts/2").is_empty(), "it interrupted the turn");
    std::fs::remove_file(lab.dir.join("fake/hold")).unwrap();
    lab.until_turn().await;
    lab.until_turn().await;
    assert!(lab.fake("prompts/1").contains("task"));
    let second = lab.fake("prompts/2");
    assert!(second.contains(&format!("note {N1}")), "{second}");
    assert!(!second.contains("From system, task"), "{second}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposed_alone_neither_wakes_nor_starts_a_turn() {
    let mut lab = Lab::with("inbox-proposed", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    // Running: held, no turn.
    lab.deliver_as(&vm, N1, "proposed");
    lab.read(&vm).await;
    lab.r.pass().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        lab.fake("prompts/2").is_empty(),
        "a proposed started a turn"
    );
    assert_eq!(pending_ids(&lab, &vm), [N1]);

    // Parked: not woken.
    lab.park(&vm).await;
    lab.deliver_as(&vm, N2, "proposed");
    lab.read(&vm).await;
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Parked);
    assert!(lab.lines("start.log").is_empty());
    assert_eq!(pending_ids(&lab, &vm), [N1, N2]);

    // Something else arrives: it wakes, and the proposed ride with it.
    lab.deliver_as(&vm, "01N00000000000000000000003", "note");
    lab.read(&vm).await;
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Active);
    lab.until_turn().await;
    let p = lab.fake("prompts/2");
    assert!(
        p.contains(&format!("proposed {N1}")) && p.contains("note 01N0"),
        "{p}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_acknowledged_only_after_it_is_saved_and_read_twice_it_is_taken_once() {
    let mut lab = Lab::with("inbox-ack", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    // Running with a held turn would race; park it so nothing takes the message.
    lab.park(&vm).await;
    lab.deliver(&vm, N1);
    // Nothing acknowledges what isn't handled (and saved) yet.
    let rep = loop {
        match lab.recv().await {
            r if matches!(&r, Report::Inbox { vm: v, .. } if *v == vm) => break r,
            r => lab.r.report(r).await,
        }
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!lab.fake("ack.log").contains(N1), "acknowledged unsaved");
    // The crash: regisseur dies here, the message is read again. Same read
    // again in the next life: skipped by its place, not added twice.
    let Report::Inbox { wait_id, .. } = &rep else {
        unreachable!()
    };
    let wait_id = *wait_id;
    let again = Report::Inbox {
        vm: vm.clone(),
        wait_id,
        result: Ok(lab.r.agents[&vm].pending.clone()),
    };
    lab.r.report(rep).await;
    assert_eq!(pending_ids(&lab, &vm), [N1]);
    assert_eq!(lab.r.store.agents().unwrap()[&vm].pending.len(), 1);
    // The read repeats under a new wait, as after a restart.
    let wait_id = lab.r.inboxes[&vm].wait_id;
    let Report::Inbox { vm: v, result, .. } = again else {
        unreachable!()
    };
    lab.r
        .report(Report::Inbox {
            vm: v,
            wait_id,
            result,
        })
        .await;
    assert_eq!(pending_ids(&lab, &vm), [N1]);
    // Acknowledged once saved, up to the last it read.
    for _ in 0..100 {
        if lab.fake("ack.log").contains(N1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(lab.fake("ack.log").contains(N1), "never acknowledged");
    lab.r.pass().await;
    lab.until_turn().await;
    let p = lab.fake("prompts/2");
    assert_eq!(p.matches(&format!("note {N1}")).count(), 1, "{p}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_failed_to_save_is_not_acknowledged() {
    use std::os::unix::fs::PermissionsExt;
    let mut lab = Lab::with("inbox-nosave", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    let agents = lab.dir.join("state/agents");
    std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(0o500)).unwrap();
    if std::fs::write(agents.join("probe"), "").is_ok() {
        // Permissions don't bind this user (root): nothing to test.
        std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    lab.deliver(&vm, N1);
    lab.read(&vm).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!lab.fake("ack.log").contains(N1), "acknowledged unsaved");
    // The next wait backs off (not tested here) and starts without an ack.
    assert_eq!(pending_ids(&lab, &vm), [N1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parked_agent_the_mime_doesnt_know_is_woken_to_be_attached_and_parked_again() {
    // After the move to mime@NAME the new mime knows no VM: a parked agent's
    // VM is stopped, so it's woken to be attached.
    let mut lab = Lab::with("reattach", 60, false, LONG, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&vm).await;
    lab.r.pass().await;
    assert!(lab.lines("start.log").is_empty(), "woken though attached");

    std::fs::remove_file(lab.dir.join("fake/attached")).unwrap();
    lab.r.pass().await;
    assert_eq!(lab.lines("start.log").len(), 1);
    assert!(lab.fake("attached").contains(&vm));
    assert_eq!(lab.status(&vm), Status::Active);

    // Attached now: the next pass asks it to park again, and it does.
    lab.r.pass().await;
    assert!(lab.r.asking.contains_key(&vm), "not asked to park again");
    lab.until(|r| matches!(r, Report::ParkReady { .. } | Report::Busy { .. }))
        .await;
    assert_eq!(lab.status(&vm), Status::Parked);
    // And it isn't woken again: attached and stopped is a rest, not a loop.
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.lines("start.log").len(), 1);
    assert_eq!(lab.status(&vm), Status::Parked);
}
