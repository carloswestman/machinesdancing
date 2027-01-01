//! Credentials the host holds: the names a role's rules use that aren't
//! built in go to `agent-credentials --static` at spawn and at wake, and a
//! host without one blocks the start. regisseur never reads a value.

use super::*;

const SHORT: &str = "\n[roles.worker.parking]\nin-flight = \"1s\"\n";

#[tokio::test(flavor = "multi_thread")]
async fn a_role_using_a_held_credential_gets_static_at_spawn_and_on_wake() {
    let mut lab = Lab::with("held-wake", 60, false, SHORT, 3).await;
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    let spawned = lab.fake("creds.log");
    assert!(
        spawned.contains(&format!(
            "{vm} --instance test --claude --static llm-key --github "
        )),
        "{spawned}"
    );
    // Parked, then woken by a message: the credentials are given again.
    lab.r.clock.advance(Duration::from_secs(2));
    lab.r.pass().await;
    lab.until(|r| matches!(r, Report::ParkReady { .. })).await;
    assert_eq!(lab.status(&vm), Status::Parked);
    let before = lab.lines("creds.log").len();
    lab.deliver(&vm, "01N00000000000000000000001");
    lab.until(|r| matches!(r, Report::Inbox { .. })).await;
    lab.r.pass().await;
    assert_eq!(lab.status(&vm), Status::Active);
    let creds = lab.lines("creds.log");
    assert!(creds.len() > before, "{creds:?}");
    assert!(
        creds.last().unwrap().contains(&format!(
            "{vm} --instance test --claude --static llm-key --github "
        )),
        "{creds:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_without_the_credential_blocks_the_start_with_the_reason() {
    let mut lab = Lab::new("held-missing", 5, false).await;
    std::fs::write(lab.dir.join("fake/fail-creds"), "").unwrap();
    lab.write("w-1", "worker", "queued").await;
    lab.r.pass().await;
    lab.r.pass().await;
    assert_eq!(lab.state("w-1"), State::Blocked);
    let file = lab.file("w-1");
    assert!(file.contains("llm-key isn't installed"), "{file}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_without_a_held_credential_rule_gets_no_static() {
    let mut lab = Lab::new("held-none", 5, false).await;
    lab.lead("lead-1").await;
    assert!(!lab.fake("creds.log").contains("--static"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_is_asked_which_held_credentials_are_missing_and_never_for_a_value() {
    let lab = Lab::new("held-check", 5, false).await;
    let inst = lab.r.instance.as_ref().unwrap();
    assert_eq!(inst.static_credentials("worker"), vec!["llm-key"]);
    assert!(inst.static_credentials("lead").is_empty());
    // Installed: no warning.
    assert!(inst.static_warnings(lab.r.home()).await.is_empty());
    // Not installed: one warning naming the role, the credential and the fix.
    std::fs::write(lab.dir.join("fake/missing-static"), "llm-key\n").unwrap();
    let w = inst.static_warnings(lab.r.home()).await;
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains("role worker") && w[0].contains("llm-key isn't installed"),
        "{w:?}"
    );
    let asked = lab.fake("check-static.log");
    assert!(
        asked.contains("--check-static --instance test llm-key"),
        "{asked}"
    );
}
