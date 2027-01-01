//! A pool of hosts: placement by free slots, an agent's calls to its own
//! host, and a host that can't be asked. Two fake hosts, each its own
//! directory with the same script standing in for `sudo`.

use super::parking_tests::{count, events, ready};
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
            remote: None,
        }));
        dir
    }

    /// Adds a second host reached over ssh: a fake `ssh` that runs the
    /// command line through `sh -c`, as sshd does, with the host's script as
    /// its sudo. `down` in the lab's directory makes every call exit 255;
    /// `calls-down` makes every call but the look do so; `cut-turn` makes the next turn's call do so.
    fn add_remote_host(&mut self, name: &str) -> PathBuf {
        let dir = self.add_host(name);
        self.r.hosts.pop();
        let ssh = self.dir.join("ssh");
        let aside = self.dir.join("ssh.new");
        std::fs::write(
            &aside,
            format!(
                r#"#!/bin/sh
d={}
while [ $# -gt 0 ]; do case "$1" in -T) shift ;; -o|-i) shift 2 ;; *) break ;; esac; done
echo "$@" >> "$d/ssh.log"
shift
if [ -e "$d/down" ]; then echo "ssh: connect to host failed" >&2; exit 255; fi
if [ -e "$d/calls-down" ]; then case "$*" in *" ls --json"*) ;; *) echo "ssh: connect to host failed" >&2; exit 255 ;; esac; fi
case "$*" in *"exec env"*) if [ -e "$d/cut-turn" ]; then rm "$d/cut-turn"; echo "ssh: lost" >&2; exit 255; fi ;; esac
exec sh -c "$*"
"#,
                self.dir.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&aside, &ssh).unwrap();
        // The far side's sudo: `sudo -n CMD...` is the host's script on CMD.
        let wrap = dir.join("sudo-n");
        std::fs::write(
            &wrap,
            "#!/bin/sh\nshift\nexec \"$(dirname \"$0\")/sudo\" \"$@\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&wrap, std::fs::Permissions::from_mode(0o755)).unwrap();
        let home = self.r.hosts[0].host.clone();
        self.r.hosts.push(Pooled::new(Host::remote(
            name,
            "test",
            crate::host::Ssh {
                program: ssh.to_string_lossy().into_owned(),
                dest: format!("regisseur@{name}.example"),
                run_dir: self.dir.clone(),
                key: None,
                known_hosts: None,
                timeout: Duration::from_secs(20),
                sudo: wrap.to_string_lossy().into_owned(),
            },
            &home,
        )));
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

/// A worker on the second host, parked, whose ticket is then cancelled.
async fn finished_on_second(name: &str) -> (Lab, PathBuf, String) {
    let mut lab = Lab::with(name, 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    slots(&lab.dir.join("fake"), 2, 2);
    slots(&b, 3, 0);
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.host_name(&a).as_deref(), Some("second"));
    lab.park(&a).await;
    (lab, b, a)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_waiting_on_a_host_that_cant_be_asked_is_said_once_and_done_when_it_answers() {
    let (mut lab, b, a) = finished_on_second("pool-rm-wait").await;
    let mut rx = lab.r.events.subscribe();
    events(&mut rx);
    std::fs::write(b.join("down"), "").unwrap();
    passes(&mut lab, 1).await;
    let s = lab
        .ask(json!({"op": "stop", "ticket": "w-1", "via": "viewer"}))
        .await;
    assert_eq!(s["ok"], true, "{s}");
    passes(&mut lab, 4).await;
    let es = events(&mut rx);
    assert_eq!(count(&es, "agent.remove-waiting"), 1, "{es:?}");
    let w = es
        .iter()
        .find(|e| e["event"] == "agent.remove-waiting")
        .unwrap();
    assert_eq!(w["vm"], a.as_str());
    assert_eq!(w["ticket"], "w-1");
    assert_eq!(w["host"], "second");
    assert_eq!(count(&es, "error"), 0, "{es:?}");
    assert!(lab.r.agents.contains_key(&a), "the agent stays");
    assert!(
        lab.lines_of(&b, "rm.log").is_empty(),
        "no rm while it's down"
    );

    std::fs::remove_file(b.join("down")).unwrap();
    passes(&mut lab, 3).await;
    assert!(!lab.r.agents.contains_key(&a));
    assert!(lab.lines_of(&b, "rm.log").contains(&a));
    assert!(lab.r.remove_waiting.is_empty());
    let es = events(&mut rx);
    assert_eq!(count(&es, "agent.removed"), 1, "{es:?}");
    assert_eq!(count(&es, "agent.remove-waiting"), 0, "{es:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_a_finished_tickets_agent_is_removed_on_the_first_pass() {
    let (mut lab, b, a) = finished_on_second("pool-rm-restart").await;
    let mut rx = lab.r.events.subscribe();
    std::fs::write(b.join("down"), "").unwrap();
    passes(&mut lab, 1).await;
    let s = lab
        .ask(json!({"op": "stop", "ticket": "w-1", "via": "viewer"}))
        .await;
    assert_eq!(s["ok"], true, "{s}");
    passes(&mut lab, 2).await;
    assert_eq!(count(&events(&mut rx), "agent.remove-waiting"), 1);
    assert!(lab.r.remove_waiting.contains(&a));

    // Restart: what's in memory is gone, the agent is read from its state file.
    lab.r.remove_waiting.clear();
    lab.r.agents = lab.r.store.agents().unwrap().into_iter().collect();
    lab.r.runners.clear();
    std::fs::remove_file(b.join("down")).unwrap();
    passes(&mut lab, 1).await;
    assert!(!lab.r.agents.contains_key(&a));
    assert!(lab.lines_of(&b, "rm.log").contains(&a));
    assert_eq!(count(&events(&mut rx), "agent.removed"), 1);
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

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_placed_on_a_remote_host_runs_its_calls_credentials_and_relay_there() {
    let mut lab = Lab::with("pool-remote", 60, false, LONG, 5).await;
    let b = lab.add_remote_host("second");
    let home = lab.dir.join("fake");
    slots(&home, 2, 2);
    slots(&b, 3, 0);
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.host_name(&a).as_deref(), Some("second"));
    // Its VM is there, and the turn (a prompt with quotes, spaces and
    // newlines) arrived whole through ssh's one shell line.
    assert!(lab.lines_of(&b, "vms").contains(&a));
    assert!(b.join("prompts/1").exists());
    assert!(!home.join("prompts/1").exists());
    // Its credentials were minted on the home host, to deliver to the second.
    let creds = lab.lines_of(&home, "creds.log");
    assert!(
        creds
            .iter()
            .any(|l| l.starts_with(&format!("{a} --instance test --to second.example --claude"))),
        "{creds:?}"
    );
    assert!(lab.lines_of(&b, "creds.log").is_empty());
    // Attached twice: the home host's mime is told where it is, and the
    // second host's relay is handed its socket.
    let on_home = lab.lines_of(&home, "attach.log");
    assert!(
        on_home
            .iter()
            .any(|l| l.contains(&a) && l.ends_with("--host second")),
        "{on_home:?}"
    );
    let on_b = lab.lines_of(&b, "attach.log");
    assert!(
        on_b.iter()
            .any(|l| l.contains(&a) && l.ends_with("--relay")),
        "{on_b:?}"
    );
    // Every call there went through ssh, as the regisseur user.
    let ssh = std::fs::read_to_string(lab.dir.join("ssh.log")).unwrap();
    assert!(
        ssh.matches("regisseur@second.example ").count() >= 5,
        "{ssh}"
    );
    // The prompt's quotes survived the shell line, as one word.
    assert!(
        std::fs::read_to_string(b.join("prompts/1"))
            .unwrap()
            .starts_with("You're an agent")
    );

    // Removing it detaches it on both.
    lab.r.hosts[1].host.vm_rm(&a).await.unwrap();
    assert!(lab.lines_of(&b, "rm.log").contains(&a));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_host_that_exits_255_is_unreachable_and_comes_back_with_an_event_each() {
    let mut lab = Lab::with("pool-255", 60, false, LONG, 5).await;
    let mut rx = lab.r.events.subscribe();
    let b = lab.add_remote_host("second");
    slots(&lab.dir.join("fake"), 2, 2);
    slots(&b, 3, 0);
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    events(&mut rx);

    std::fs::write(lab.dir.join("down"), "").unwrap();
    passes(&mut lab, 3).await;
    assert_eq!(lab.r.host_free(1), Some(0));
    assert!(lab.r.agents.contains_key(&a));
    let es = events(&mut rx);
    assert_eq!(count(&es, "host.unreachable"), 1, "{es:?}");

    std::fs::remove_file(lab.dir.join("down")).unwrap();
    passes(&mut lab, 3).await;
    assert_eq!(lab.r.host_free(1), Some(3 - 1));
    let es = events(&mut rx);
    assert_eq!(count(&es, "host.reachable"), 1, "{es:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_finds_its_host_unreachable_marks_it_at_once_and_a_look_brings_it_back() {
    let mut lab = Lab::with("pool-call-255", 60, false, LONG, 5).await;
    let mut rx = lab.r.events.subscribe();
    let b = lab.add_remote_host("second");
    slots(&lab.dir.join("fake"), 2, 2);
    slots(&b, 3, 0);
    let a = lab.worker("w-1").await;
    lab.until_turn().await;
    assert_eq!(lab.host_name(&a).as_deref(), Some("second"));
    events(&mut rx);

    // The host died, but its look hasn't failed yet: the call finds out.
    std::fs::write(lab.dir.join("calls-down"), "").unwrap();
    let argv = ["true".to_string()];
    let err = lab.r.up(&a).unwrap().exec(&a, &argv).await.unwrap_err();
    assert!(host::unreachable(&err), "{err}");
    // No second call goes to it, even before the loop has applied it.
    let calls = lab.lines_of(&lab.dir, "ssh.log").len();
    assert!(lab.r.up(&a).is_err());
    lab.r.pass_now().await;
    assert!(lab.r.up(&a).is_err());
    assert_eq!(lab.lines_of(&lab.dir, "ssh.log").len(), calls);
    assert!(!lab.r.reachable(&a));
    assert_eq!(lab.r.host_free(1), Some(0));
    assert!(lab.r.agents.contains_key(&a));
    let es = events(&mut rx);
    assert_eq!(count(&es, "host.unreachable"), 1, "{es:?}");

    // Its look still answers: that brings it back, with one event.
    lab.r.pass().await;
    assert!(lab.r.reachable(&a));
    let es = events(&mut rx);
    assert_eq!(count(&es, "host.reachable"), 1, "{es:?}");
    assert_eq!(count(&es, "host.unreachable"), 0, "{es:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_cut_by_a_dead_link_is_no_failure_and_is_redone_when_the_host_answers() {
    let mut lab = Lab::with("pool-cut", 60, false, LONG, 5).await;
    let b = lab.add_remote_host("second");
    slots(&lab.dir.join("fake"), 2, 2);
    slots(&b, 3, 0);
    std::fs::write(lab.dir.join("cut-turn"), "").unwrap();
    let a = lab.worker("w-1").await;
    // The first try died with ssh's 255; the second, once the host answered,
    // ran: one turn, no failure.
    lab.until_turn().await;
    assert!(!lab.dir.join("cut-turn").exists());
    assert_eq!(lab.r.agents[&a].failures, 0);
    assert_eq!(lab.r.agents[&a].turns, 1);
    assert!(b.join("prompts/1").exists());
    assert!(!b.join("prompts/2").exists());
    // The old turn was ended on the host before the redo.
    assert_eq!(lab.lines_of(&b, "end-turn.log").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redo_never_starts_while_the_old_turn_cant_be_ended() {
    let mut lab = Lab::with("pool-end-fails", 60, false, LONG, 5).await;
    let b = lab.add_remote_host("second");
    slots(&lab.dir.join("fake"), 2, 2);
    slots(&b, 3, 0);
    std::fs::write(lab.dir.join("cut-turn"), "").unwrap();
    std::fs::write(b.join("end-fails"), "").unwrap();
    let a = lab.worker("w-1").await;
    // The turn was cut; the old one won't end: tried three times, then the
    // agent is blocked, and no second harness ever ran.
    lab.until_turn().await;
    assert_eq!(lab.lines_of(&b, "end-turn.log").len(), 3);
    assert!(!b.join("prompts/1").exists());
    assert_eq!(lab.r.agents[&a].turns, 0);
}

// ---- A host that hangs holds up nothing ----

/// A lab with a worker on the home host and a second, remote host whose
/// `jete ls` hangs (past its 2 s timeout), the loop's channel, and the
/// look tasks running.
async fn hung(
    name: &str,
) -> (
    Lab,
    PathBuf,
    String,
    mpsc::UnboundedSender<Event>,
    mpsc::UnboundedReceiver<Event>,
) {
    let mut lab = Lab::with(name, 60, false, LONG, 5).await;
    let b = lab.add_remote_host("second");
    if let Some((ssh, _)) = lab.r.hosts[1].host.remote.as_mut() {
        ssh.timeout = Duration::from_secs(2);
    }
    slots(&lab.dir.join("fake"), 3, 0);
    slots(&b, 1, 1);
    let vm = lab.worker("w-1").await;
    assert_eq!(lab.host_name(&vm).as_deref(), Some("home"));
    std::fs::write(b.join("hang"), "").unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    lab.r.wake = tx.clone();
    lab.r.spawn_looks(&tx);
    (lab, b, vm, tx, rx)
}

fn asks(tx: &mpsc::UnboundedSender<Event>, req: Value) -> tokio::sync::oneshot::Receiver<Value> {
    let (reply, answer) = tokio::sync::oneshot::channel();
    tx.send(Event::Ask((req, reply))).unwrap();
    answer
}

#[tokio::test(flavor = "multi_thread")]
async fn a_viewer_ls_is_answered_at_once_while_a_host_hangs() {
    let (mut lab, _b, _vm, tx, mut rx) = hung("hang-ls").await;
    let start = Instant::now();
    let answer = asks(&tx, json!({"op": "ls"}));
    assert!(lab.r.step(&mut rx).await);
    let ls = answer.await.unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(ls["ok"], true, "{ls}");
    let passes = lab.r.passes;
    // Read-only: no pass for it.
    let answer = asks(&tx, json!({"op": "instance"}));
    assert!(lab.r.step(&mut rx).await);
    let _ = answer.await.unwrap();
    assert_eq!(lab.r.passes, passes);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_for_the_healthy_host_is_handled_while_the_other_hangs() {
    let (mut lab, _b, vm, tx, mut rx) = hung("hang-bus").await;
    let start = Instant::now();
    let mut m = ready("01A00000000000000000000001");
    m["from"] = json!(format!("worker:{vm}"));
    tx.send(Event::Bus(vec![m])).unwrap();
    assert!(lab.r.step(&mut rx).await);
    // Handled, and the pass after it ran for the agent on the healthy host.
    assert_eq!(lab.sent("not-ready").len(), 1);
    // Its turn goes on, too.
    lab.until_turn().await;
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_hangs_goes_unreachable_once_with_its_agents_and_reachable_once() {
    let (mut lab, b, _vm, _tx, mut rx) = hung("hang-events").await;
    let mut events_rx = lab.r.events.subscribe();
    // The agent is on the hung host too: moved there by hand.
    let on_b = lab.r.agents.values().next().unwrap().vm.clone();
    lab.r.agents.get_mut(&on_b).unwrap().host = Some("second".into());
    let mut seen = vec![];
    tokio::time::timeout(Duration::from_secs(15), async {
        while count(&seen, "host.unreachable") == 0 {
            assert!(lab.r.step(&mut rx).await);
            seen.extend(events(&mut events_rx));
        }
    })
    .await
    .expect("never unreachable");
    assert!(lab.r.agents.contains_key(&on_b));
    assert!(!lab.r.reachable(&on_b));

    std::fs::remove_file(b.join("hang")).unwrap();
    lab.r.look_now[1].notify_one();
    tokio::time::timeout(Duration::from_secs(15), async {
        while count(&seen, "host.reachable") == 0 {
            assert!(lab.r.step(&mut rx).await);
            seen.extend(events(&mut events_rx));
        }
    })
    .await
    .expect("never reachable");
    assert_eq!(count(&seen, "host.unreachable"), 1, "{seen:?}");
    assert_eq!(count(&seen, "host.reachable"), 1, "{seen:?}");
    assert!(lab.r.agents.contains_key(&on_b));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_of_bus_messages_costs_one_pass() {
    let mut lab = Lab::with("burst", 60, false, LONG, 5).await;
    let vm = lab.worker("w-1").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    for i in 0..20 {
        let mut m = ready(&format!("01A000000000000000000000{i:02}"));
        m["from"] = json!(format!("worker:{vm}"));
        tx.send(Event::Bus(vec![m])).unwrap();
    }
    let before = lab.r.passes;
    assert!(lab.r.step(&mut rx).await);
    assert_eq!(lab.r.passes - before, 1);
}

/// Looks run on their own schedule (#221): a look asked before regisseur
/// started a VM can arrive after, listing the host without it. That must not
/// read as "its VM is gone". The production path: passes without a look
/// before each, and a stale look applied in between.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_asked_before_a_start_doesnt_make_the_new_vm_gone() {
    let mut lab = Lab::with("pool-stale-look", 60, false, LONG, 5).await;
    let b = lab.add_host("second");
    slots(&lab.dir.join("fake"), 1, 0);
    slots(&b, 3, 0);
    lab.r.look_all().await;
    // A look of the second host, asked now, before anything starts there.
    let asked = lab.r.hosts[1]
        .generation
        .load(std::sync::atomic::Ordering::SeqCst);
    lab.write("w-1", "worker", "queued").await;
    lab.r.pass_now().await;
    let vm = lab.r.agents.values().next().expect("an agent").vm.clone();
    assert_eq!(lab.host_name(&vm).as_deref(), Some("second"));
    assert!(lab.r.vm_alive(&vm), "a VM just started counts as running");
    // The stale look arrives: it lists nothing of ours.
    let stale = crate::host::Vms {
        host_max: Some(3),
        ..Default::default()
    };
    lab.r.apply_look(1, asked, Ok(stale));
    lab.r.pass_now().await;
    lab.r.pass_now().await;
    assert!(lab.r.vm_alive(&vm), "a stale look doesn't drop it");
    assert_eq!(
        lab.state("w-1"),
        State::InFlight,
        "and the ticket isn't blocked"
    );
    // A look asked after the start, which does list it, is applied.
    lab.r.look_all().await;
    assert!(lab.r.vm_alive(&vm));
}

/// A worker whose turns print nothing (the guest killed them), twice:
/// what `turn.ended`, the redo prompt and the blocked reason say. Its VM's
/// kernel log is `kernel_log`.
async fn two_dead_turns(name: &str, kernel_log: &str) -> (Lab, String, Vec<Value>) {
    let mut lab = Lab::with(name, 60, false, LONG, 5).await;
    let mut rx = lab.r.events.subscribe();
    std::fs::write(lab.dir.join("fake/bad-turn"), "").unwrap();
    std::fs::write(lab.dir.join("fake/kernel.log"), kernel_log).unwrap();
    let vm = lab.worker("w-1").await;
    lab.until_turn().await;
    lab.until_turn().await;
    lab.until(|r| matches!(r, Report::Blocked { .. })).await;
    let es = events(&mut rx);
    (lab, vm, es)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_the_kernel_killed_for_memory_says_so() {
    let log = "kernel: Out of memory: Killed process 812 (node) total-vm:9000000kB, anon-rss:2300000kB, file-rss:0kB, shmem-rss:0kB\n";
    let (lab, vm, es) = two_dead_turns("oom", log).await;
    let why = "the VM ran out of memory: the kernel killed node (2.2 GB)";
    let ended: Vec<&Value> = es.iter().filter(|e| e["event"] == "turn.ended").collect();
    assert_eq!(ended.len(), 2, "{es:?}");
    assert_eq!(ended[0]["reason"], why);
    let redo = std::fs::read_to_string(lab.dir.join("fake/prompts/2")).unwrap();
    assert!(
        redo.contains(&format!("ended with an error: {why}")),
        "{redo}"
    );
    match &lab.r.agents[&vm].status {
        Status::Blocked { reason, kind } => {
            assert_eq!(kind, "turn-failed");
            assert!(reason.ends_with(why), "{reason}");
        }
        s => panic!("{s:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_with_no_oom_kill_in_the_log_keeps_the_old_words() {
    let (lab, vm, es) = two_dead_turns("no-oom", "kernel: eth0: link up\n").await;
    let why = "its output wasn't what the harness prints";
    let ended = es.iter().find(|e| e["event"] == "turn.ended").unwrap();
    assert_eq!(ended["reason"], why);
    let redo = std::fs::read_to_string(lab.dir.join("fake/prompts/2")).unwrap();
    assert!(
        redo.contains(&format!("ended with an error: {why}")),
        "{redo}"
    );
    match &lab.r.agents[&vm].status {
        Status::Blocked { reason, .. } => assert!(reason.ends_with(why), "{reason}"),
        s => panic!("{s:?}"),
    }
}
