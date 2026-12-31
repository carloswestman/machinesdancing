//! Waking and asks in rooms (docs/design/rooms.md), through the real
//! `Regisseur` and real runners against the fake host. The fake's mime inbox
//! hands over what a test writes, room copies with their `wake`; its record of
//! what a VM sent is the file `log-VM`.

use super::parking_tests::count;
use super::room_tests::plain;
use super::*;

const ROOM: &str = "room:ticket:w-1";

impl Lab {
    /// A room copy in the agent's inbox, as mime makes it.
    fn copy(&self, vm: &str, id: &str, from: &str, ty: &str, wake: bool, re: Option<&str>) {
        let dir = self.dir.join("fake/inbox").join(vm);
        std::fs::create_dir_all(&dir).unwrap();
        let mut m = json!({"id": id, "from": from, "type": ty, "to": ROOM, "wake": wake,
            "body": {"text": format!("text of {id}")}});
        if let Some(re) = re {
            m["re"] = json!(re);
        }
        std::fs::write(dir.join(id), format!("{m}\n")).unwrap();
    }

    /// What the VM sent, as mime's record says: accepted questions to the room.
    fn sent_questions(&self, vm: &str, ids: &[&str]) {
        let text: String = ids
            .iter()
            .map(|id| {
                format!(
                    "{}\n",
                    json!({"id": id, "from": vm, "type": "question", "to": ROOM, "outcome": "accepted"})
                )
            })
            .collect();
        std::fs::write(self.dir.join("fake").join(format!("log-{vm}")), text).unwrap();
    }

    fn forget_log(&self, vm: &str) {
        let _ = std::fs::remove_file(self.dir.join("fake").join(format!("log-{vm}")));
    }

    fn prompts(&self) -> usize {
        std::fs::read_dir(self.dir.join("fake/prompts"))
            .unwrap()
            .count()
    }

    /// Nothing reaches regisseur from the runner: no turn started.
    async fn quiet(&mut self) {
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(
            self.reports.try_recv().is_err(),
            "a runner reported something: a turn started"
        );
    }

    /// A worker whose first turn ended asking `ids` in its room.
    async fn asking(
        &mut self,
        name: &str,
        ids: &[&str],
    ) -> (String, tokio::sync::broadcast::Receiver<Value>) {
        let _ = name;
        let hold = self.dir.join("fake/hold");
        std::fs::write(&hold, "").unwrap();
        let rx = self.r.events.subscribe();
        let vm = self.worker("w-1").await;
        self.sent_questions(&vm, ids);
        std::fs::remove_file(&hold).unwrap();
        self.until_turn().await;
        self.forget_log(&vm);
        (vm, rx)
    }

