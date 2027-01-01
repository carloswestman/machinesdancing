//! `post-review`: the lead's proposed review, posted by regisseur's App
//! when the human says so (docs/design/lead-assists.md#3).

use super::parking_tests::{PR, events};
use super::*;

const POLICY: &str = "\n[[regisseur.rules]]\non = \"review.submitted\"\ndo = \"send-review\"\n";
const HEAD: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
const PROPOSAL: &str = "01P00000000000000000000001";

impl Lab {
    /// A worker in review, at `HEAD`, and a lead's accepted proposal in mime's record.
    async fn proposed(&mut self, body: Value) -> String {
        let vm = self.in_review().await;
        self.r.gh.fake.as_mut().unwrap().pulls[0].head = HEAD.into();
        self.r.gh.fake.as_mut().unwrap().reviews.clear();
        self.propose_review("lead:vlead", "propose-review", "accepted", body);
        self.r
            .instance
            .as_mut()
            .unwrap()
            .regisseur
            .as_mut()
            .unwrap()
            .post_reviews = true;
        vm
    }

    fn propose_review(&self, from: &str, ty: &str, outcome: &str, body: Value) {
        let m = json!({"id": PROPOSAL, "from": from, "to": "room:ticket:lead-1", "type": ty,
            "outcome": outcome, "body": body});
        std::fs::write(self.dir.join("fake/log-lead"), format!("{m}\n")).unwrap();
    }

    async fn post(&mut self, verdict: &str, text: &str) -> Value {
        self.r
            .ask(
                &json!({"op": "post-review", "via": "viewer", "ticket": "w-1",
                "proposal": PROPOSAL, "verdict": verdict, "text": text}),
            )
            .await
    }

    fn posted(&self) -> Vec<(String, Value)> {
        self.r.gh.fake.as_ref().unwrap().posted.clone()
    }
}

fn body(extra: Value) -> Value {
    let mut b = json!({"pull_request": PR, "commit": &HEAD[..12], "verdict": "changes",
        "text": "Fix the thing."});
    for (k, v) in extra.as_object().unwrap() {
        if v.is_null() {
            b.as_object_mut().unwrap().remove(k);
        } else {
            b[k] = v.clone();
        }
    }
    b
}

