//! A pool of hosts: placement by free slots, an agent's calls to its own
//! host, and a host that can't be asked. Two fake hosts, each its own
//! directory with the same script standing in for `sudo`.

use super::parking_tests::{count, events};
use super::*;

const LONG: &str = "\n[roles.worker.parking]\nin-flight = \"1h\"\n";

impl Lab {
    /// Adds a second host, and its directory.
    fn add_host(&mut self, name: &str) -> PathBuf {
        let dir = self.dir.join(format!("fake-{name}"));
        for d in ["inbox", "prompts", "attach"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let script = dir.join("sudo");
        let aside = dir.join("sudo.new");
        // Its own ids: two hosts' VMs never share one.
        std::fs::write(
            &aside,
            SCRIPT
                .replace("aaaa%04d", "cccc%04d")
                // Its attachments are the instance's mime's: the home host's list.
                .replace(
                    r#"echo "$4" >> "$d/attached";"#,
                    r#"echo "$4" >> "$d/attached"; echo "$4" >> "$d/../fake/attached";"#,
                ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&aside, &script).unwrap();
        self.r.hosts.push(Pooled::new(Host {
            name: name.into(),
            sudo: vec![script.to_string_lossy().into_owned()],
            instance: "test".into(),
        }));
        dir
    }

    fn lines_of(&self, dir: &Path, file: &str) -> Vec<String> {
        std::fs::read_to_string(dir.join(file))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn host_name(&self, vm: &str) -> Option<String> {
        self.r.agents[vm].host.clone()
    }
}

/// jete on this host reports `max` slots (and enforces them), `used` of them
/// taken by VMs that aren't this regisseur's.
fn slots(dir: &Path, max: usize, used: usize) {
    std::fs::write(dir.join("max_vms"), max.to_string()).unwrap();
    std::fs::write(dir.join("ls-max"), max.to_string()).unwrap();
    let vms: String = (0..used).map(|i| format!("bbbb{i:04}\n")).collect();
    std::fs::write(dir.join("vms"), vms).unwrap();
}

async fn passes(lab: &mut Lab, n: usize) {
    for _ in 0..n {
        lab.r.pass().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_agent_goes_to_the_host_with_the_most_free_slots_and_a_tie_goes_home() {
    let mut lab = Lab::with("pool-place", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    let home = lab.dir.join("fake");
    slots(&home, 1, 0);
    slots(&b, 3, 0);

    let w1 = lab.worker("w-1").await;
    assert_eq!(lab.host_name(&w1).as_deref(), Some("second"));
    assert!(lab.lines_of(&home, "vms").is_empty());
    assert!(lab.lines_of(&b, "vms").contains(&w1));
    let w2 = lab.worker("w-2").await;
    assert_eq!(lab.host_name(&w2).as_deref(), Some("second"));
    // Home has 1 free, the second host 1: a tie.
    let w3 = lab.worker("w-3").await;
    assert_eq!(lab.host_name(&w3).as_deref(), Some("home"));
    assert!(lab.lines_of(&home, "vms").contains(&w3));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_without_a_limit_counts_as_having_the_most() {
    let mut lab = Lab::with("pool-unlimited", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    slots(&lab.dir.join("fake"), 4, 0);
    // The second host sets no max_vms: its `jete ls` is a bare list.
    let _ = b;
    let w1 = lab.worker("w-1").await;
    assert_eq!(lab.host_name(&w1).as_deref(), Some("second"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_on_one_host_places_the_agent_on_the_other_in_the_same_pass() {
    let mut lab = Lab::with("pool-refuse", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    let home = lab.dir.join("fake");
    // Neither says its slots; home is full, and says so only when asked to run.
    std::fs::write(home.join("max_vms"), "0").unwrap();

    lab.write("w-1", "worker", "queued").await;
    lab.r.pass().await;
    lab.r.pass().await;
    let vm = lab.r.agents.values().next().expect("an agent").vm.clone();
    assert_eq!(lab.host_name(&vm).as_deref(), Some("second"));
    assert_eq!(lab.lines_of(&home, "run-attempts").len(), 1);
    assert_eq!(lab.lines_of(&b, "run-attempts").len(), 1);
    assert_eq!(lab.state("w-1"), State::InFlight);
}

#[tokio::test(flavor = "multi_thread")]
async fn with_both_hosts_full_the_ticket_waits_for_slots_and_at_the_cap_for_the_cap() {
    let mut lab = Lab::with("pool-waits", 60, false, "", 3).await;
    let b = lab.add_host("second");
    slots(&lab.dir.join("fake"), 1, 1);
    slots(&b, 1, 1);
    lab.write("w-1", "worker", "queued").await;
    passes(&mut lab, 3).await;
    assert_eq!(lab.state("w-1"), State::Queued);
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["tickets"][0]["waits"], "slots", "{ls}");

    // The instance at its cap, slots free on both.
    let mut lab = Lab::with("pool-cap", 60, false, "", 1).await;
    let b = lab.add_host("second");
    slots(&lab.dir.join("fake"), 3, 0);
    slots(&b, 3, 0);
    lab.worker("w-1").await;
    lab.write("w-2", "worker", "queued").await;
    passes(&mut lab, 3).await;
    let ls = lab.ask(json!({"op": "ls"})).await;
    let w2 = ls["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["ticket"] == "w-2")
        .unwrap();
    assert_eq!(w2["waits"], "cap", "{ls}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_calls_go_to_its_own_host_and_a_parked_agent_wakes_there() {
    let mut lab = Lab::with("pool-own", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    let home = lab.dir.join("fake");
    slots(&home, 2, 2);
    slots(&b, 3, 0);
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.host_name(&a).as_deref(), Some("second"));
    // Its turn ran there (jete exec), and so did its attach.
    assert!(b.join("prompts/1").exists());
    assert!(!home.join("prompts/1").exists());
    assert!(lab.lines_of(&b, "attached").contains(&a));
    // No attach ran on the home host.
    assert!(
        std::fs::read_dir(home.join("attach"))
            .unwrap()
            .next()
            .is_none()
    );

    lab.park(&a).await;
    assert!(lab.lines_of(&b, "stop.log").contains(&a));
    assert!(lab.lines_of(&home, "stop.log").is_empty());

    lab.message(&a, "01N00000000000000000000001").await;
    passes(&mut lab, 3).await;
    assert_eq!(lab.status(&a), Status::Active);
    assert!(lab.lines_of(&b, "start.log").iter().any(|l| l.contains(&a)));
    assert!(lab.lines_of(&home, "start.log").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_cant_be_asked_counts_no_slots_loses_no_agent_and_its_wake_waits() {
    let mut lab = Lab::with("pool-down", 60, false, LONG, 5).await;
    let mut rx = lab.r.events.subscribe();
    let b = lab.add_host("second");
    let home = lab.dir.join("fake");
    slots(&home, 2, 2);
    slots(&b, 3, 0);
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.park(&a).await;
    events(&mut rx);

    std::fs::write(b.join("down"), "").unwrap();
    passes(&mut lab, 3).await;
    // Free slots count 0, the agent keeps its state, and it's said once.
    assert_eq!(lab.r.host_free(1), Some(0));
    assert_eq!(lab.status(&a), Status::Parked);
    assert!(lab.r.agents.contains_key(&a));
    let es = events(&mut rx);
    assert_eq!(count(&es, "host.unreachable"), 1, "{es:?}");
    assert_eq!(count(&es, "host.reachable"), 0, "{es:?}");
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["slots"]["hosts"][1]["reachable"], false);
    assert_eq!(ls["slots"]["hosts"][0]["reachable"], true);

    // A wake is due: it waits, with why.
    lab.message(&a, "01N00000000000000000000001").await;
    passes(&mut lab, 3).await;
    assert_eq!(lab.status(&a), Status::Parked);
    assert_eq!(lab.r.wake_failing[&a].1, "host unreachable");
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(
        ls["tickets"][0]["agents"][0]["wake_failing"]["error"],
        "host unreachable"
    );
    assert!(lab.lines_of(&b, "start.log").is_empty());
    let es = events(&mut rx);
    assert_eq!(count(&es, "agent.wake-failing"), 1, "{es:?}");
    assert_eq!(count(&es, "host.unreachable"), 0, "{es:?}");

    // It answers again: the agent wakes, and that's said once.
    std::fs::remove_file(b.join("down")).unwrap();
    passes(&mut lab, 3).await;
    assert_eq!(lab.status(&a), Status::Active);
    assert!(!lab.r.wake_failing.contains_key(&a));
    let es = events(&mut rx);
    assert_eq!(count(&es, "host.reachable"), 1, "{es:?}");
    assert_eq!(count(&es, "host.unreachable"), 0, "{es:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_agent_avoids_a_host_that_cant_be_asked() {
    let mut lab = Lab::with("pool-down-place", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    slots(&lab.dir.join("fake"), 1, 0);
    slots(&b, 5, 0);
    std::fs::write(b.join("down"), "").unwrap();
    let w1 = lab.worker("w-1").await;
    assert_eq!(lab.host_name(&w1).as_deref(), Some("home"));
}

#[tokio::test(flavor = "multi_thread")]
async fn ls_has_every_host_and_each_agents_host() {
    let mut lab = Lab::with("pool-ls", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    slots(&lab.dir.join("fake"), 2, 1);
    slots(&b, 4, 0);
    let a = lab.worker("w-1").await;
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(
        ls["slots"]["hosts"],
        json!([
            {"name": "home", "max": 2, "used": 1, "reachable": true},
            {"name": "second", "max": 4, "used": 1, "reachable": true},
        ]),
        "{ls}"
    );
    assert_eq!(ls["tickets"][0]["agents"][0]["host"], "second");
    assert_eq!(ls["slots"]["host"], json!({"max": 2, "used": 1}));
    let _ = a;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_saved_before_hosts_belongs_to_the_home_host() {
    let mut lab = Lab::with("pool-old", 60, false, LONG, 5).await;
    let _b = lab.add_host("second");
    let a = lab.worker("w-1").await;
    lab.r.agents.get_mut(&a).unwrap().host = None;
    let ls = lab.ask(json!({"op": "ls"})).await;
    assert_eq!(ls["tickets"][0]["agents"][0]["host"], "home");
    assert_eq!(lab.r.host_of(&a).name, "home");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_one_host_a_failed_look_is_an_error_and_ends_the_pass_as_before() {
    let mut lab = Lab::with("pool-one-down", 60, false, LONG, 5).await;
    let mut rx = lab.r.events.subscribe();
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    events(&mut rx);

    std::fs::write(lab.dir.join("fake/down"), "").unwrap();
    lab.write("w-2", "worker", "queued").await;
    passes(&mut lab, 3).await;
    let es = events(&mut rx);
    // Said once in a while, as every repeated error is.
    assert_eq!(count(&es, "error"), 1, "{es:?}");
    assert!(es.iter().all(|e| e["event"] != "host.unreachable"));
    // Nothing else went on: the queued ticket isn't started, and the agent keeps its state.
    assert_eq!(lab.state("w-2"), State::Queued);
    assert_eq!(lab.status(&a), Status::Active);

    std::fs::remove_file(lab.dir.join("fake/down")).unwrap();
    passes(&mut lab, 3).await;
    assert_eq!(lab.state("w-2"), State::InFlight);
}

#[tokio::test(flavor = "multi_thread")]
async fn making_room_parks_an_agent_on_the_host_the_wake_needs() {
    let mut lab = Lab::with("pool-room", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    let home = lab.dir.join("fake");
    slots(&home, 1, 0);
    slots(&b, 1, 0);
    // w-1 goes home (a tie); w-2 to the second host, and parks.
    let h = lab.worker("w-1").await;
    lab.until_turn().await;
    let p = lab.worker("w-2").await;
    lab.until_turn().await;
    assert_eq!(lab.host_name(&h).as_deref(), Some("home"));
    assert_eq!(lab.host_name(&p).as_deref(), Some("second"));
    lab.park(&p).await;
    // w-3 takes the second host's slot, 50 seconds after the home agent's turn.
    lab.r.clock.advance(Duration::from_secs(50));
    let q = lab.worker("w-3").await;
    lab.until_turn().await;
    assert_eq!(lab.host_name(&q).as_deref(), Some("second"));
    lab.r.clock.advance(Duration::from_secs(50));

    // p's wake is due on the second host: q is parked, though h has idled longer.
    lab.message(&p, "01N00000000000000000000001").await;
    lab.r.pass().await;
    assert_eq!(
        lab.r.asking.get(&q).map(String::as_str),
        Some("making-room")
    );
    assert!(!lab.r.asking.contains_key(&h));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_on_a_host_the_configuration_doesnt_list_is_left_alone() {
    let mut lab = Lab::with("pool-unlisted", 60, false, LONG, 5).await;
    let mut rx = lab.r.events.subscribe();
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    // Recorded on "b", which the configuration (home only) doesn't list; home's
    // jete knows nothing of it.
    lab.r.agents.get_mut(&a).unwrap().host = Some("b".into());
    std::fs::write(lab.dir.join("fake/vms"), "").unwrap();
    events(&mut rx);
    lab.r.adopt_unlisted();
    passes(&mut lab, 3).await;

    assert_eq!(lab.status(&a), Status::Active);
    assert!(lab.r.agents.contains_key(&a));
    for f in ["stop.log", "rm.log", "start.log"] {
        assert!(!lab.fake(f).contains(&a), "{f}");
    }
    let es = events(&mut rx);
    assert_eq!(count(&es, "host.unlisted"), 1, "{es:?}");
    assert_eq!(
        es.iter().find(|e| e["event"] == "host.unlisted").unwrap()["host"],
        "b"
    );
    // Ending its ticket doesn't forget it or call anything either.
    lab.r.remove(&a).await;
    assert!(lab.r.agents.contains_key(&a));
    assert!(!lab.fake("rm.log").contains(&a));
}