    /// `waiting_for_human` of the ticket's agent in `ls`.
    async fn waiting(&mut self) -> Value {
        self.r.listing(Some("w-1"))[0]["agents"][0]["waiting_for_human"].clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_doesnt_wake_waits_unacked_and_rides_with_the_next_turn() {
    let mut lab = Lab::with("wk-hold", 60, false, &plain(), 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.prompts(), 1);

    lab.copy(
        &vm,
        "01W00000000000000000000001",
        "lead:x",
        "progress",
        false,
        None,
    );
    lab.read(&vm).await;
    lab.quiet().await;
    // Pending, not taken, not acknowledged.
    let a = &lab.r.agents[&vm];
    assert_eq!(a.pending.len(), 1);
    assert_eq!(a.turns, 1);
    assert!(!lab.fake("ack.log").contains("01W00000000000000000000001"));
    // A second one, still nothing.
    lab.copy(
        &vm,
        "01W00000000000000000000002",
        "lead:x",
        "progress",
        false,
        None,
    );
    lab.read(&vm).await;
    lab.quiet().await;
    assert_eq!(lab.prompts(), 1);
    assert!(!lab.fake("ack.log").contains("01W00000000000000000000002"));

    // A waking message (a direct note has no `wake`): one turn, with all.
    lab.deliver(&vm, "01W00000000000000000000003");
    lab.read(&vm).await;
    lab.until_turn().await;
    assert_eq!(lab.prompts(), 2);
    let prompt = std::fs::read_to_string(lab.dir.join("fake/prompts/2")).unwrap();
    let at: Vec<usize> = [
        "01W00000000000000000000001",
        "01W00000000000000000000002",
        "01W00000000000000000000003",
    ]
    .iter()
    .map(|id| {
        prompt
            .find(id)
            .unwrap_or_else(|| panic!("{id} in {prompt}"))
    })
    .collect();
    assert!(at[0] < at[1] && at[1] < at[2], "{prompt}");
    assert!(lab.r.agents[&vm].pending.is_empty());
    // Taken: now acknowledged, up to the last of them.
    for _ in 0..50 {
        if lab.fake("ack.log").contains("01W00000000000000000000003") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        lab.fake("ack.log")
            .contains("--upto 01W00000000000000000000003")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_wakes_starts_a_turn() {
    let mut lab = Lab::with("wk-wake", 60, false, &plain(), 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.copy(
        &vm,
        "01W00000000000000000000001",
        "lead:x",
        "progress",
        true,
        None,
    );
    lab.read(&vm).await;
    lab.until_turn().await;
    assert_eq!(lab.prompts(), 2);
    assert_eq!(lab.r.agents[&vm].turns, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_question_makes_it_wait_and_the_humans_room_answer_clears_it_and_wakes_it() {
    let mut lab = Lab::with("wk-ask", 60, false, &plain(), 3).await;
    let (vm, mut rx) = lab.asking("ask", &["01Q00000000000000000000001"]).await;
    let a = &lab.r.agents[&vm];
    assert_eq!(a.asks, ["01Q00000000000000000000001"]);
    assert_eq!(a.asked.as_deref(), Some("01Q00000000000000000000001"));
    let w = lab.waiting().await;
    assert_eq!(w["message"], "01Q00000000000000000000001");
    assert_eq!(w["type"], "question");
    assert_eq!(
        count(&super::parking_tests::events(&mut rx), "wait.started"),
        1
    );

    // Another member's post that doesn't wake: still waiting, no turn.
    lab.copy(
        &vm,
        "01W00000000000000000000001",
        "lead:x",
        "progress",
        false,
        None,
    );
    lab.read(&vm).await;
    lab.quiet().await;
    assert_eq!(lab.waiting().await["message"], "01Q00000000000000000000001");
    assert_eq!(lab.prompts(), 1);

    // The answer, waking: clears the wait and starts the turn, whose prompt
    // has both messages.
    lab.copy(
        &vm,
        "01W00000000000000000000002",
        "human",
        "answer",
        true,
        Some("01Q00000000000000000000001"),
    );
    lab.read(&vm).await;
    assert!(lab.r.agents[&vm].asks.is_empty());
    assert!(lab.r.agents[&vm].asked.is_none());
    assert_eq!(lab.waiting().await, Value::Null);
    lab.until_turn().await;
    let prompt = std::fs::read_to_string(lab.dir.join("fake/prompts/2")).unwrap();
    assert!(
        prompt.contains("01W00000000000000000000001")
            && prompt.contains("01W00000000000000000000002")
    );
    assert_eq!(lab.waiting().await, Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_doesnt_wake_clears_the_wait_and_starts_nothing() {
    let mut lab = Lab::with("wk-ask-quiet", 60, false, &plain(), 3).await;
    let (vm, _rx) = lab.asking("ask", &["01Q00000000000000000000001"]).await;
    lab.copy(
        &vm,
        "01W00000000000000000000001",
        "human",
        "answer",
        false,
        Some("01Q00000000000000000000001"),
    );
    lab.read(&vm).await;
    lab.quiet().await;
    assert_eq!(lab.waiting().await, Value::Null);
    assert!(lab.r.agents[&vm].asks.is_empty());
    assert_eq!(lab.prompts(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn with_two_open_questions_the_answer_must_name_one() {
    let mut lab = Lab::with("wk-two", 60, false, &plain(), 3).await;
    let (q1, q2) = ("01Q00000000000000000000001", "01Q00000000000000000000002");
    let (vm, _rx) = lab.asking("two", &[q1, q2]).await;
    assert_eq!(lab.r.agents[&vm].asks, [q1, q2]);
    assert_eq!(lab.waiting().await["message"], q1);

    // No `re`: delivered, and wakes it, but closes neither; it goes on waiting.
    lab.copy(
        &vm,
        "01W00000000000000000000001",
        "human",
        "answer",
        true,
        None,
    );
    lab.read(&vm).await;
    assert_eq!(lab.r.agents[&vm].asks, [q1, q2]);
    lab.until_turn().await;
    assert_eq!(lab.prompts(), 2);
    assert_eq!(lab.r.agents[&vm].asks, [q1, q2]);
    assert_eq!(lab.waiting().await["message"], q1);
    // A turn that woke on it and asked nothing is not nudged.
    assert!(lab.sent("not-ready").is_empty());

    // `re` another agent's question: closes none of this one's.
    lab.copy(
        &vm,
        "01W00000000000000000000002",
        "human",
        "answer",
        false,
        Some("01Q00000000000000000000099"),
    );
    lab.read(&vm).await;
    assert_eq!(lab.r.agents[&vm].asks, [q1, q2]);

    // `re` the second: closes it; the wait stays on the first.
    lab.copy(
        &vm,
        "01W00000000000000000000003",
        "human",
        "answer",
        false,
        Some(q2),
    );
    lab.read(&vm).await;
    assert_eq!(lab.r.agents[&vm].asks, [q1]);
    assert_eq!(lab.waiting().await["message"], q1);

    // `re` the first: the wait is over.
    lab.copy(
        &vm,
        "01W00000000000000000000004",
        "human",
        "answer",
        false,
        Some(q1),
    );
    lab.read(&vm).await;
    assert!(lab.r.agents[&vm].asks.is_empty());
    assert_eq!(lab.waiting().await, Value::Null);
    lab.quiet().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_came_before_its_question_was_known_closes_it_when_the_turn_ends() {
    let mut lab = Lab::with("wk-early", 60, false, &plain(), 3).await;
    let q = "01Q00000000000000000000001";
    std::fs::write(lab.dir.join("fake/hold"), "").unwrap();
    let vm = lab.worker("w-1").await;
    lab.until(|r| matches!(r, Report::Progress(p) if p.in_turn))
        .await;
    // The answer is read while the turn is still running.
    lab.copy(
        &vm,
        "01W00000000000000000000001",
        "human",
        "answer",
        false,
        Some(q),
    );
    lab.read(&vm).await;
    lab.sent_questions(&vm, &[q]);
    std::fs::remove_file(lab.dir.join("fake/hold")).unwrap();
    lab.until_turn().await;
    assert!(lab.r.agents[&vm].asks.is_empty());
    assert_eq!(lab.waiting().await, Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_room_questions_any_turn_ends_the_wait_as_before() {
    let mut lab = Lab::with("wk-direct", 60, false, &plain(), 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.r
        .wait_start(&vm, "01D00000000000000000000001".into(), "question");
    lab.deliver_as(&vm, "01W00000000000000000000001", "answer");
    lab.read(&vm).await;
    lab.until_turn().await;
    assert!(lab.r.agents[&vm].waiting.is_none());
}