async fn refused(lab: &mut Lab, why: &str) {
    let a = lab.post("changes", "Fix the thing.").await;
    assert_eq!(a["ok"], false, "{a}");
    let e = a["error"].as_str().unwrap();
    assert!(e.contains(why), "{e:?} should say {why:?}");
    assert!(lab.posted().is_empty(), "nothing was posted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_is_posted_with_the_apps_token_as_the_human_chose_it() {
    let mut lab = Lab::with("post-ok", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    let mut rx = lab.r.events.subscribe();
    let a = lab.post("changes", "Fix the thing.").await;
    assert_eq!(a["ok"], true, "{a}");
    let posted = lab.posted();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].0, "/repos/o/r/pulls/1/reviews");
    assert_eq!(
        posted[0].1,
        json!({"commit_id": HEAD, "event": "REQUEST_CHANGES", "body": "Fix the thing."})
    );
    let e = events(&mut rx);
    let e = e
        .iter()
        .find(|e| e["event"] == "review.posted")
        .expect("review.posted");
    assert_eq!(e["ticket"], "w-1");
    assert_eq!(e["proposal"], PROPOSAL);
    assert_eq!(e["verdict"], "changes");
    assert_eq!(e["edited"], false);
    assert_eq!(e["via"], "viewer");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_proposal_is_posted_once_and_edits_and_verdicts_map_to_events() {
    let mut lab = Lab::with("post-twice", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    let mut rx = lab.r.events.subscribe();
    let a = lab.post("approve", "Looks right.").await;
    assert_eq!(a["ok"], true, "{a}");
    // A second post of it (a double click, another tab, a retry) is refused, saying where it is.
    for verdict in ["approve", "changes"] {
        let a = lab.post(verdict, "Looks right.").await;
        assert_eq!(a["ok"], false, "{a}");
        assert!(
            a["error"]
                .as_str()
                .unwrap()
                .starts_with("already posted: https://github.com/o/r/pull/1#"),
            "{a}"
        );
    }
    assert_eq!(lab.posted().len(), 1, "one review on GitHub");
    let e = events(&mut rx);
    assert_eq!(
        e.iter().filter(|e| e["event"] == "review.posted").count(),
        1
    );
    assert_eq!(e[0]["edited"], true);
    // It is the record that says so, which a restart keeps.
    assert!(lab.r.record.posted(PROPOSAL).unwrap().is_some());
    assert!(
        lab.r
            .record
            .posted("01P00000000000000000000002")
            .unwrap()
            .is_none()
    );
    // Another proposal posts: comment maps to COMMENT.
    let m = json!({"id": "01P00000000000000000000002", "from": "lead:vlead", "to": "room:ticket:lead-1",
        "type": "propose-review", "outcome": "accepted", "body": body(json!({}))});
    std::fs::write(lab.dir.join("fake/log-lead"), format!("{m}\n")).unwrap();
    let a = lab
        .r
        .ask(
            &json!({"op": "post-review", "via": "viewer", "ticket": "w-1",
            "proposal": "01P00000000000000000000002", "verdict": "comment", "text": "x"}),
        )
        .await;
    assert_eq!(a["ok"], true, "{a}");
    let kinds: Vec<_> = lab.posted().iter().map(|p| p.1["event"].clone()).collect();
    assert_eq!(kinds, ["APPROVE", "COMMENT"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_posted_review_reaches_the_worker_through_send_review() {
    let mut lab = Lab::with("post-send", 60, false, POLICY, 3).await;
    let vm = lab.proposed(body(json!({}))).await;
    assert_eq!(lab.post("changes", "Fix the thing.").await["ok"], true);
    // What the next poll reads: the review, by the App's bot, not a person.
    let reviews = lab.r.gh.reviews("o/r", 1).await.unwrap();
    assert_eq!(reviews[0].author, "app[bot]");
    lab.r.reviews.insert("w-1".into(), reviews);
    lab.r.rules().await;
    let sent = lab.sent("review");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, vm);
    assert_eq!(sent[0].2["state"], "changes-requested");
    assert_eq!(sent[0].2["by"], "app[bot]");
    assert_eq!(lab.state("w-1"), State::InFlight);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_refused_unless_the_instance_turns_it_on() {
    let mut lab = Lab::with("post-off", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    lab.r
        .instance
        .as_mut()
        .unwrap()
        .regisseur
        .as_mut()
        .unwrap()
        .post_reviews = false;
    refused(&mut lab, "post_reviews").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_refused_for_a_proposal_that_isnt_an_accepted_one_from_an_agent_here() {
    let mut lab = Lab::with("post-proposal", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    // Not in the record at all.
    let a = lab
        .r
        .ask(
            &json!({"op": "post-review", "via": "viewer", "ticket": "w-1",
            "proposal": "01P00000000000000000000009", "verdict": "changes", "text": "x"}),
        )
        .await;
    assert!(a["error"].as_str().unwrap().contains("no message"), "{a}");
    for (from, ty, outcome) in [
        ("lead:vlead", "reply", "accepted"),
        ("lead:vlead", "propose-review", "refused"),
        ("human", "propose-review", "accepted"),
        ("stranger:v9", "propose-review", "accepted"),
    ] {
        lab.propose_review(from, ty, outcome, body(json!({})));
        refused(&mut lab, "isn't an accepted propose-review").await;
    }
    // Of another pull request.
    lab.propose_review(
        "lead:vlead",
        "propose-review",
        "accepted",
        body(json!({"pull_request": "https://github.com/o/r/pull/2"})),
    );
    refused(&mut lab, "another pull request").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_refused_when_the_ticket_isnt_in_review() {
    let mut lab = Lab::with("post-state", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    let a = lab
        .r
        .ask(
            &json!({"op": "post-review", "via": "viewer", "ticket": "nope",
            "proposal": PROPOSAL, "verdict": "changes", "text": "x"}),
        )
        .await;
    assert!(a["error"].as_str().unwrap().contains("no ticket"), "{a}");
    let mut t = lab.r.tickets["w-1"].as_ref().unwrap().clone();
    t.state = State::InFlight;
    lab.r.tickets.insert("w-1".into(), Ok(t));
    refused(&mut lab, "not in review").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_refused_without_a_commit_or_when_the_head_moved() {
    let mut lab = Lab::with("post-head", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({"commit": null}))).await;
    refused(&mut lab, "names no commit").await;
    lab.propose_review(
        "lead:vlead",
        "propose-review",
        "accepted",
        body(json!({"commit": "1234567"})),
    );
    refused(&mut lab, "moved on").await;
    // The full SHA, and a short one in capitals, are the head.
    lab.propose_review(
        "lead:vlead",
        "propose-review",
        "accepted",
        body(json!({"commit": HEAD})),
    );
    assert_eq!(lab.post("changes", "x").await["ok"], true);
    let m = json!({"id": "01P00000000000000000000003", "from": "lead:vlead", "to": "room:ticket:lead-1",
        "type": "propose-review", "outcome": "accepted", "body": body(json!({"commit": HEAD[..7].to_uppercase()}))});
    std::fs::write(lab.dir.join("fake/log-lead"), format!("{m}\n")).unwrap();
    let again = json!({"op": "post-review", "via": "viewer", "ticket": "w-1",
        "proposal": "01P00000000000000000000003", "verdict": "changes", "text": "x"});
    assert_eq!(lab.r.ask(&again).await["ok"], true);
    // A closed pull request.
    lab.r.gh.fake.as_mut().unwrap().pulls[0].open = false;
    let n = lab.posted().len();
    let m = json!({"id": "01P00000000000000000000004", "from": "lead:vlead", "to": "room:ticket:lead-1",
        "type": "propose-review", "outcome": "accepted", "body": body(json!({"commit": HEAD}))});
    std::fs::write(lab.dir.join("fake/log-lead"), format!("{m}\n")).unwrap();
    let a = lab
        .r
        .ask(
            &json!({"op": "post-review", "via": "viewer", "ticket": "w-1",
            "proposal": "01P00000000000000000000004", "verdict": "changes", "text": "x"}),
        )
        .await;
    assert!(a["error"].as_str().unwrap().contains("closed"), "{a}");
    assert_eq!(lab.posted().len(), n);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_refused_for_a_bad_verdict_or_text() {
    let mut lab = Lab::with("post-text", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    for (verdict, text, why) in [
        ("merge", "x", "approve, changes or comment"),
        ("changes", "", "empty"),
        ("changes", "  \n", "empty"),
    ] {
        let a = lab.post(verdict, text).await;
        assert!(a["error"].as_str().unwrap().contains(why), "{a}");
    }
    let big = "x".repeat(64 * 1024 + 1);
    let a = lab.post("changes", &big).await;
    assert!(a["error"].as_str().unwrap().contains("64 KiB"), "{a}");
    // 64 KiB exactly is fine.
    let ok = "x".repeat(64 * 1024);
    assert_eq!(lab.post("changes", &ok).await["ok"], true);
    assert_eq!(lab.posted().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn githubs_refusal_comes_back_in_its_words_and_nothing_is_recorded() {
    let mut lab = Lab::with("post-gh", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    let mut rx = lab.r.events.subscribe();
    lab.r.gh.fake.as_mut().unwrap().post_error =
        Some("GitHub refused the review (422): Unprocessable Entity".into());
    let a = lab.post("changes", "x").await;
    assert_eq!(a["ok"], false);
    assert!(
        a["error"]
            .as_str()
            .unwrap()
            .contains("Unprocessable Entity"),
        "{a}"
    );
    assert!(
        events(&mut rx)
            .iter()
            .all(|e| e["event"] != "review.posted")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_viewer_socket_posts() {
    let mut lab = Lab::with("post-via", 60, false, POLICY, 3).await;
    lab.proposed(body(json!({}))).await;
    let a = lab
        .r
        .ask(
            &json!({"op": "post-review", "ticket": "w-1", "proposal": PROPOSAL,
            "verdict": "changes", "text": "x"}),
        )
        .await;
    assert!(
        a["error"].as_str().unwrap().contains("viewer socket only"),
        "{a}"
    );
    assert!(lab.posted().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn its_token_is_minted_for_the_repo_with_pull_requests_write_only() {
    let lab = Lab::with("post-token", 60, false, POLICY, 3).await;
    let t = lab
        .r
        .home()
        .github_review_token("app", "o/r")
        .await
        .unwrap();
    assert_eq!(t, "tok");
    assert!(
        lab.fake("token.log").contains("--reviews app o/r"),
        "{}",
        lab.fake("token.log")
    );
    assert_eq!(lab.r.described.as_ref().unwrap()["post_reviews"], false);
}

impl Lab {
    /// A message in mime's record, as the fake's lead log has it.
    fn in_log(&self, id: &str, to: &str, ty: &str, outcome: &str) {
        let m = json!({"id": id, "from": "lead:vlead", "to": to, "type": ty, "outcome": outcome,
            "body": {"text": "x"}});
        std::fs::write(self.dir.join("fake/log-lead"), format!("{m}\n")).unwrap();
    }

    async fn dismiss(&mut self, message: &str) -> Value {
        self.r
            .ask(&json!({"op": "dismiss", "via": "viewer", "ticket": "w-1", "message": message}))
            .await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dismiss_records_it_for_a_proposed_review_and_a_proposed_ticket() {
    let mut lab = Lab::with("dismiss-ok", 60, false, POLICY, 3).await;
    lab.in_review().await;
    let mut rx = lab.r.events.subscribe();
    lab.in_log("01D1", "room:ticket:w-1", "propose-review", "accepted");
    let a = lab.dismiss("01D1").await;
    assert_eq!(a["ok"], true, "{a}");
    let e = events(&mut rx);
    let e = e
        .iter()
        .find(|e| e["event"] == "ask.dismissed")
        .expect("ask.dismissed");
    assert_eq!(e["ticket"], "w-1");
    assert_eq!(e["message"], "01D1");
    assert_eq!(e["via"], "viewer");
    assert_eq!(e["by"], "human");
    assert!(
        lab.r.record.dismissed("01D1").unwrap(),
        "the record keeps it"
    );
    // Twice is refused, and says so.
    let a = lab.dismiss("01D1").await;
    assert_eq!(a["ok"], false, "{a}");
    assert!(
        a["error"].as_str().unwrap().contains("dismissed already"),
        "{a}"
    );
    // A proposed ticket: sent to system, its ticket is the one regisseur's record says.
    lab.in_log("01D2", "system", "propose-ticket", "accepted");
    let a = lab.dismiss("01D2").await;
    assert_eq!(a["ok"], false, "not this ticket's: {a}");
    lab.r.event(
        json!({"event": "message", "type": "propose-ticket", "from": "lead:vlead",
        "message": "01D2", "ticket": "w-1"}),
    );
    let a = lab.dismiss("01D2").await;
    assert_eq!(a["ok"], true, "{a}");
}

#[tokio::test(flavor = "multi_thread")]
async fn dismiss_is_refused_for_a_question_an_unknown_message_and_other_rooms() {
    let mut lab = Lab::with("dismiss-no", 60, false, POLICY, 3).await;
    lab.in_review().await;
    lab.in_log("01Q1", "room:ticket:w-1", "question", "accepted");
    let a = lab.dismiss("01Q1").await;
    assert_eq!(a["ok"], false, "{a}");
    assert!(
        a["error"]
            .as_str()
            .unwrap()
            .contains("answered, not dismissed"),
        "{a}"
    );
    let a = lab.dismiss("01NOPE").await;
    assert_eq!(a["ok"], false, "{a}");
    assert!(a["error"].as_str().unwrap().contains("no message"), "{a}");
    lab.in_log("01N1", "room:ticket:w-1", "note", "accepted");
    assert!(
        lab.dismiss("01N1").await["error"]
            .as_str()
            .unwrap()
            .contains("isn't an open proposal")
    );
    lab.in_log("01R1", "room:ticket:other", "propose-review", "accepted");
    assert!(
        lab.dismiss("01R1").await["error"]
            .as_str()
            .unwrap()
            .contains("isn't a proposal of w-1")
    );
    lab.in_log("01R2", "room:ticket:w-1", "propose-review", "refused");
    assert!(
        lab.dismiss("01R2").await["error"]
            .as_str()
            .unwrap()
            .contains("isn't an open proposal")
    );
    let a = lab
        .r
        .ask(&json!({"op": "dismiss", "ticket": "w-1", "message": "01R1"}))
        .await;
    assert_eq!(a["ok"], false, "{a}");
    assert!(!lab.r.record.dismissed("01Q1").unwrap());
}
