//! `regisseur serve`: the reconcile loop (docs/design/regisseur.md#why-a-reconcile-loop).
//!
//! What should be is the tickets in the work repo; what is, the agents, their
//! VMs, the pull requests from tickets' branches, and messages to `system`.
//! Each pass compares them and takes the steps that close the gap; every
//! step is safe to repeat. Passes run after every event, and every minute
//! anyway, when the work repo, the instance and GitHub are read again.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, watch};

use crate::author::{self, Op, Proposal};
use crate::clock::Clock;
use crate::control::{Ask, Shared};
use crate::events::Record;
use crate::github::{self, GitHub, Pull, Review};
use crate::harness::Harness;
use crate::host::{self, Host, Vms};
use crate::instance::{Instance, github_repo, role_endpoints};
use crate::lifecycle::{self, Do, Seen, Updated};
use crate::runner::{Control, Report, Runner};
use crate::schedule;
use crate::state::{Agent, Known, Last, Ready, Status, Store, Wait};
use crate::ticket::{self, State, Ticket};
use crate::work::{Checkout, Pushed};

/// How often the work repo, the instance and GitHub are read.
const POLL: Duration = Duration::from_secs(60);
/// How long a look waits to ask again a host that didn't answer.
const RETRY_LOOK: Duration = Duration::from_secs(10);
/// How many times a wake is tried quickly, and how long to wait after each
/// failure; after that, it's said to be failing (`wake_failing`, for the
/// human to see) and tried every `WAKE_RETRY` seconds, without end.
const WAKE_TRIES: u32 = 3;
const WAKE_BACKOFF: [u64; 2] = [2, 10];
const WAKE_RETRY: u64 = 300;
/// The same error, about the same thing, is said once in this long.
const QUIET: Duration = Duration::from_secs(10 * 60);
/// How often a VM's GitHub token is replaced; each lasts an hour.
const REFRESH: Duration = Duration::from_secs(50 * 60);

/// A wake's failure when the agent's host can't be asked.
const HOST_UNREACHABLE: &str = "host unreachable";

/// Why a parked agent was woken for regisseur's own work (`needs_vm`).
#[derive(Clone, Debug)]
struct WokenFor {
    why: &'static str,
    turns: u32,
}

/// regisseur's own configuration, from Ansible: which instance, as which
/// App. Everything else is the instance's.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The instance repo, https://github.com/OWNER/REPO.
    pub instance: String,
    /// regisseur's GitHub App: a credential name on the host.
    pub github_app: String,
    /// The instance's name, from its `instance.toml`: it names its mime
    /// (`mime@NAME`, `--instance NAME`).
    pub name: String,
    /// The hosts VMs run on. None listed: one home host, named by the
    /// machine's hostname.
    #[serde(default)]
    pub hosts: Vec<HostConfig>,
    /// How remote hosts (`ssh`) are reached: the private key and the pinned
    /// host keys, which Ansible keeps (the `pool` role). Without them, ssh's
    /// own defaults.
    #[serde(default)]
    pub ssh_key: Option<PathBuf>,
    #[serde(default)]
    pub ssh_known_hosts: Option<PathBuf>,
    /// The ssh program and the far side's sudo (for tests).
    #[serde(default)]
    pub ssh_program: Option<String>,
    #[serde(default)]
    pub ssh_sudo: Option<String>,
    /// How long a call to a remote host may take, in seconds
    /// (`host::CALL_TIMEOUT`).
    #[serde(default)]
    pub ssh_timeout_seconds: Option<u64>,
}

/// One `[[hosts]]` entry.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostConfig {
    pub name: String,
    /// A destination, `user@host`: how a remote host is reached. The entry
    /// without it is the home host.
    #[serde(default)]
    pub ssh: Option<String>,
}

/// The machine's hostname.
fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .map(|h| h.trim().to_string())
        .ok()
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "localhost".into())
}

impl Config {
    /// The hosts, home first, checked: exactly one without `ssh`, names
    /// different.
    pub fn host_list(&self) -> Result<Vec<HostConfig>, String> {
        if self.hosts.is_empty() {
            return Ok(vec![HostConfig {
                name: hostname(),
                ssh: None,
            }]);
        }
        let mut names = HashSet::new();
        for h in &self.hosts {
            // As mime takes a host's name: it goes on a command line and into its record.
            if h.name.is_empty()
                || h.name.len() > 64
                || h.name.starts_with('.')
                || !h
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err(format!(
                    "host name {:?}: letters, digits, '.', '_' and '-', up to 64, not starting with '.'",
                    h.name
                ));
            }
            if !names.insert(h.name.as_str()) {
                return Err(format!("host {:?} is listed twice", h.name));
            }
        }
        let homes: Vec<&HostConfig> = self.hosts.iter().filter(|h| h.ssh.is_none()).collect();
        match homes.len() {
            1 => {
                // The home host first: a tie in placement goes to it.
                let mut hosts = self.hosts.clone();
                hosts.sort_by_key(|h| h.ssh.is_some());
                Ok(hosts)
            }
            0 => Err("no home host among the hosts: one entry must have no ssh".into()),
            _ => Err(format!(
                "more than one home host ({}): only one entry may have no ssh",
                homes
                    .iter()
                    .map(|h| h.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }
}

impl Config {
    pub fn load(path: &std::path::Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let c: Config = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        c.host_list()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        github_repo(&c.instance).ok_or_else(|| {
            format!(
                "{}: instance must be https://github.com/OWNER/REPO",
                path.display()
            )
        })?;
        Ok(c)
    }
}

pub struct Paths {
    pub state: PathBuf,
    pub run: PathBuf,
    /// The viewer socket's group, by id; without one, there's none.
    pub viewer_group: Option<u32>,
}

enum Event {
    Tick,
    Bus(Vec<Value>),
    Runner(Box<Report>),
    Ask(Ask),
    /// A host's `jete ls`, from its look task.
    Look {
        host: usize,
        /// The host's generation when the look was asked: a look asked before
        /// a change made here is stale for the VMs it lists.
        asked: u64,
        result: Result<Vms, String>,
    },
}

/// What regisseur knows of one host, from its last `jete ls`.
struct Pooled {
    host: Host,
    vms: Vms,
    /// VMs of the host that aren't this regisseur's agents', as of the last
    /// `jete ls`: another instance's, or started by hand.
    others: usize,
    /// The host refused a VM this pass: no more are tried until the next.
    refused: bool,
    /// Whether the last look at it worked. A failed look is not "the VMs are
    /// gone": nothing is concluded about its agents.
    reachable: bool,
    /// Whether a look has answered yet, one way or the other. Until then
    /// nothing is known of the host: it's not asked, and nothing is
    /// concluded about its agents.
    looked: bool,
    /// Not in the configuration: only agents recorded on it. Never looked at.
    unlisted: bool,
    /// Bumped by every change regisseur makes to the host's VMs (a start, a
    /// stop, a removal). A look carries the value it was asked at; one asked
    /// before the latest change doesn't replace what regisseur knows of the
    /// VMs, since it can't have seen that change.
    generation: Arc<std::sync::atomic::AtomicU64>,
}

/// A host that calls go through: one that fails as unreachable is noted, to
/// be applied as a failed look, so nothing else calls it meanwhile.
struct Called<'a> {
    host: &'a Host,
    index: usize,
    down: &'a std::sync::Mutex<Vec<(usize, String)>>,
}

impl Called<'_> {
    fn noted<T>(&self, r: Result<T, String>) -> Result<T, String> {
        if let Err(e) = &r
            && host::unreachable(e)
        {
            self.down.lock().unwrap().push((self.index, e.clone()));
        }
        r
    }

    async fn vm_stop(&self, vm: &str) -> Result<(), String> {
        self.noted(self.host.vm_stop(vm).await)
    }

    async fn vm_start(&self, vm: &str, rules: &[String]) -> Result<(), String> {
        self.noted(self.host.vm_start(vm, rules).await)
    }

    async fn attach(&self, vm: &str, role: &str, config: &Value) -> Result<(), String> {
        self.noted(self.host.attach(vm, role, config).await)
    }

    async fn credentials(
        &self,
        vm: &str,
        claude: bool,
        statics: &[String],
        github: Option<(&str, &[String], bool)>,
    ) -> Result<(), String> {
        self.noted(self.host.credentials(vm, claude, statics, github).await)
    }

    async fn exec(&self, vm: &str, argv: &[String]) -> Result<host::Output, String> {
        self.noted(self.host.exec(vm, argv).await)
    }

    async fn exec_with(
        &self,
        vm: &str,
        argv: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<host::Output, String> {
        self.noted(self.host.exec_with(vm, argv, stdin).await)
    }
}

impl Pooled {
    /// Whether the host can be asked: it answered its last look, and has answered one.
    fn usable(&self) -> bool {
        self.reachable && self.looked
    }

    fn new(host: Host) -> Pooled {
        Pooled {
            host,
            vms: Vms::default(),
            others: 0,
            refused: false,
            reachable: true,
            looked: false,
            unlisted: false,
            generation: Arc::default(),
        }
    }

    /// A change regisseur made to the host's VMs.
    fn changed(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

struct Regisseur {
    /// Every host, the home host first: mime, the credentials and GitHub
    /// tokens are the home host's (`home()`).
    hosts: Vec<Pooled>,
    gh: GitHub,
    store: Store,
    instance_repo: Checkout,
    work: Option<Checkout>,
    instance: Option<Instance>,
    /// The `instance` op's answer, built when the instance loads.
    described: Option<Value>,
    /// Warnings about the instance already said as an event, so each is said once.
    warned: std::collections::BTreeSet<String>,
    tickets: BTreeMap<String, Result<Ticket, String>>,
    known: BTreeMap<String, Known>,
    /// What each schedule last did, by name (`schedules_pass`).
    scheduled: BTreeMap<String, Last>,
    /// The schedules in the work repo's clone, by name: or why one isn't valid.
    schedules: BTreeMap<String, Result<schedule::Schedule, String>>,
    agents: BTreeMap<String, Agent>,
    runners: HashMap<String, watch::Sender<bool>>,
    /// Each runner's agent's inbox wait, read by regisseur (`crate::inbox`).
    inboxes: HashMap<String, crate::inbox::Inbox>,
    pulls: HashMap<String, Option<Pull>>,
    /// Agents whose ready-for-review named a head GitHub didn't show yet: the
    /// message, how many looks so far, and when the last was.
    lag: HashMap<String, (String, u32, Instant)>,
    /// Wakes the loop for another pass.
    wake: mpsc::UnboundedSender<Event>,
    /// The reviews of tickets' pull requests, for send-review.
    reviews: HashMap<String, Vec<Review>>,
    /// The head of each product repo's main, for update-branches.
    heads: HashMap<String, String>,
    /// What each runner is told, besides stopping.
    ctls: HashMap<String, mpsc::UnboundedSender<Control>>,
    /// Parked agents whose runners said `wake-needed`, in the order they said it.
    wakes: Vec<String>,
    /// Park requests the runner hasn't answered yet, with why (the policy key).
    asking: HashMap<String, String>,
    /// Wakes that failed: how many times, and not again before.
    wake_tries: HashMap<String, (u32, Instant)>,
    /// Wakes that kept failing, still tried: since when, and the last error.
    wake_failing: HashMap<String, (String, String)>,
    /// Queued tickets waiting for a slot on the host, which said so once.
    host_waiting: HashSet<String>,
    /// VMs to remove once their host answers, which said so once.
    remove_waiting: HashSet<String>,
    /// Parked agents woken for regisseur's own work in their VM (`needs_vm`):
    /// why, and their turn count then. Parked again at once if nothing came
    /// of it (`done_with_vm`).
    woken_for: HashMap<String, WokenFor>,
    /// When each error was last said.
    said: std::sync::Mutex<HashMap<String, Instant>>,
    /// A runner said `busy` at this time: not asked again at once.
    busy: HashMap<String, Instant>,
    /// When `parking.skipped` was last said for an agent.
    skipped: HashMap<String, Instant>,
    /// Where the VMs' disks are, and the least free space parking needs.
    vm_dir: PathBuf,
    min_free: u64,
    refreshed: HashMap<String, Instant>,
    bots: HashMap<String, u64>,
    polled: Option<Instant>,
    /// Passes run, for the tests.
    passes: usize,
    /// Asks each host's look task to look now.
    look_now: Vec<Arc<tokio::sync::Notify>>,
    /// Commits made this pass, to push at its end.
    dirty: bool,
    /// State changes of tickets, for `notify-proposer`: sent at the pass's end.
    notices: std::sync::Mutex<Vec<Value>>,
    /// Hosts a call found unreachable, with the error, until it's applied as
    /// a failed look. `up` refuses them at once.
    found_down: std::sync::Mutex<Vec<(usize, String)>>,
    reports: mpsc::UnboundedSender<Report>,
    events: broadcast::Sender<Value>,
    /// Every event, kept: the history behind follow.
    record: Arc<Record>,
    state_dir: PathBuf,
    /// Where every decision by time reads it: the host's boot (a VM stopped
    /// before it was stopped by the reboot, and mime forgot it: its
    /// attachments are in /run) and the rest.
    clock: Clock,
}

pub async fn serve(config: Config, paths: Paths) -> Result<(), String> {
    let list = config.host_list()?;
    // The home host first: a tie in placement goes to it.
    let home = Host::named(&list[0].name, &config.name);
    let pool: Vec<Pooled> = list
        .iter()
        .map(|h| {
            Pooled::new(match &h.ssh {
                None => home.clone(),
                Some(dest) => Host::remote(
                    &h.name,
                    &config.name,
                    host::Ssh {
                        program: config
                            .ssh_program
                            .clone()
                            .unwrap_or_else(|| "/usr/bin/ssh".into()),
                        sudo: config
                            .ssh_sudo
                            .clone()
                            .unwrap_or_else(|| "/usr/bin/sudo".into()),
                        dest: dest.clone(),
                        run_dir: paths.run.clone(),
                        key: config.ssh_key.clone(),
                        known_hosts: config.ssh_known_hosts.clone(),
                        timeout: config
                            .ssh_timeout_seconds
                            .map_or(host::CALL_TIMEOUT, Duration::from_secs),
                    },
                    &home,
                ),
            })
        })
        .collect();
    let host = pool[0].host.clone();
    let store = Store::new(&paths.state).map_err(|e| format!("{}: {e}", paths.state.display()))?;
    let agents = store.agents().map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let (reports, mut reports_rx) = mpsc::unbounded_channel::<Report>();
    let (asks, mut asks_rx) = mpsc::unbounded_channel::<Ask>();
    let (events, _) = broadcast::channel(1024);
    let clock = Clock::real();
    let record = Arc::new(
        Record::open(&paths.state.join("events"), clock.clone())
            .map_err(|e| format!("{}/events: {e}", paths.state.display()))?,
    );

    let shared = Shared {
        asks,
        events: events.clone(),
        record: record.clone(),
    };
    let mut sockets = vec![(paths.run.join(crate::CONTROL), None)];
    if let Some(g) = paths.viewer_group {
        sockets.push((paths.run.join(crate::VIEWER), Some(g)));
    }
    for (path, group) in sockets {
        let shared = shared.clone();
        tokio::spawn(async move {
            if let Err(e) = crate::control::serve(&path, group, shared).await {
                eprintln!("regisseur: {}: {e}", path.display());
                std::process::exit(1);
            }
        });
    }
    // Messages to system: pushed as they arrive.
    // Read from its place, which is saved once a message is handled, and
    // acknowledged then: a message read before a restart is read again.
    let bus = {
        let (tx, host) = (tx.clone(), host.clone());
        let mut after = store.system_after();
        async move {
            loop {
                match host.wait("system", after.as_deref(), 300).await {
                    Ok(m) if m.is_empty() => {}
                    Ok(m) => {
                        after = m.last().and_then(|m| m["id"].as_str()).map(String::from);
                        let _ = tx.send(Event::Bus(m));
                    }
                    Err(e) => {
                        eprintln!("regisseur: reading system's inbox: {e}");
                        tokio::time::sleep(Duration::from_secs(10)).await;
                    }
                }
            }
        }
    };
    tokio::spawn(bus);
    {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(POLL);
            loop {
                every.tick().await;
                let _ = tx.send(Event::Tick);
            }
        });
    }
    {
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Some(r) = reports_rx.recv().await {
                let _ = tx.send(Event::Runner(Box::new(r)));
            }
        });
    }
    {
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Some(a) = asks_rx.recv().await {
                let _ = tx.send(Event::Ask(a));
            }
        });
    }

    let known = store.known();
    let scheduled = store.schedules();
    let mut r = Regisseur {
        gh: GitHub::new(&config.github_app, host.clone()),
        store,
        instance_repo: Checkout::new(&config.instance, &paths.state.join("instance")),
        work: None,
        instance: None,
        described: None,
        warned: Default::default(),
        tickets: BTreeMap::new(),
        known,
        scheduled,
        schedules: BTreeMap::new(),
        agents,
        runners: HashMap::new(),
        inboxes: HashMap::new(),
        pulls: HashMap::new(),
        lag: HashMap::new(),
        wake: tx.clone(),
        reviews: HashMap::new(),
        heads: HashMap::new(),
        hosts: pool,
        ctls: HashMap::new(),
        wakes: Vec::new(),
        asking: HashMap::new(),
        wake_tries: HashMap::new(),
        wake_failing: HashMap::new(),
        host_waiting: HashSet::new(),
        remove_waiting: HashSet::new(),
        woken_for: HashMap::new(),
        said: Default::default(),
        busy: HashMap::new(),
        skipped: HashMap::new(),
        vm_dir: PathBuf::from(crate::parking::VM_DIR),
        min_free: crate::parking::MIN_FREE_BYTES,
        clock: clock.clone(),
        refreshed: HashMap::new(),
        bots: HashMap::new(),
        polled: None,
        passes: 0,
        look_now: Vec::new(),
        dirty: false,
        notices: Default::default(),
        found_down: Default::default(),
        reports,
        events,
        record,
        state_dir: paths.state.clone(),
    };
    r.adopt_unlisted();
    eprintln!("regisseur: started, with {} agents", r.agents.len());
    r.spawn_looks(&tx);
    while r.step(&mut rx).await {}
    Ok(())
}

/// What a stop commits and records: where it came from, if not the control socket.
fn stop_why(via: Option<&str>) -> &'static str {
    match via {
        Some("viewer") => "stopped by the human, from the web app",
        _ => "stopped by the human, with regisseur stop",
    }
}

/// The `ticket.state` event; `via` is there only when the change came through a socket that says so.
/// Where a state change came from, for its event.
#[derive(Default, Clone, Copy)]
struct Origin<'a> {
    /// The socket it came in on, if one that says so.
    via: Option<&'a str>,
    /// Why a ticket became blocked, in a word; `other` if not given.
    kind: Option<&'a str>,
    /// The human, when they asked for it with `stop`; regisseur's own otherwise.
    by: Option<&'a str>,
}

fn state_event(id: &str, from: Option<State>, to: State, why: &str, o: Origin) -> Value {
    let mut e = json!({"event": "ticket.state", "ticket": id, "from": from, "to": to, "why": why, "by": o.by.unwrap_or("regisseur")});
    if let Some(via) = o.via {
        e["via"] = json!(via);
    }
    if to == State::Blocked {
        e["kind"] = json!(o.kind.unwrap_or("other"));
    }
    e
}

/// The `turn.ended` event. `tokens` is the budget's sum; each kind is there only if the harness gave it.
#[allow(clippy::too_many_arguments)]
fn turn_ended_event(
    vm: &str,
    ticket: &str,
    role: &str,
    turn: u32,
    seconds: u64,
    outcome: Option<&crate::harness::Outcome>,
    asked: &Option<String>,
    ready: bool,
    failure: Option<&str>,
) -> Value {
    let mut e = json!({
        "event": "turn.ended", "vm": vm, "ticket": ticket, "role": role, "turn": turn,
        "seconds": seconds,
        "failed": outcome.map(|o| o.failed),
        "tokens": outcome.map(|o| o.tokens),
        "usage": outcome.and_then(|o| o.usage.clone()),
        "asked": asked, "ready": ready,
    });
    if let Some(why) = failure {
        e["reason"] = json!(why);
    }
    if let Some(o) = outcome {
        for (key, n) in [
            ("tokens_in", o.tokens_in),
            ("tokens_out", o.tokens_out),
            ("tokens_cache_write", o.tokens_cache_write),
            ("tokens_cache_read", o.tokens_cache_read),
        ] {
            if let Some(n) = n {
                e[key] = json!(n);
            }
        }
    }
    e
}

/// The `agent.spawned` event, with the role's limits.
fn spawned_event(
    vm: &str,
    ticket: &str,
    role: &str,
    repo: &str,
    b: &crate::instance::Budget,
) -> Value {
    json!({"event": "agent.spawned", "vm": vm, "ticket": ticket, "role": role, "repo": repo,
        "budget": {"turns": b.turns, "tokens": b.tokens, "turn_minutes": b.turn_minutes}})
}

/// The `ticket.seen` event: regisseur's first sight of a ticket, with its state.
fn seen_event(ticket: &str, state: State) -> Value {
    json!({"event": "ticket.seen", "ticket": ticket, "state": state})
}

/// The `ticket.state` event for a change the human made by editing the ticket.
fn human_state_event(ticket: &str, from: State, to: State, why: &str) -> Value {
    json!({"event": "ticket.state", "ticket": ticket, "from": from, "to": to, "why": why, "by": "human"})
}

/// The `not-ready` event; `kind` is `check` or `nudge`.
fn not_ready_event(ticket: &str, vm: &str, reason: &str, kind: &str) -> Value {
    json!({"event": "not-ready", "ticket": ticket, "vm": vm, "reason": reason, "kind": kind})
}

/// What a ready-for-review message says.
fn ready_of(m: &Value) -> Option<Ready> {
    Some(Ready {
        id: m["id"].as_str()?.to_string(),
        pull_request: m["body"]["pull_request"].as_str()?.to_string(),
        head: m["body"]["head"].as_str()?.to_string(),
    })
}

/// The largest review the web app may post, in bytes.
const REVIEW_LIMIT: usize = 64 * 1024;

/// OWNER/REPO and the number of a pull request's URL.
fn pull_of(url: &str) -> Option<(String, u64)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let (repo, n) = rest.split_once("/pull/")?;
    crate::is_repo(repo).then_some(())?;
    Some((repo.to_string(), n.parse().ok()?))
}

/// The work repo's URL as the tickets' file URLs (a task's ref, `ls`'s `work`) are built from it:
/// `https://github.com/OWNER/REPO` with no `.git` or trailing slash.
pub(crate) fn normal_work_url(work: &str) -> String {
    match github_repo(work) {
        Some(r) => format!("https://github.com/{r}"),
        None => work.trim_end_matches('/').to_string(),
    }
}

/// The `proposed` message for what became of a proposal, and its refs:
/// the ticket file's URL in the work repo, if it was written.
fn proposed_body(
    id: &str,
    result: &Result<author::Change, String>,
    work_url: Option<&str>,
) -> (Value, Vec<String>) {
    match result {
        Ok(_) => {
            let refs = work_url
                .and_then(github_repo)
                .map(|r| format!("https://github.com/{r}/blob/HEAD/tickets/{id}.md"))
                .into_iter()
                .collect();
            (json!({"ticket": id, "outcome": "draft"}), refs)
        }
        Err(e) => (
            json!({"ticket": id, "outcome": "refused", "reason": e}),
            Vec::new(),
        ),
    }
}

fn agent_ref(m: &Value) -> Option<String> {
    m["from"]
        .as_str()?
        .split_once(':')
        .map(|(_, vm)| vm.to_string())
}

impl Regisseur {
    /// Records an event, and streams it to whoever follows.
    fn event(&self, mut e: Value) {
        if e["event"] == "error" && !self.first_said(&e) {
            return;
        }
        e["at"] = json!(self.clock.now());
        self.notice(&e);
        if let Err(err) = self.record.append(&mut e) {
            eprintln!("regisseur: couldn't record an event: {err}");
        }
        eprintln!("regisseur: {e}");
        let _ = self.events.send(e);
    }

    /// Whether this error is new, or wasn't said in the last `QUIET`: a
    /// step that fails every pass says so once in a while, not every second.
    fn first_said(&self, e: &Value) -> bool {
        let key = format!("{}|{}|{}|{}", e["vm"], e["ticket"], e["repo"], e["error"]);
        let mut said = self.said.lock().unwrap();
        if said.get(&key).is_some_and(|t| self.clock.since(*t) < QUIET) {
            return false;
        }
        said.retain(|_, t| self.clock.since(*t) < QUIET);
        said.insert(key, self.clock.instant());
        true
    }

    fn save(&self, vm: &str) {
        self.try_save(vm);
    }

    /// Saves the agent; whether it was saved.
    fn try_save(&self, vm: &str) -> bool {
        match self.agents.get(vm).map(|a| self.store.save(a)) {
            Some(Ok(())) => true,
            Some(Err(e)) => {
                eprintln!("regisseur: saving {vm}: {e}");
                false
            }
            None => false,
        }
    }

    // ---- What arrives ----

    /// Messages to system.
    /// Messages to system up to `id` are handled and saved: remember the
    /// place, then acknowledge them.
    async fn handled(&mut self, id: &str) {
        if let Err(e) = self.store.save_system_after(id) {
            eprintln!("regisseur: saving system's place: {e}");
            return;
        }
        if let Err(e) = self.home().ack("system", id).await {
            // Skipped by the place meanwhile; the next ack removes it.
            eprintln!("regisseur: acknowledging {id}: {e}");
        }
    }

    async fn bus(&mut self, messages: Vec<Value>) {
        for m in messages {
            let ty = m["type"].as_str().unwrap_or_default().to_string();
            let vm = agent_ref(&m);
            // `id` is the event's own; the message's goes in `message`.
            let ticket = vm
                .as_ref()
                .and_then(|v| self.agents.get(v))
                .map(|a| a.ticket.clone());
            self.event(json!({
                "event": "message", "type": ty, "from": m["from"], "message": m["id"],
                "vm": vm, "ticket": ticket,
            }));
            if ty == "propose-ticket" {
                self.propose(&m).await;
                continue;
            }
            if ty == "nothing-to-do" {
                self.nothing_to_do(&m).await;
                continue;
            }
            let Some(a) = vm.as_ref().and_then(|v| self.agents.get_mut(v)) else {
                continue;
            };
            if ty == "ready-for-review" {
                if let Some(r) = ready_of(&m)
                    && a.checked.as_deref() != Some(r.id.as_str())
                {
                    a.ready = Some(r);
                }
                a.nudges = 0;
                let vm = a.vm.clone();
                self.save(&vm);
            }
        }
    }

    /// A `nothing-to-do` from a worker: on a ticket a schedule made, it's
    /// done, with the worker's text as the reason (the pass removes its VM,
    /// as on a merge). On any other ticket it's refused, and the worker told.
    async fn nothing_to_do(&mut self, m: &Value) {
        let text = m["body"]["text"].as_str().unwrap_or_default().to_string();
        let agent = agent_ref(m)
            .and_then(|vm| self.agents.get(&vm))
            .filter(|a| m["from"].as_str() == Some(&format!("{}:{}", a.role, a.vm)))
            .map(|a| (a.vm.clone(), a.ticket.clone()));
        let Some((vm, id)) = agent else {
            self.event(json!({"event": "nothing-to-do.refused", "from": m["from"],
                "reason": "it isn't on a ticket regisseur knows"}));
            return;
        };
        let t = self.tickets.get(&id).and_then(|t| t.as_ref().ok()).cloned();
        let refused = match &t {
            None => Some(format!("{id} isn't a ticket regisseur can read")),
            Some(t)
                if !t
                    .origin
                    .as_deref()
                    .is_some_and(|o| ticket::schedule_of(o).is_some()) =>
            {
                Some(format!(
                    "nothing-to-do is for a ticket a schedule made, and {id} wasn't: do the work and open a pull request, or ask the human"
                ))
            }
            Some(t) if t.state != State::InFlight || t.pull_request.is_some() => Some(format!(
                "{id} is {}{}: nothing-to-do is for a run still in flight with no pull request",
                t.state,
                if t.pull_request.is_some() {
                    " with a pull request"
                } else {
                    ""
                }
            )),
            Some(_) => None,
        };
        if let Some(reason) = refused {
            self.event(
                json!({"event": "nothing-to-do.refused", "ticket": id, "vm": vm, "reason": reason}),
            );
            if let Err(e) = self
                .home()
                .send("not-ready", &vm, &[], &json!({"reason": reason}))
                .await
            {
                self.event(
                    json!({"event": "error", "vm": vm, "error": format!("sending not-ready: {e}")}),
                );
            }
            return;
        }
        let t = t.unwrap();
        let reason = format!("nothing to do: {text}");
        self.event(
            json!({"event": "nothing-to-do", "ticket": id, "vm": vm, "text": text,
            "refs": m["body"]["refs"]}),
        );
        if let Err(e) = self
            .set(&t, State::Done, None, Some(reason.clone()), &reason)
            .await
        {
            self.event(json!({"event": "error", "ticket": id, "error": e}));
        }
    }

    /// A `propose-ticket`: written as a draft if it passes the same checks
    /// as the human's `write`, and the proposer is told which, with `proposed`.
    async fn propose(&mut self, m: &Value) {
        let from = m["from"].as_str().unwrap_or_default();
        let (role, vm) = from.split_once(':').unwrap_or_default();
        let id = m["body"]["id"].as_str().unwrap_or_default().to_string();
        let on = self
            .agents
            .get(vm)
            .filter(|a| a.role == role)
            .map(|a| a.ticket.clone());
        let result = match on {
            None => Err(format!("{from} isn't on a ticket regisseur knows")),
            Some(on) => {
                let proposal = Proposal {
                    body: m["body"].clone(),
                    role: role.to_string(),
                    vm: vm.to_string(),
                    on,
                };
                self.author(&Op::Propose(proposal)).await
            }
        };
        let (body, refs) = proposed_body(&id, &result, self.work.as_ref().map(|w| w.url.as_str()));
        if let Err(e) = &result {
            self.event(json!({"event": "proposal.refused", "ticket": id, "vm": vm, "reason": e}));
        }
        if let Err(e) = self.home().send("proposed", vm, &refs, &body).await {
            self.event(
                json!({"event": "error", "vm": vm, "error": format!("sending proposed: {e}")}),
            );
        }
    }

    async fn report(&mut self, report: Report) {
        match report {
            Report::Inbox {
                vm,
                wait_id,
                result,
            } => self.inbox(vm, wait_id, result),
            Report::Progress(p) => {
                let Some(a) = self.agents.get_mut(&p.vm) else {
                    return;
                };
                let started = p.in_turn && !a.in_turn;
                let before = (a.turns, a.tokens);
                // The runner's own fields; the rest are regisseur's.
                a.session = p.session;
                // `pending` and `seen` are regisseur's own.
                let took_held = a.pending.iter().any(|m| {
                    crate::runner::held(m)
                        && m["id"]
                            .as_str()
                            .is_some_and(|i| p.taken.iter().any(|t| t == i))
                });
                crate::inbox::taken(a, &p.taken);
                let ack = took_held
                    .then(|| crate::inbox::ack_point(a, a.seen.clone()))
                    .flatten();
                a.turns = p.turns;
                a.tokens = p.tokens;
                a.in_turn = p.in_turn;
                a.turn_messages = p.turn_messages;
                if matches!(a.status, Status::Blocked { .. }) {
                    a.in_turn = false;
                    a.turn_messages.clear();
                }
                a.failures = p.failures;
                a.note_turn = p.note_turn;
                a.turn_for = p.turn_for;
                // A note isn't an answer: a question it was waiting on stays
                // open through a turn of notes.
                // A turn that an answer didn't start doesn't end a wait on a
                // room question: only the answer in the room does.
                let answered = started && !a.note_turn && a.asks.is_empty();
                if answered {
                    a.asked = None;
                }
                let (vm, ticket, turns) = (a.vm.clone(), a.ticket.clone(), a.turns);
                let note_turn = started && a.note_turn;
                let turn_for = a.turn_for.clone();
                let after = (a.turns, a.tokens);
                self.save(&vm);
                // The held messages it took are now saved as taken: mime may
                // drop them.
                if let Some(id) = ack
                    && let Err(e) = self.home().ack(&vm, &id).await
                {
                    eprintln!("regisseur: {vm}: acknowledging {id}: {e}");
                }
                if answered {
                    self.wait_end(&vm, "answer", Some("question"));
                }
                if started {
                    self.event(json!({"event": "turn.started", "vm": vm, "ticket": ticket, "turn": turns + 1, "note": note_turn, "for": turn_for}));
                }
                // A note wakes an agent in review: the ticket is in flight
                // for the turn, and goes back after it unless it pushed.
                if note_turn && self.ticket_state(&ticket) == Some(State::Review) {
                    if let Some(a) = self.agents.get_mut(&vm) {
                        a.woken = true;
                    }
                    self.save(&vm);
                    if let Some(Ok(t)) = self.tickets.get(&ticket).cloned() {
                        let pr = t.pull_request.clone();
                        if let Err(e) = self
                            .set(&t, State::InFlight, pr, None, "a note from the human")
                            .await
                        {
                            self.event(json!({"event": "error", "ticket": ticket, "error": e}));
                        }
                    }
                }
                if before != after {
                    self.close_notes(&vm).await;
                }
            }
            Report::Turn {
                vm,
                outcome,
                asked,
                room_asked,
                ready,
                seconds,
                failure,
                moved,
            } => {
                let state = self
                    .agents
                    .get(&vm)
                    .and_then(|a| self.ticket_state(&a.ticket));
                let Some(a) = self.agents.get_mut(&vm) else {
                    return;
                };
                // A turn of notes that asked nothing leaves its question open.
                let note_turn = a.note_turn;
                let was_asked = a.asked.is_some();
                // Questions it posted to a room are open until an answer in
                // the room closes them, which may be in `pending` already.
                let had_asks = !a.asks.is_empty();
                for q in room_asked.iter() {
                    if !a.asks.contains(q) {
                        a.asks.push(q.clone());
                    }
                }
                let pending = a.pending.clone();
                let closed_now = !crate::inbox::close_asks(a, &pending).is_empty();
                // What it waits on: its oldest open room question, else a
                // direct one it asked.
                let asked = match a.asks.first() {
                    Some(q) => Some(q.clone()),
                    None => asked.filter(|q| !room_asked.contains(q)),
                };
                let room_end = (had_asks || closed_now) && asked.is_none();
                if asked.is_some() || !note_turn || room_end {
                    a.asked = asked.clone();
                }
                let new_wait = asked
                    .clone()
                    .filter(|q| a.waiting.as_ref().is_none_or(|w| w.message != *q));
                let drop_q = asked.is_none() && (!note_turn || room_end);
                if asked.is_some() || ready.is_some() {
                    a.nudges = 0;
                }
                // Woken out of review, it answered and pushed nothing: back.
                let turn_ok = outcome.as_ref().is_some_and(|o| !o.failed);
                let back = lifecycle::back_to_review(
                    a.woken,
                    turn_ok,
                    moved,
                    ready.is_some(),
                    asked.is_some(),
                );
                if a.woken && turn_ok {
                    a.woken = false;
                }
                let excused = note_turn && was_asked;
                // In case system's inbox lost it: regisseur stopped between
                // taking the message and saving what it said.
                if let Some(m) = &ready
                    && let Some(r) = ready_of(m)
                    && !a.ready_counts()
                    && a.checked.as_deref() != Some(r.id.as_str())
                    && state == Some(State::InFlight)
                {
                    a.ready = Some(r);
                }
                let nudge = asked.is_none()
                    && ready.is_none()
                    && !a.ready_counts()
                    && crate::runner::only_proposed(&a.pending)
                    && a.status == Status::Active
                    && !a.delivers_messages()
                    && state == Some(State::InFlight)
                    && !back
                    && !excused
                    && turn_ok;
                if nudge {
                    a.nudges += 1;
                }
                a.idle_since = Some(self.clock.epoch());
                let (nudges, ticket, role, turn) =
                    (a.nudges, a.ticket.clone(), a.role.clone(), a.turns);
                self.save(&vm);
                if let Some(id) = new_wait {
                    self.wait_start(&vm, id, "question");
                } else if drop_q {
                    self.wait_end(&vm, "answer", Some("question"));
                }
                let ended = turn_ended_event(
                    &vm,
                    &ticket,
                    &role,
                    turn,
                    seconds,
                    outcome.as_ref(),
                    &asked,
                    ready.is_some(),
                    failure.as_deref(),
                );
                self.event(ended);
                if back && let Some(Ok(t)) = self.tickets.get(&ticket).cloned() {
                    let pr = t.pull_request.clone();
                    if let Err(e) = self
                        .set(
                            &t,
                            State::Review,
                            pr,
                            None,
                            "answered a note, nothing pushed",
                        )
                        .await
                    {
                        self.event(json!({"event": "error", "ticket": ticket, "error": e}));
                    }
                }
                if nudge && nudges >= 2 {
                    self.block(&vm, "no-progress", "it ended its turn twice without asking a question or sending ready-for-review".into());
                } else if nudge {
                    let reason = "You ended your turn without asking a question or sending ready-for-review. Carry on with the task, ask the human if you're blocked, or, when the pull request is open and pushed, send ready-for-review to system.";
                    self.event(not_ready_event(&ticket, &vm, reason, "nudge"));
                    let body = json!({"reason": reason});
                    if let Err(e) = self.home().send("not-ready", &vm, &[], &body).await {
                        self.event(json!({"event": "error", "vm": vm, "error": format!("sending not-ready: {e}")}));
                    }
                }
            }
            Report::Blocked { vm, kind, reason } => self.block(&vm, kind, reason),
            Report::ParkReady { vm } => self.park(&vm).await,
            // Its saved state already says it's in a turn, so `Progress`
            // won't see a start: said here, with what it's for.
            Report::Redo { vm } => {
                if let Some(a) = self.agents.get(&vm) {
                    let e = json!({"event": "turn.started", "vm": vm, "ticket": a.ticket,
                        "turn": a.turns + 1, "note": a.note_turn, "for": a.turn_for, "redo": true});
                    self.event(e);
                }
            }
            Report::Busy { vm } => {
                self.asking.remove(&vm);
                self.busy.insert(vm, self.clock.instant());
            }
            Report::WakeNeeded { vm } => {
                match self.agents.get(&vm).map(|a| a.status.clone()) {
                    Some(Status::Parked) => {
                        if !self.wakes.contains(&vm) {
                            self.wakes.push(vm);
                        }
                    }
                    // Not parked (a park that didn't come to pass): it goes on.
                    Some(Status::Active) => self.tell(&vm, Control::Go),
                    _ => {}
                }
            }
        }
    }

    /// What a wait on `vm`'s inbox came to: its messages are added to
    /// `pending` and saved, then acknowledged (by the next wait's task), and
    /// handed to the runner. Parked, an agent with work pending is woken by
    /// `wake_for_messages`, in this pass.
    fn inbox(&mut self, vm: String, wait_id: u64, result: Result<Vec<Value>, String>) {
        if self.inboxes.get(&vm).map(|i| i.wait_id) != Some(wait_id) {
            return;
        }
        self.inboxes.remove(&vm);
        let Some(a) = self.agents.get_mut(&vm) else {
            return;
        };
        let (ack, delay) = match result {
            Ok(m) => {
                let last = m.last().and_then(|m| m["id"].as_str()).map(String::from);
                let added = crate::inbox::merge(a, m);
                // The human's answer in a room closes its question, whether
                // or not it wakes the agent.
                if !crate::inbox::close_asks(a, &added).is_empty() {
                    self.follow_asks(&vm);
                }
                let saved = added.is_empty() || self.try_save(&vm);
                let last = self
                    .agents
                    .get(&vm)
                    .and_then(|a| crate::inbox::ack_point(a, last));
                if !added.is_empty() {
                    self.tell(&vm, Control::Messages(added));
                }
                // Unsaved isn't acknowledged: mime keeps it, and a later
                // acknowledgement, after a save that works, covers it.
                if saved {
                    (last, 0)
                } else {
                    (None, crate::inbox::WAIT_ERROR)
                }
            }
            Err(e) => {
                eprintln!("regisseur: {vm}: waiting on its inbox: {e}");
                (None, crate::inbox::WAIT_ERROR)
            }
        };
        self.start_inbox(&vm, ack, delay);
    }

    /// Its room questions changed: it waits on the oldest still open, or the
    /// wait is over.
    fn follow_asks(&mut self, vm: &str) {
        let Some(a) = self.agents.get_mut(vm) else {
            return;
        };
        match a.asks.first().cloned() {
            Some(q) => {
                a.asked = Some(q.clone());
                if a.waiting.as_ref().is_none_or(|w| w.message != q) {
                    self.wait_start(vm, q, "question");
                } else {
                    self.save(vm);
                }
            }
            None => {
                a.asked = None;
                self.wait_end(vm, "answer", Some("question"));
            }
        }
    }

    /// Starts the next wait on `vm`'s inbox, from its place.
    fn start_inbox(&mut self, vm: &str, ack: Option<String>, delay: u64) {
        let Some(a) = self.agents.get(vm) else {
            return;
        };
        let place = crate::inbox::place(a);
        let inbox = crate::inbox::Inbox::start(
            self.home().clone(),
            self.reports.clone(),
            vm.to_string(),
            place,
            ack,
            delay,
        );
        if let Some(old) = self.inboxes.insert(vm.to_string(), inbox) {
            old.stop();
        }
    }

    /// Parked agents with a message to start a turn on (not only a
    /// `proposed`) are woken, in the order they have them.
    fn wake_for_messages(&mut self) {
        let due: Vec<String> = self
            .agents
            .values()
            .filter(|a| a.status == Status::Parked && !crate::runner::only_proposed(&a.pending))
            .filter(|a| self.ticket_state(&a.ticket).is_some_and(|s| !s.finished()))
            .filter(|a| !self.wakes.contains(&a.vm))
            .map(|a| a.vm.clone())
            .collect();
        self.wakes.extend(due);
    }

    /// Closes the agent's inbox to notes once its budget is spent: a note
    /// costs a turn it can't have, so mime refuses it, with the reason.
    async fn close_notes(&mut self, vm: &str) {
        let Some(a) = self.agents.get(vm) else { return };
        // Parked, its VM is stopped and can't be attached to again; waking
        // attaches it with the config as it is then (`attach_config`, which
        // includes closed notes), so a closing while parked isn't lost.
        if a.status == Status::Parked {
            return;
        }
        let Some(role) = self.instance.as_ref().and_then(|i| i.roles.get(&a.role)) else {
            return;
        };
        let Some(reason) = role.budget.refuses_notes(a.turns, a.tokens) else {
            return;
        };
        let (vm, role) = (vm.to_string(), a.role.clone());
        let config = self.instance.as_ref().unwrap().mime_config(&role);
        let attached = match config {
            Ok(mut c) => {
                c["closed"] = json!({"note": reason});
                self.home().attach(&vm, &role, &c).await
            }
            Err(e) => Err(e),
        };
        if let Err(e) = attached {
            self.event(json!({"event": "error", "vm": vm, "error": format!("closing notes: {e}")}));
        }
    }

    /// The ticket of the same role, running, that keeps `t` waiting, if the
    /// role delivers messages: one at a time.
    fn held_by(&self, t: &Ticket) -> Option<(String, String)> {
        let inst = self.instance.as_ref()?;
        let (role, _) = inst.assign(t.role.as_deref(), t.repo.as_deref()).ok()?;
        if !inst.delivers_messages(&role) {
            return None;
        }
        self.agents
            .values()
            .find(|a| {
                a.role == role
                    && a.ticket != t.id
                    && matches!(a.status, Status::Active | Status::Parked)
            })
            .map(|a| (role.clone(), a.ticket.clone()))
    }

    /// Notes a state change of a ticket that someone proposed, to tell them
    /// once the pass is over (`notify-proposer`).
    fn notice(&self, e: &Value) {
        if !self
            .instance
            .as_ref()
            .is_some_and(|i| i.settings().has_rule("notify-proposer"))
        {
            return;
        }
        let id = e["ticket"].as_str().unwrap_or_default();
        let discarded = e["event"] == "ticket.discarded";
        if e["event"] != "ticket.state" && !discarded {
            return;
        }
        let origin = e["origin"]
            .as_str()
            .map(String::from)
            .or_else(|| self.tickets.get(id)?.as_ref().ok()?.origin.clone());
        let followers: Vec<String> = match e["followers"].as_array() {
            Some(f) => f
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            None => self
                .tickets
                .get(id)
                .and_then(|t| t.as_ref().ok())
                .map(|t| t.followers.clone())
                .unwrap_or_default(),
        };
        if origin.is_none() && followers.is_empty() {
            return;
        }
        let to = if discarded {
            "discarded"
        } else {
            e["to"].as_str().unwrap_or_default()
        };
        // The states worth telling: not in-flight, nor a draft written.
        if ![
            "queued",
            "review",
            "done",
            "blocked",
            "cancelled",
            "discarded",
        ]
        .contains(&to)
        {
            return;
        }
        self.notices.lock().unwrap().push(json!({
            "ticket": id, "to": to, "origin": origin, "followers": followers, "why": e["why"],
        }));
    }

    /// A lead just attached as a follower hears where the ticket stands, as if
    /// it had been there: the in-review or blocked notice, to it alone.
    async fn catch_up(&mut self, id: &str, lead: &str) {
        if !self
            .instance
            .as_ref()
            .is_some_and(|i| i.settings().has_rule("notify-proposer"))
        {
            return;
        }
        let Some(t) = self.tickets.get(id).and_then(|t| t.as_ref().ok()) else {
            return;
        };
        let (to, why) = match t.state {
            State::Review if t.pull_request.is_some() => ("review", None),
            State::Blocked => ("blocked", t.reason.clone()),
            _ => return,
        };
        self.notices.lock().unwrap().push(json!({
            "ticket": id, "to": to, "origin": null, "followers": [lead],
            "why": why, "attached": true,
        }));
        self.notify().await;
    }

    /// `notify-proposer`: tells each proposer still running what became of
    /// their ticket, with `progress` from system.
    async fn notify(&mut self) {
        let notices = std::mem::take(&mut *self.notices.lock().unwrap());
        for n in notices {
            let (id, to) = (
                n["ticket"].as_str().unwrap_or_default(),
                n["to"].as_str().unwrap_or_default(),
            );
            // The proposer and the followers, those still running: the VM is
            // there, and it's not blocked or gone.
            let mut vms: Vec<String> = vec![];
            if let Some((role, vm)) = n["origin"].as_str().and_then(ticket::proposer)
                && self
                    .agents
                    .get(vm)
                    .is_some_and(|a| a.role == role && a.status == Status::Active)
                && self.vm_alive(vm)
            {
                vms.push(vm.to_string());
            }
            for lead in n["followers"].as_array().into_iter().flatten() {
                let lead = lead.as_str().unwrap_or_default();
                if let Some(a) = self
                    .agents
                    .values()
                    .find(|a| a.ticket == lead && a.status == Status::Active)
                    && self.vm_alive(&a.vm)
                    && !vms.contains(&a.vm)
                {
                    vms.push(a.vm.clone());
                }
            }
            if vms.is_empty() {
                continue;
            }
            let t = self.tickets.get(id).and_then(|t| t.as_ref().ok());
            let pr = t.and_then(|t| t.pull_request.clone());
            let number = pr
                .as_deref()
                .and_then(|p| p.rsplit('/').next())
                .map(|n| format!("#{n}"));
            let mut text = match to {
                "discarded" => format!("{id} is discarded: the human threw the draft away"),
                _ => format!("{id} is {}", if to == "review" { "in review" } else { to }),
            };
            match (to, &number) {
                ("review", Some(n)) => text.push_str(&format!(": pull request {n}")),
                ("done", Some(n)) => text.push_str(&format!(": pull request {n} was merged")),
                // Done with no pull request: a run that found nothing to do, and said so.
                ("done", None) => {
                    if let Some(why) = n["why"].as_str().filter(|w| !w.is_empty()) {
                        text.push_str(&format!(": {why}"));
                    }
                }
                ("blocked" | "cancelled", _) => {
                    if let Some(why) = n["why"].as_str().filter(|w| !w.is_empty()) {
                        text.push_str(&format!(": {why}"));
                    }
                }
                _ => {}
            }
            let mut refs = Vec::new();
            if to != "discarded"
                && let Some(r) = self.work.as_ref().and_then(|w| github_repo(&w.url))
            {
                refs.push(format!("https://github.com/{r}/blob/HEAD/tickets/{id}.md"));
            }
            refs.extend(pr);
            for vm in &vms {
                match self
                    .home()
                    .send("progress", vm, &refs, &json!({"text": text}))
                    .await
                {
                    Ok(_) => {
                        let mut e = json!({"event": "proposer.notified", "ticket": id, "vm": vm, "to": to});
                        if n["attached"] == true {
                            e["why"] = json!("attached");
                        }
                        self.event(e);
                    }
                    Err(e) => self.event(
                        json!({"event": "error", "vm": vm, "error": format!("sending progress: {e}")}),
                    ),
                }
            }
        }
    }

    fn ticket_state(&self, id: &str) -> Option<State> {
        self.tickets
            .get(id)
            .and_then(|t| t.as_ref().ok())
            .map(|t| t.state)
    }

    /// Stops the agent, keeping its VM; the pass sets the ticket blocked.
    fn block(&mut self, vm: &str, kind: &str, reason: String) {
        self.stop_runner(vm);
        let Some(a) = self.agents.get_mut(vm) else {
            return;
        };
        if !matches!(a.status, Status::Active | Status::Parked) {
            return;
        }
        a.parked_since = None;
        a.parked_reason = None;
        a.parked_at = None;
        // A blocked agent never runs again: no turn is left to redo.
        a.in_turn = false;
        a.turn_messages.clear();
        a.status = Status::Blocked {
            reason: reason.clone(),
            kind: kind.to_string(),
        };
        let ticket = a.ticket.clone();
        self.save(vm);
        self.event(json!({"event": "agent.blocked", "vm": vm, "ticket": ticket, "reason": reason, "kind": kind}));
    }

    fn stop_runner(&mut self, vm: &str) {
        self.ctls.remove(vm);
        self.asking.remove(vm);
        self.wakes.retain(|v| v != vm);
        if let Some(i) = self.inboxes.remove(vm) {
            i.stop();
        }
        if let Some(stop) = self.runners.remove(vm) {
            let _ = stop.send(true);
        }
    }

    // ---- Parking and waking ----

    fn tell(&self, vm: &str, c: Control) {
        if let Some(tx) = self.ctls.get(vm) {
            let _ = tx.send(c);
        }
    }

    /// Agents whose VMs run: what slots count.
    fn running(&self) -> usize {
        self.agents.values().filter(|a| a.holds_slot()).count()
    }

    /// The home host.
    fn home(&self) -> &Host {
        &self.hosts[0].host
    }

    /// An agent saved on a host the configuration no longer lists (removed,
    /// or renamed) is on an unknown host: it gets a place-holder that is
    /// never reachable, so nothing is concluded about it and nothing is
    /// called for it. One event names each such host and its agents.
    fn adopt_unlisted(&mut self) {
        let mut unlisted: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for a in self.agents.values() {
            if let Some(h) = &a.host
                && !self.hosts.iter().any(|p| p.host.name == *h)
            {
                unlisted.entry(h.clone()).or_default().push(a.vm.clone());
            }
        }
        for (name, vms) in unlisted {
            let mut p = Pooled::new(Host {
                name: name.clone(),
                // Never run: the host is never reachable.
                sudo: vec!["/bin/false".into()],
                instance: self.home().instance.clone(),
                remote: None,
            });
            p.reachable = false;
            p.looked = true;
            p.unlisted = true;
            self.hosts.push(p);
            self.event(json!({"event": "host.unlisted", "host": name, "vms": vms,
                "error": "agents are recorded on a host the configuration doesn't list; nothing is done for them"}));
        }
    }

    /// The index of the host an agent's VM is on: the home host's (0) for an
    /// agent with none recorded, or one whose host is no longer listed.
    fn host_index(&self, vm: &str) -> usize {
        self.agents
            .get(vm)
            .and_then(|a| a.host.as_deref())
            .and_then(|n| self.hosts.iter().position(|h| h.host.name == n))
            .unwrap_or(0)
    }

    /// The host the agent's VM is on: every call about a VM goes to it.
    fn host_of(&self, vm: &str) -> &Host {
        &self.hosts[self.host_index(vm)].host
    }

    fn vms_of(&self, vm: &str) -> &Vms {
        &self.hosts[self.host_index(vm)].vms
    }

    /// Whether the VM runs, as its host last said. A host that can't be asked
    /// says nothing: its VMs aren't taken to run, and aren't touched.
    fn vm_alive(&self, vm: &str) -> bool {
        let h = &self.hosts[self.host_index(vm)];
        h.usable() && h.vms.vm_alive(vm)
    }

    /// Whether the agent's host can be asked.
    fn reachable(&self, vm: &str) -> bool {
        self.hosts[self.host_index(vm)].usable()
    }

    /// The host of a VM, for a call about it: an error, with no call made,
    /// while the host can't be asked. The loop never waits on a host that's down.
    fn up(&self, vm: &str) -> Result<Called<'_>, String> {
        let i = self.host_index(vm);
        let h = &self.hosts[i];
        if h.usable() && !self.found_down.lock().unwrap().iter().any(|(d, _)| *d == i) {
            Ok(Called {
                host: &h.host,
                index: i,
                down: &self.found_down,
            })
        } else {
            Err(format!("host {} is unreachable", h.host.name))
        }
    }

    /// Applies what calls found out: each host one of them found unreachable
    /// takes a failed look, and its look task is nudged to ask again soon.
    fn apply_found_down(&mut self) {
        let found = std::mem::take(&mut *self.found_down.lock().unwrap());
        let mut done = HashSet::new();
        for (i, e) in found {
            if done.insert(i) {
                self.apply_look(i, 0, Err(e));
                if let Some(n) = self.look_now.get(i) {
                    n.notify_one();
                }
            }
        }
    }

    fn mark_stopped(&mut self, vm: &str) {
        let i = self.host_index(vm);
        self.hosts[i].vms.running.remove(vm);
        self.hosts[i].vms.stopped.insert(vm.to_string());
        self.hosts[i].changed();
        self.look_soon(vm);
    }

    fn mark_running(&mut self, vm: &str) {
        let i = self.host_index(vm);
        self.hosts[i].vms.stopped.remove(vm);
        self.hosts[i].vms.running.insert(vm.to_string());
        self.hosts[i].changed();
        self.look_soon(vm);
    }

    /// Agents whose VMs run on host `i`.
    fn running_on(&self, i: usize) -> usize {
        self.agents
            .values()
            .filter(|a| a.holds_slot() && self.host_index(&a.vm) == i)
            .count()
    }

    /// The slots host `i` has free for this regisseur, if jete limits them:
    /// its `max_vms` less every VM running, others' included. An unreachable
    /// host has none.
    fn host_free(&self, i: usize) -> Option<usize> {
        let h = &self.hosts[i];
        if !h.usable() {
            return Some(0);
        }
        h.vms
            .host_max
            .map(|max| max.saturating_sub(h.others + self.running_on(i)))
    }

    /// Whether host `i` has no slot for another VM, as jete said at the last
    /// look or by refusing since.
    fn host_full(&self, i: usize) -> bool {
        self.hosts[i].refused || self.host_free(i) == Some(0)
    }

    /// The host a new agent goes to: the reachable one with the most free
    /// slots (one without a limit has the most), the home host on a tie,
    /// leaving out those in `tried`. None if no host has a slot.
    fn pick_host(&self, tried: &[usize]) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        for i in 0..self.hosts.len() {
            if tried.contains(&i) || self.host_full(i) {
                continue;
            }
            let free = self.host_free(i).unwrap_or(usize::MAX);
            if best.is_none_or(|(_, f)| free > f) {
                best = Some((i, free));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Whether a queued ticket could start on some host now: one has a slot
    /// that no wake that waits is owed.
    fn some_host_has_slot(&self) -> bool {
        (0..self.hosts.len()).any(|i| {
            !self.host_full(i)
                && self
                    .host_free(i)
                    .is_none_or(|free| free > self.waiting_wakes_on(Some(i)))
        })
    }

    /// Wakes that wait for a slot: parked agents with a message, on a ticket
    /// that goes on. A queued ticket doesn't take the slot ahead of them.
    fn waiting_wakes(&self) -> usize {
        self.waiting_wakes_on(None)
    }

    /// Those on host `on`, if one is given.
    fn waiting_wakes_on(&self, on: Option<usize>) -> usize {
        self.wakes
            .iter()
            .filter_map(|vm| self.agents.get(vm))
            .filter(|a| on.is_none_or(|i| self.host_index(&a.vm) == i))
            .filter(|a| a.status == Status::Parked)
            // One that keeps failing holds back no queued ticket.
            .filter(|a| !self.wake_failing.contains_key(&a.vm))
            .filter(|a| {
                self.ticket_state(&a.ticket)
                    .is_some_and(|s| !s.finished() && s != State::Blocked)
            })
            .count()
    }

    fn parked(&self) -> usize {
        self.agents
            .values()
            .filter(|a| a.status == Status::Parked)
            .count()
    }

    fn max_agents(&self) -> usize {
        self.instance
            .as_ref()
            .map_or(usize::MAX, |i| i.settings().max_agents)
    }

    /// Whether there's room to park: the disk's free space. If not, says so
    /// (at most every ten minutes per agent).
    fn disk_allows(&mut self, a: &Agent, why: &str) -> bool {
        let reason = match crate::parking::free_bytes(&self.vm_dir) {
            Ok(free) if free >= self.min_free => return true,
            Ok(free) => format!(
                "{} MiB free on {}, under the {} MiB floor",
                free >> 20,
                self.vm_dir.display(),
                self.min_free >> 20
            ),
            Err(e) => format!("free space unknown: {e}"),
        };
        let due = self
            .skipped
            .get(&a.vm)
            .is_none_or(|t| self.clock.since(*t) >= Duration::from_secs(600));
        if due {
            self.skipped.insert(a.vm.clone(), self.clock.instant());
            self.event(
                json!({"event": "parking.skipped", "vm": a.vm, "ticket": a.ticket,
                "role": a.role, "why": why, "reason": reason}),
            );
        }
        false
    }

    /// Asks `a`'s runner whether it's idle, to park it: the first step of
    /// the handshake.
    fn ask_to_park(&mut self, a: &Agent, why: &str) {
        if !self.ctls.contains_key(&a.vm) || self.asking.contains_key(&a.vm) {
            return;
        }
        // Work pending: not idle, whatever `a` was when it was looked at.
        if self
            .agents
            .get(&a.vm)
            .is_some_and(|a| !crate::runner::only_proposed(&a.pending))
        {
            return;
        }
        if !self.disk_allows(a, why) {
            return;
        }
        self.asking.insert(a.vm.clone(), why.to_string());
        self.tell(&a.vm, Control::ParkIfIdle { turns: a.turns });
    }

    /// The runner said `park-ready`: stop the VM, record it parked.
    async fn park(&mut self, vm: &str) {
        let why = self.asking.remove(vm);
        let Some(a) = self.agents.get(vm).cloned() else {
            return;
        };
        let (Some(why), Status::Active) = (why, &a.status) else {
            self.tell(vm, Control::Go);
            return;
        };
        // A message came in since it was asked: not parked after all.
        if !crate::runner::only_proposed(&a.pending) {
            self.tell(vm, Control::Go);
            return;
        }
        let stopped = match self.up(vm) {
            Ok(h) => h.vm_stop(vm).await,
            Err(e) => Err(e),
        };
        if let Err(e) = stopped {
            self.event(json!({"event": "error", "vm": vm, "ticket": a.ticket, "error": format!("parking it: {e}")}));
            self.busy.insert(vm.to_string(), self.clock.instant());
            self.tell(vm, Control::Go);
            return;
        }
        self.mark_stopped(vm);
        self.record_parked(vm, &why);
    }

    fn record_parked(&mut self, vm: &str, why: &str) {
        // Woken for regisseur's work before: that's done or moot now.
        self.woken_for.remove(vm);
        let Some(a) = self.agents.get_mut(vm) else {
            return;
        };
        a.status = Status::Parked;
        a.parked_since = Some(self.clock.now());
        a.parked_reason = Some(why.to_string());
        a.parked_at = Some(self.clock.epoch());
        let (ticket, role) = (a.ticket.clone(), a.role.clone());
        self.save(vm);
        self.event(json!({"event": "agent.parked", "vm": vm, "ticket": ticket, "role": role, "reason": why}));
    }

    /// The config mime is attached with: the role's, and its notes closed if
    /// its budget is spent.
    fn attach_config(&self, a: &Agent) -> Result<Value, String> {
        let inst = self.instance.as_ref().ok_or("no instance")?;
        let mut c = inst.mime_config(&a.role)?;
        if let Some(role) = inst.roles.get(&a.role)
            && let Some(reason) = role.budget.refuses_notes(a.turns, a.tokens)
        {
            c["closed"] = json!({"note": reason});
        }
        Ok(c)
    }

    /// Wakes a parked agent: boot, credentials, mime, active, `go`. If a step
    /// fails the VM is stopped again, so no slot is held by half a wake.
    async fn wake(&mut self, a: &Agent) -> Result<(), String> {
        let inst = self.instance.as_ref().ok_or("no instance")?;
        let r = inst
            .roles
            .get(&a.role)
            .ok_or_else(|| format!("no role {}", a.role))?;
        let rules = r.allow.clone();
        let harness = Harness::get(&a.harness)?;
        let claude = harness.credentials.iter().any(|c| c == "claude");
        let app = self.role_app(&a.role)?;
        let (scope, read_only) = self.github_scope(&a.role, &a.repo);
        let statics = inst.static_credentials(&a.role);
        let config = self.attach_config(a)?;
        let vm = a.vm.as_str();
        // A wake cut short left it running: start again from stopped.
        if self.vm_alive(vm) {
            self.up(vm)?.vm_stop(vm).await?;
            self.mark_stopped(vm);
        }
        self.up(vm)?.vm_start(vm, &rules).await?;
        self.mark_running(vm);
        let ready = async {
            self.up(vm)?
                .credentials(vm, claude, &statics, Some((&app, &scope, read_only)))
                .await?;
            self.up(vm)?.attach(vm, &a.role, &config).await
        }
        .await;
        if let Err(e) = ready {
            if let Ok(h) = self.up(vm)
                && h.vm_stop(vm).await.is_ok()
            {
                self.mark_stopped(vm);
            }
            return Err(e);
        }
        self.refreshed.insert(vm.to_string(), self.clock.instant());
        let Some(agent) = self.agents.get_mut(vm) else {
            return Ok(());
        };
        let was = agent.parked_reason.take();
        agent.parked_since = None;
        agent.parked_at = None;
        agent.status = Status::Active;
        agent.woken_at = Some(self.clock.epoch());
        // Idle from now: one woken for nothing parks again by its policy.
        agent.idle_since = Some(self.clock.epoch());
        let (ticket, role) = (agent.ticket.clone(), agent.role.clone());
        self.save(vm);
        self.wake_tries.remove(vm);
        let failing = self.wake_failing.remove(vm).map(|(since, _)| since);
        let woken_for = self.woken_for.get(vm).map(|w| w.why);
        self.event(
            json!({"event": "agent.woken", "vm": vm, "ticket": ticket, "role": role,
            "was_parked_for": was, "for": woken_for, "failing_since": failing}),
        );
        if self.runners.contains_key(vm) {
            self.tell(vm, Control::Go);
        } else if let Err(e) = self.start_runner(vm).await {
            // keep_running tries again.
            self.event(
                json!({"event": "error", "vm": vm, "error": format!("starting its runner: {e}")}),
            );
        }
        Ok(())
    }

    /// Wakes the agents that need it, first come first served, while there
    /// are slots; if none is free, parks one early to make room.
    async fn wakes(&mut self) {
        // By the message each waits on, which orders them by arrival.
        // Those with no message (to bring a branch up to main) after.
        let first = |s: &Self, vm: &String| {
            let id = s
                .agents
                .get(vm)
                .and_then(|a| a.pending.first())
                .and_then(|m| m["id"].as_str().map(String::from));
            (id.is_none(), id.unwrap_or_default())
        };
        let mut queue = self.wakes.clone();
        queue.sort_by_cached_key(|vm| first(self, vm));
        for vm in queue {
            let Some(a) = self.agents.get(&vm).cloned() else {
                self.wakes.retain(|v| *v != vm);
                continue;
            };
            if a.status != Status::Parked {
                self.wakes.retain(|v| *v != vm);
                continue;
            }
            // Its ticket ended: the pass removes the VM, no wake.
            if self.ticket_state(&a.ticket).is_none_or(|s| s.finished()) {
                continue;
            }
            if self
                .wake_tries
                .get(&vm)
                .is_some_and(|(_, not_before)| self.clock.instant() < *not_before)
            {
                continue;
            }
            let hi = self.host_index(&vm);
            // Its disk is on its host: if that host can't be asked, it stays
            // parked, and says why as its wake failure.
            if !self.hosts[hi].usable() {
                if !self
                    .wake_failing
                    .get(&vm)
                    .is_some_and(|f| f.1 == HOST_UNREACHABLE)
                {
                    self.wake_failing
                        .insert(vm.clone(), (self.clock.now(), HOST_UNREACHABLE.into()));
                    self.event(
                        json!({"event": "agent.wake-failing", "vm": vm, "ticket": a.ticket,
                        "error": HOST_UNREACHABLE, "host": self.hosts[hi].host.name,
                        "retry_seconds": POLL.as_secs()}),
                    );
                }
                continue;
            }
            // The host answers again: the failure was that it didn't.
            if self
                .wake_failing
                .get(&vm)
                .is_some_and(|f| f.1 == HOST_UNREACHABLE)
            {
                self.wake_failing.remove(&vm);
                self.wake_tries.remove(&vm);
            }
            let message = !crate::runner::only_proposed(&a.pending);
            if self.running() >= self.max_agents() {
                // No slot: the message waits in the inbox, and it stays
                // parked. Only a message makes room: bringing a branch up,
                // or a wake that keeps failing, waits for a free slot.
                if message && !self.wake_failing.contains_key(&vm) {
                    self.make_room(None);
                }
                break;
            }
            if self.host_full(hi) {
                // Its own host has none: room is made there, and wakes on
                // other hosts go on.
                if message && !self.wake_failing.contains_key(&vm) {
                    self.make_room(Some(hi));
                }
                continue;
            }
            match self.wake(&a).await {
                Ok(()) => self.wakes.retain(|v| *v != vm),
                // The host refused: it waits for a slot, as at max_agents.
                // Not a failure, so no backoff and no error.
                Err(e) if host::no_slot(&e) => {
                    self.hosts[hi].refused = true;
                    continue;
                }
                Err(e) => {
                    let n = self.wake_tries.get(&vm).map_or(0, |t| t.0) + 1;
                    let wait = WAKE_BACKOFF
                        .get(n as usize - 1)
                        .copied()
                        .unwrap_or(WAKE_RETRY);
                    let wait = Duration::from_secs(wait);
                    self.wake_tries
                        .insert(vm.clone(), (n, self.clock.instant() + wait));
                    if n == WAKE_TRIES {
                        // Not given up on: tried again, and shown to the human.
                        self.wake_failing
                            .insert(vm.clone(), (self.clock.now(), e.clone()));
                        self.event(
                            json!({"event": "agent.wake-failing", "vm": vm, "ticket": a.ticket,
                            "error": e, "retry_seconds": WAKE_RETRY}),
                        );
                    } else {
                        if let Some(f) = self.wake_failing.get_mut(&vm) {
                            f.1 = e.clone();
                        }
                        let tries = if n < WAKE_TRIES {
                            format!(" (try {n} of {WAKE_TRIES})")
                        } else {
                            String::new()
                        };
                        self.event(json!({"event": "error", "vm": vm, "ticket": a.ticket,
                            "error": format!("waking it{tries}: {e}")}));
                    }
                    let tick = self.wake.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(wait + Duration::from_millis(100)).await;
                        let _ = tick.send(Event::Tick);
                    });
                }
            }
        }
    }

    /// A wake waits and every slot is held by a running agent: parks the one
    /// idle longest, with the same handshake.
    fn make_room(&mut self, on: Option<usize>) {
        if self
            .asking
            .values()
            .any(|w| w == crate::parking::MAKING_ROOM)
        {
            return;
        }
        let Some(inst) = self.instance.as_ref() else {
            return;
        };
        let running: Vec<Agent> = self
            .agents
            .values()
            .filter(|a| a.status == Status::Active && self.vm_alive(&a.vm))
            .filter(|a| on.is_none_or(|i| self.host_index(&a.vm) == i))
            .filter(|a| self.ctls.contains_key(&a.vm) && !self.asking.contains_key(&a.vm))
            .cloned()
            .collect();
        let cands: Vec<crate::parking::Candidate> = running
            .iter()
            .map(|a| crate::parking::Candidate {
                agent: a,
                has_policy: inst.roles.get(&a.role).is_some_and(|r| r.parking.any()),
            })
            .collect();
        if let Some(a) = crate::parking::to_make_room(&cands, self.clock.epoch()).cloned() {
            self.ask_to_park(&a, crate::parking::MAKING_ROOM);
        }
    }

    /// Parks agents the policy says are idle long enough.
    fn parking_pass(&mut self) {
        let Some(inst) = self.instance.as_ref() else {
            return;
        };
        let now = self.clock.epoch();
        let due: Vec<(Agent, &'static str)> = self
            .agents
            .values()
            .filter(|a| self.vm_alive(&a.vm))
            .filter(|a| crate::runner::only_proposed(&a.pending))
            .filter(|a| {
                self.busy
                    .get(&a.vm)
                    .is_none_or(|t| self.clock.since(*t) >= Duration::from_secs(30))
            })
            .filter_map(|a| {
                let policy = &inst.roles.get(&a.role)?.parking;
                let state = self.ticket_state(&a.ticket)?;
                Some((a.clone(), policy.due(state, a, now)?))
            })
            .collect();
        for (a, key) in due {
            self.ask_to_park(&a, key);
        }
    }

    /// What was recorded against what jete says, each pass. A VM stopped by
    /// a reboot is woken, not left parked: mime's attachments are in `/run`
    /// and went with the reboot, so nothing could reach the agent, and
    /// `mime attach` needs the VM running. The wake goes the normal way:
    /// slot-limited, before the queue. An active agent whose VM is stopped
    /// is parked (`host-restart`) and woken; a parked one that was parked
    /// before the host booted is woken; one parked since is left alone (a
    /// regisseur restart only). A parked agent whose VM runs (a wake cut
    /// short) is stopped again, unless it's about to be woken.
    async fn reconcile_vms(&mut self) {
        let agents: Vec<Agent> = self.agents.values().cloned().collect();
        for a in agents {
            let vm = a.vm.as_str();
            // Nothing is concluded about a VM its host can't be asked about.
            if !self.reachable(vm) {
                continue;
            }
            let stopped = self.vms_of(vm).stopped.contains(vm);
            match a.status {
                Status::Active if stopped => {
                    self.stop_runner(vm);
                    self.record_parked(vm, crate::parking::HOST_RESTART);
                    self.wakes.push(vm.to_string());
                }
                Status::Parked if stopped => {
                    let rebooted = a.parked_reason.as_deref() == Some(crate::parking::HOST_RESTART)
                        || a.parked_at.is_none_or(|t| t < self.clock.boot());
                    if rebooted && !self.wakes.iter().any(|v| v == vm) {
                        self.wakes.push(vm.to_string());
                    }
                }
                Status::Parked if self.vm_alive(vm) && !self.wakes.iter().any(|v| v == vm) => {
                    let stopped = match self.up(vm) {
                        Ok(h) => h.vm_stop(vm).await,
                        Err(e) => Err(e),
                    };
                    match stopped {
                        Ok(()) => self.mark_stopped(vm),
                        Err(e) => self
                            .event(json!({"event": "error", "vm": vm, "ticket": a.ticket,
                            "error": format!("stopping a parked VM that was running: {e}")})),
                    }
                }
                _ => {}
            }
        }
    }

    /// Every agent's VM is attached to this instance's mime. A mime that
    /// starts afresh (`mime@NAME` after the move from `mime.service`, whose
    /// descriptor store went with it) knows no VM. A running agent is
    /// attached at once; a parked one's VM is stopped and can't be, so it's
    /// woken the usual way (`needs_vm`) and parked again once it is
    /// attached.
    async fn ensure_attached(&mut self) {
        let attached = match self.home().attached().await {
            Ok(a) => a,
            Err(e) => {
                self.event(json!({"event": "error", "error": format!("listing mime's VMs: {e}")}));
                return;
            }
        };
        let agents: Vec<Agent> = self.agents.values().cloned().collect();
        for a in agents {
            let vm = a.vm.as_str();
            if !self.reachable(vm) {
                continue;
            }
            if attached.contains(vm) {
                if self.woken_for.get(vm).is_some_and(|w| w.why == "attach") {
                    self.done_with_vm(vm);
                }
                continue;
            }
            match a.status {
                Status::Active if self.vm_alive(vm) => {
                    let done = match self.attach_config(&a) {
                        Ok(c) => self.host_of(vm).attach(vm, &a.role, &c).await,
                        Err(e) => Err(e),
                    };
                    if let Err(e) = done {
                        self.event(json!({"event": "error", "vm": vm, "ticket": a.ticket,
                            "error": format!("attaching it to mime: {e}")}));
                    }
                }
                Status::Parked if self.vms_of(vm).stopped.contains(vm) => {
                    self.needs_vm(&a, "attach");
                }
                _ => {}
            }
        }
    }

    /// The ticket rooms match what the templates and the agents say
    /// (docs/design/rooms.md): `mime room ls` against the rooms there should
    /// be; create, join, leave and close, each idempotent in mime. A failed
    /// call is an event and is tried again next pass. An instance with no
    /// templates makes no call.
    async fn rooms_pass(&mut self) {
        let Some(inst) = &self.instance else { return };
        if inst.room_templates().is_empty() {
            return;
        }
        // What every call is for: (args, why).
        let mut calls: Vec<Vec<String>> = vec![];
        let listed = match self.home().room(&["ls"]).await {
            Ok(t) => crate::rooms::parse_ls(&t),
            Err(e) => Err(e),
        };
        let listed = match listed {
            Ok(l) => l,
            Err(e) => {
                self.event(
                    json!({"event": "error", "error": format!("listing mime's rooms: {e}")}),
                );
                return;
            }
        };
        let inst = self.instance.as_ref().unwrap();
        let mut ids: BTreeSet<&String> = self.tickets.keys().collect();
        ids.retain(|id| matches!(self.tickets.get(*id), Some(Ok(_))));
        for id in ids {
            let Some(Ok(t)) = self.tickets.get(id) else {
                continue;
            };
            let name = format!("ticket:{id}");
            let room = listed.get(&name);
            if room.is_some_and(|r| r.closed) {
                continue;
            }
            if matches!(t.state, State::Done | State::Cancelled) {
                if room.is_some() {
                    calls.push(vec!["close".into(), name]);
                }
                continue;
            }
            // Its agents, whatever their state; the template is its role's.
            let own: Vec<&Agent> = self.agents.values().filter(|a| a.ticket == *id).collect();
            let role = own
                .first()
                .map(|a| a.role.clone())
                .or_else(|| t.role.clone().filter(|_| room.is_some()));
            let Some(tmpl) = role.as_deref().and_then(|r| inst.room_template(r)) else {
                continue;
            };
            let up = |a: &Agent| {
                a.status == Status::Active && (!self.reachable(&a.vm) || self.vm_alive(&a.vm))
            };
            let member = |a: &Agent| format!("{}:{}", a.role, a.vm);
            let mut facts = crate::rooms::Facts {
                // A stopped (blocked) agent isn't in the room.
                agents: own
                    .iter()
                    .filter(|a| !matches!(a.status, Status::Blocked { .. }))
                    .map(|a| member(a))
                    .collect(),
                ..Default::default()
            };
            facts.proposer = t.origin.as_deref().and_then(|o| {
                let (role, vm) = ticket::proposer(o)?;
                let a = self.agents.get(vm)?;
                (a.role == role && up(a)).then(|| o.to_string())
            });
            // A follower is the running agent of its lead ticket; it follows
            // nothing once that ticket's agent stops.
            facts.followers = t
                .followers
                .iter()
                .filter_map(|lead| {
                    self.agents
                        .values()
                        .find(|a| a.ticket == *lead && up(a))
                        .map(member)
                })
                .collect();
            for m in &tmpl.members {
                if !crate::rooms::WORDS.contains(&m.who.as_str()) {
                    facts.roles.insert(
                        m.who.clone(),
                        self.agents
                            .values()
                            .filter(|a| a.role == m.who && up(a))
                            .map(member)
                            .collect(),
                    );
                }
            }
            let want = crate::rooms::members(tmpl, &facts);
            if room.is_none() {
                calls.push(vec!["create".into(), name.clone()]);
            }
            let have = room.map(|r| &r.members);
            for (m, rights) in &want {
                if have.and_then(|h| h.get(m)) != Some(rights) {
                    let mut c = vec!["join".to_string(), name.clone(), m.clone()];
                    c.extend(rights.join_args());
                    calls.push(c);
                }
            }
            for m in have.into_iter().flat_map(|h| h.keys()) {
                if !want.contains_key(m) {
                    calls.push(vec!["leave".into(), name.clone(), m.clone()]);
                }
            }
        }
        for c in calls {
            let argv: Vec<&str> = c.iter().map(String::as_str).collect();
            if let Err(e) = self.home().room(&argv).await {
                self.event(json!({"event": "error", "room": c.get(1),
                    "error": format!("mime room {}: {e}", c.join(" "))}));
            }
        }
    }

    // ---- The control socket ----

    async fn ask(&mut self, req: &Value) -> Value {
        match req["op"].as_str() {
            Some("ls") => {
                let max = self.instance.as_ref().map(|i| i.settings().max_agents);
                // The queue, in the order it goes: oldest first.
                let mut queue: Vec<(u64, &String)> = self
                    .tickets
                    .iter()
                    .filter(|(_, t)| t.as_ref().is_ok_and(|t| t.state == State::Queued))
                    .map(|(id, _)| (self.known.get(id).map_or(0, |k| k.first_seen), id))
                    .collect();
                queue.sort();
                let queue: Vec<&String> = queue.into_iter().map(|(_, id)| id).collect();
                let mut tickets = self.listing(None);
                if let Some(n) = req["finished"].as_u64() {
                    tickets.extend(self.finished(n as usize));
                }
                let mut slots =
                    json!({"max": max, "used": self.running(), "parked": self.parked()});
                // Each host's, as jete says them: shared with any other
                // instance on it. `max` is null when jete sets no limit.
                slots["hosts"] = json!(
                    self.hosts
                        .iter()
                        .enumerate()
                        .map(|(i, h)| json!({
                            "name": h.host.name,
                            "max": h.vms.host_max,
                            "used": h.others + self.running_on(i),
                            "reachable": h.reachable,
                        }))
                        .collect::<Vec<_>>()
                );
                // The first host's, as before: the web app's `slotCount` reads
                // both and prefers `hosts`. Kept for one release; a later
                // ticket can drop it.
                if let Some(host_max) = self.hosts[0].vms.host_max {
                    slots["host"] =
                        json!({"max": host_max, "used": self.hosts[0].others + self.running_on(0)});
                }
                json!({
                    "ok": true, "tickets": tickets,
                    "work": self.work_url(),
                    "slots": slots,
                    "queue": queue,
                    "choices": self.choices(),
                })
            }
            Some("types") => match self.instance.as_ref().map(|i| i.all_types()) {
                Some(Ok(types)) => json!({"ok": true, "types": types}),
                Some(Err(e)) => json!({"ok": false, "error": e}),
                None => json!({"ok": true, "types": {}}),
            },
            Some("instance") => match (&self.described, &self.instance) {
                (Some(v), Some(_)) => v.clone(),
                _ => json!({"ok": false, "error": "the instance isn't loaded yet"}),
            },
            Some("schedules") => json!({"ok": true, "schedules": self.schedules_listing()}),
            Some(
                op @ ("write-schedule" | "pause-schedule" | "resume-schedule" | "delete-schedule"),
            ) => self.schedule_op(op, req).await,
            Some("show") => {
                let id = req["ticket"].as_str().unwrap_or_default();
                match self.listing(Some(id)).pop() {
                    Some(mut t) => {
                        // One ticket carries its text whatever its state: the ls
                        // list sends it only for those that haven't started.
                        if let Some(Ok(o)) = self.tickets.get(id) {
                            t["text"] = json!(o.text);
                        }
                        json!({"ok": true, "ticket": t, "work": self.work_url()})
                    }
                    None => json!({"ok": false, "error": format!("no ticket {id}")}),
                }
            }
            Some("stop") => {
                // Set by the viewer socket's connection, never by the client.
                let via = req["via"].as_str();
                let id = req["ticket"].as_str().unwrap_or_default().to_string();
                match self.tickets.get(&id) {
                    // Nothing runs in a draft: stopping it would burn its id.
                    Some(Ok(t)) if t.state == State::Draft => json!({
                        "ok": false,
                        "error": format!("{id} is a draft: discard it, or queue it"),
                    }),
                    Some(Ok(t)) if !t.state.finished() => {
                        let t = t.clone();
                        match self
                            .set_via(
                                &t,
                                State::Cancelled,
                                None,
                                Some("stopped by the human".into()),
                                stop_why(via),
                                Origin {
                                    via,
                                    by: Some("human"),
                                    ..Default::default()
                                },
                            )
                            .await
                        {
                            Ok(()) => {
                                self.push().await;
                                json!({"ok": true})
                            }
                            Err(e) => json!({"ok": false, "error": e}),
                        }
                    }
                    Some(Ok(t)) => {
                        json!({"ok": false, "error": format!("{id} is {} already", t.state)})
                    }
                    _ => json!({"ok": false, "error": format!("no ticket {id}")}),
                }
            }
            Some(op @ ("write" | "queue" | "discard")) => {
                // Set by the viewer socket's connection, never by the client;
                // the control socket refuses these before they get here.
                if req["via"].as_str() != Some("viewer") {
                    return json!({"ok": false, "error": format!("{op} is for the viewer socket only")});
                }
                let ticket = || req["ticket"].as_str().unwrap_or_default().to_string();
                let op = match op {
                    "write" => Op::Write(req.clone()),
                    "queue" => Op::Queue(ticket()),
                    _ => Op::Discard(ticket()),
                };
                match self.author(&op).await {
                    Ok(_) => json!({"ok": true}),
                    Err(e) => json!({"ok": false, "error": e}),
                }
            }
            Some(op @ ("add-follower" | "remove-follower")) => {
                self.follow_op(op == "add-follower", req).await
            }
            Some("post-review") => match self.post_review(req).await {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            },
            Some("dismiss") => match self.dismiss(req).await {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            },
            _ => {
                json!({"ok": false, "error": "ops: ls, show, schedules, stop, write, queue, discard, write-schedule, pause-schedule, resume-schedule, delete-schedule, add-follower, remove-follower, post-review, dismiss"})
            }
        }
    }

    /// `write-schedule`, `pause-schedule`, `resume-schedule` or
    /// `delete-schedule`, from the web app: one commit to the work repo, and
    /// then what regisseur keeps of the schedule, so an edit starts from now.
    async fn schedule_op(&mut self, op: &str, req: &Value) -> Value {
        if req["via"].as_str() != Some("viewer") {
            return json!({"ok": false, "error": format!("{op} is for the viewer socket only")});
        }
        let name = match op {
            "write-schedule" => req["name"].as_str(),
            _ => req["schedule"].as_str(),
        }
        .unwrap_or_default()
        .to_string();
        let action = match op {
            "write-schedule" => Op::WriteSchedule(req.clone()),
            "pause-schedule" => Op::PauseSchedule {
                name: name.clone(),
                paused: true,
            },
            "resume-schedule" => Op::PauseSchedule {
                name: name.clone(),
                paused: false,
            },
            _ => Op::DeleteSchedule(name.clone()),
        };
        let change = match self.author(&action).await {
            Ok(c) => c,
            Err(e) => return json!({"ok": false, "error": e}),
        };
        self.read_schedules();
        self.forget_gone();
        if let Some(Ok(s)) = self.schedules.get(&name).cloned() {
            let now = self.clock.epoch() as i64;
            let _ = self.settle(&s, now);
        }
        if !change.unchanged {
            let what = op.trim_end_matches("-schedule");
            self.event(
                json!({"event": "schedule.changed", "schedule": name, "what": what,
                "why": change.why, "by": "human", "via": "viewer"}),
            );
        }
        json!({"ok": true})
    }

    /// The schedules, for the web app: their fields and template, the next
    /// run, what they last did, and the tickets they made, newest first.
    fn schedules_listing(&self) -> Vec<Value> {
        let now = self.clock.epoch() as i64;
        self.schedules
            .iter()
            .map(|(name, s)| {
                let s = match s {
                    Ok(s) => s,
                    Err(e) => return json!({"name": name, "error": e}),
                };
                let next = (!s.paused)
                    .then(|| schedule::Timing::parse(&s.cron, &s.tz).ok()?.after(now))
                    .flatten()
                    .map(schedule::rfc3339);
                let last = self.scheduled.get(name);
                let origin = format!("schedule:{name}");
                let mut runs: Vec<&Ticket> = self
                    .tickets
                    .values()
                    .filter_map(|t| t.as_ref().ok())
                    .filter(|t| t.origin.as_deref() == Some(origin.as_str()))
                    .collect();
                runs.sort_by(|a, b| b.id.cmp(&a.id));
                let runs: Vec<Value> = runs
                    .iter()
                    .take(50)
                    .map(|t| {
                        json!({"ticket": t.id, "title": t.title, "state": t.state,
                        "reason": t.reason})
                    })
                    .collect();
                json!({
                    "name": name, "title": s.title, "role": s.role, "repo": s.repo,
                    "text": s.text, "cron": s.cron, "tz": s.tz, "state": s.state,
                    "followed_by": s.followed_by, "paused": s.paused, "next": next,
                    "last": last.and_then(|l| l.ran).map(schedule::rfc3339),
                    "last_ticket": last.and_then(|l| l.ticket.clone()),
                    "runs": runs,
                })
            })
            .collect()
    }

    /// `post-review` `{ticket, proposal, verdict, text}`, from the web app:
    /// the lead's proposed review, as the human chose it, posted on the
    /// ticket's pull request as regisseur's App. Refused, with the reason,
    /// unless every check of docs/design/lead-assists.md#3 passes.
    async fn post_review(&mut self, req: &Value) -> Result<(), String> {
        if req["via"].as_str() != Some("viewer") {
            return Err("post-review is for the viewer socket only".into());
        }
        let field = |k: &str| req[k].as_str().unwrap_or_default().to_string();
        let (id, proposal, verdict, text) = (
            field("ticket"),
            field("proposal"),
            field("verdict"),
            field("text"),
        );
        if !self
            .instance
            .as_ref()
            .is_some_and(|i| i.settings().post_reviews)
        {
            return Err(
                "this instance doesn't post reviews: post_reviews isn't on in its [regisseur] section"
                    .into(),
            );
        }
        let event = match verdict.as_str() {
            "approve" => "APPROVE",
            "changes" => "REQUEST_CHANGES",
            "comment" => "COMMENT",
            v => {
                return Err(format!(
                    "the verdict is approve, changes or comment, not {v:?}"
                ));
            }
        };
        if text.trim().is_empty() {
            return Err("the review's text is empty".into());
        }
        if text.len() > REVIEW_LIMIT {
            return Err(format!(
                "the review is {} bytes; GitHub's limit here is {} KiB",
                text.len(),
                REVIEW_LIMIT / 1024
            ));
        }
        let t = match self.tickets.get(&id) {
            Some(Ok(t)) => t.clone(),
            _ => return Err(format!("no ticket {id}")),
        };
        if t.state != State::Review {
            return Err(format!("{id} is {}, not in review", t.state));
        }
        let Some(pull_request) = t.pull_request.clone() else {
            return Err(format!("{id} has no pull request"));
        };
        let Some((repo, number)) = pull_of(&pull_request) else {
            return Err(format!(
                "{id}'s pull request isn't a GitHub one: {pull_request}"
            ));
        };
        match self.record.posted(&proposal) {
            Ok(Some(url)) => return Err(format!("already posted: {url}")),
            Ok(None) => {}
            Err(e) => return Err(format!("reading regisseur's record: {e}")),
        }
        let m = match self.home().message(&proposal).await {
            Ok(Some(m)) => m,
            Ok(None) => return Err(format!("no message {proposal} in mime's record")),
            Err(e) => return Err(format!("reading mime's record: {e}")),
        };
        let (role, _) = m["from"]
            .as_str()
            .unwrap_or_default()
            .split_once(':')
            .unwrap_or_default();
        if m["type"] != "propose-review"
            || m["outcome"] != "accepted"
            || !self
                .instance
                .as_ref()
                .is_some_and(|i| i.roles.contains_key(role))
        {
            return Err(format!(
                "{proposal} isn't an accepted propose-review from an agent of this instance"
            ));
        }
        if m["body"]["pull_request"].as_str() != Some(pull_request.as_str()) {
            return Err(format!(
                "{proposal} is a review of another pull request than {id}'s ({pull_request})"
            ));
        }
        let Some(commit) = m["body"]["commit"].as_str() else {
            return Err("the proposal names no commit, so there is no head to check: post it on GitHub by hand".into());
        };
        let commit = commit.to_ascii_lowercase();
        if !(7..=40).contains(&commit.len()) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("the proposal's commit isn't a SHA: {commit}"));
        }
        let pulls = self
            .gh
            .pulls_from(&repo, &format!("ticket/{id}"), true)
            .await
            .map_err(|e| format!("asking GitHub for the pull request's head: {e}"))?;
        let Some(head) = pulls.iter().find(|p| p.url == pull_request) else {
            return Err(format!("GitHub has no pull request {pull_request}"));
        };
        if !head.open {
            return Err(format!("{pull_request} is closed"));
        }
        let head = head.head.to_ascii_lowercase();
        if !head.starts_with(&commit) {
            return Err(format!(
                "the pull request has moved on since the review: it reviewed {commit}, the head is now {}",
                &head[..head.len().min(12)]
            ));
        }
        let url = self
            .gh
            .post_review(&repo, number, &head, event, &text)
            .await?;
        let edited = text != m["body"]["text"].as_str().unwrap_or_default()
            || verdict != m["body"]["verdict"].as_str().unwrap_or_default();
        self.event(json!({
            "event": "review.posted", "ticket": id, "proposal": proposal, "verdict": verdict,
            "edited": edited, "via": "viewer", "by": "human", "review": url,
        }));
        Ok(())
    }

    /// `dismiss` `{ticket, message}`, from the web app: the human sets aside a proposal (a
    /// `propose-review` in the ticket's room, or a `propose-ticket` its agent sent) without acting
    /// on it. Recorded as `ask.dismissed`, so the proposal stops waiting. A question isn't
    /// dismissed, it is answered; and no other message is an open proposal.
    async fn dismiss(&mut self, req: &Value) -> Result<(), String> {
        if req["via"].as_str() != Some("viewer") {
            return Err("dismiss is for the viewer socket only".into());
        }
        let field = |k: &str| req[k].as_str().unwrap_or_default().to_string();
        let (id, message) = (field("ticket"), field("message"));
        if !matches!(self.tickets.get(&id), Some(Ok(_))) {
            return Err(format!("no ticket {id}"));
        }
        let m = match self.home().message(&message).await {
            Ok(Some(m)) => m,
            Ok(None) => return Err(format!("no message {message} in mime's record")),
            Err(e) => return Err(format!("reading mime's record: {e}")),
        };
        let ty = m["type"].as_str().unwrap_or_default();
        if ty == "question" {
            return Err(format!(
                "{message} is a question: it is answered, not dismissed"
            ));
        }
        if !matches!(ty, "propose-review" | "propose-ticket") || m["outcome"] != "accepted" {
            return Err(format!("{message} isn't an open proposal"));
        }
        let of_ticket = if ty == "propose-review" {
            m["to"].as_str() == Some(&format!("room:ticket:{id}"))
        } else {
            match self.record.ticket_of_message(&message) {
                Ok(t) => t.as_deref() == Some(id.as_str()),
                Err(e) => return Err(format!("reading regisseur's record: {e}")),
            }
        };
        if !of_ticket {
            return Err(format!("{message} isn't a proposal of {id}'s"));
        }
        match self.record.dismissed(&message) {
            Ok(false) => {}
            Ok(true) => return Err(format!("{message} is dismissed already")),
            Err(e) => return Err(format!("reading regisseur's record: {e}")),
        }
        if ty == "propose-review" {
            match self.record.posted(&message) {
                Ok(None) => {}
                Ok(Some(url)) => return Err(format!("already posted: {url}")),
                Err(e) => return Err(format!("reading regisseur's record: {e}")),
            }
        }
        self.event(json!({
            "event": "ask.dismissed", "ticket": id, "message": message,
            "via": "viewer", "by": "human",
        }));
        Ok(())
    }

    /// `add-follower` / `remove-follower` `{ticket, lead}`, from the web app: a lead ticket's
    /// running agent follows the ticket's room, or stops. A lead is refused if it
    /// isn't of a messages role, isn't running, or is the ticket itself.
    async fn follow_op(&mut self, on: bool, req: &Value) -> Value {
        if req["via"].as_str() != Some("viewer") {
            return json!({"ok": false, "error": "add-follower and remove-follower are for the viewer socket only"});
        }
        let (id, lead) = (
            req["ticket"].as_str().unwrap_or_default().to_string(),
            req["lead"].as_str().unwrap_or_default().to_string(),
        );
        if !matches!(self.tickets.get(&id), Some(Ok(_))) {
            return json!({"ok": false, "error": format!("no ticket {id}")});
        }
        if on {
            if lead == id {
                return json!({"ok": false, "error": format!("{id} can't follow itself")});
            }
            let Some(Ok(l)) = self.tickets.get(&lead) else {
                return json!({"ok": false, "error": format!("no ticket {lead}")});
            };
            let role = self
                .agents
                .values()
                .find(|a| a.ticket == lead)
                .map(|a| a.role.clone())
                .or_else(|| l.role.clone());
            if !role
                .as_deref()
                .zip(self.instance.as_ref())
                .is_some_and(|(r, i)| i.delivers_messages(r))
            {
                return json!({"ok": false, "error": format!(
                    "{lead} is not a ticket of a role that delivers messages: only a lead follows"
                )});
            }
            let running = self
                .agents
                .values()
                .any(|a| a.ticket == lead && a.status == Status::Active && self.vm_alive(&a.vm));
            if !running {
                return json!({"ok": false, "error": format!("{lead} isn't running: it has no agent to follow with")});
            }
        }
        let op = author::Op::Follow {
            ticket: id.clone(),
            lead: lead.clone(),
            on,
            by: None,
        };
        match self.author(&op).await {
            Ok(c) => {
                if !c.unchanged {
                    let followers = self
                        .tickets
                        .get(&id)
                        .and_then(|t| t.as_ref().ok())
                        .map(|t| t.followers.clone())
                        .unwrap_or_default();
                    self.event(json!({
                        "event": "ticket.followers", "ticket": id, "lead": lead,
                        "followers": followers, "why": c.why, "by": "human", "via": "viewer",
                    }));
                    if on {
                        self.catch_up(&id, &lead).await;
                    }
                }
                json!({"ok": true})
            }
            Err(e) => json!({"ok": false, "error": e}),
        }
    }

    /// `write`, `queue` or `discard`, from the web app: one commit to the
    /// work repo, pushed, and then what regisseur knows and records.
    async fn author(&mut self, op: &Op) -> Result<author::Change, String> {
        // What the loop committed this pass goes first, so syncing keeps it.
        self.push().await;
        let work = self.work.as_ref().ok_or("no work repo yet: try again")?;
        let repo = github_repo(&work.url).unwrap();
        let token = self.gh.token(&repo, false).await?;
        let app = self.gh.app.clone();
        let (name, email) = self.bot(&app).await?;
        let (work, inst) = (
            self.work.as_ref().unwrap(),
            self.instance.as_ref().ok_or("no instance yet: try again")?,
        );
        let seen =
            |id: &str| self.record.mentions(id).unwrap_or(true) || self.known.contains_key(id);
        let change = author::run(work, &token, (&name, &email), op, inst, &seen).await?;
        // A schedule's file: the caller sees to what's kept of it.
        if op.dir() == "schedules" {
            return Ok(change);
        }
        let (id, why) = (change.id.clone(), change.why.clone());
        let Some(to) = change.to else {
            let gone = self.tickets.get(&id).and_then(|t| t.as_ref().ok());
            let origin = gone.and_then(|t| t.origin.clone());
            let followers = gone.map(|t| t.followers.clone()).unwrap_or_default();
            self.tickets.remove(&id);
            self.known.remove(&id);
            let _ = self.store.save_known(&self.known);
            let mut e = json!({
                "event": "ticket.discarded", "ticket": id, "why": why,
                "by": "human", "via": "viewer",
            });
            // Who proposed it, and who follows, for notify-proposer: the file is gone.
            if let Some(o) = origin {
                e["origin"] = json!(o);
            }
            if !followers.is_empty() {
                e["followers"] = json!(followers);
            }
            self.event(e);
            return Ok(change);
        };
        if change.unchanged {
            return Ok(change);
        }
        let content = change.content.clone().unwrap_or_default();
        if let Ok(t) = ticket::parse(&id, &content) {
            self.tickets.insert(id.clone(), Ok(t));
        }
        // A state that didn't change: nothing more is known or said.
        if matches!(op, Op::Follow { .. }) {
            return Ok(change);
        }
        let first_seen = self
            .known
            .get(&id)
            .map_or(self.clock.epoch(), |k| k.first_seen);
        self.known.insert(
            id.clone(),
            Known {
                state: to,
                first_seen,
            },
        );
        let _ = self.store.save_known(&self.known);
        if change.from.is_none() {
            self.event(seen_event(&id, to));
        }
        let proposer = match op {
            Op::Propose(p) => Some(p.origin()),
            Op::Run(r) => Some(r.origin()),
            _ => None,
        };
        let origin = Origin {
            via: proposer.is_none().then_some("viewer"),
            by: Some(proposer.as_deref().unwrap_or("human")),
            ..Default::default()
        };
        self.event(state_event(&id, change.from, to, &why, origin));
        Ok(change)
    }

    /// What a ticket can be written for: each role, with how it delivers and
    /// the repos it works on (for the web app's form).
    fn choices(&self) -> Value {
        let Some(inst) = self.instance.as_ref() else {
            return json!({"roles": []});
        };
        let roles: Vec<Value> = inst
            .roles
            .iter()
            .map(|(name, r)| {
                json!({"role": name, "repos": inst.repos_of(name), "delivers": r.delivers})
            })
            .collect();
        json!({"roles": roles})
    }

    fn finished(&self, n: usize) -> Vec<Value> {
        let spent = self.record.spent().unwrap_or_else(|e| {
            eprintln!("regisseur: reading the event record: {e}");
            Default::default()
        });
        finished_listing(&self.tickets, &spent, n)
    }

    /// Tickets not finished (or the one asked for), with their agents.
    /// The ticket the VM of `origin` (`<role>:<vm>`) is on, or was: by the
    /// agents on the tickets, and those running now.
    fn ticket_of(&self, origin: &str) -> Option<String> {
        let (role, vm) = ticket::proposer(origin)?;
        self.agents.get(vm).map(|a| a.ticket.clone()).or_else(|| {
            self.tickets.iter().find_map(|(id, t)| {
                let t = t.as_ref().ok()?;
                (t.agents.get(role).map(String::as_str) == Some(vm)).then(|| id.clone())
            })
        })
    }

    /// The instance's work repo, `https://github.com/OWNER/REPO`: what its
    /// tickets' file URLs (`<work>/blob/HEAD/tickets/<id>.md`) start with.
    fn work_url(&self) -> Option<String> {
        Some(normal_work_url(&self.instance.as_ref()?.settings().work))
    }

    fn listing(&self, only: Option<&str>) -> Vec<Value> {
        let mut out = Vec::new();
        for (id, t) in &self.tickets {
            if only.is_some_and(|o| o != id) {
                continue;
            }
            match t {
                Err(e) => out.push(json!({"ticket": id, "error": e})),
                Ok(t) if t.state.finished() && only.is_none() => {}
                Ok(t) => {
                    let agents: Vec<Value> = self
                        .agents
                        .values()
                        .filter(|a| a.ticket == *id)
                        .map(|a| {
                            let budget = self
                                .instance
                                .as_ref()
                                .and_then(|i| i.roles.get(&a.role))
                                .map(|r| json!({
                                    "turns": r.budget.turns, "tokens": r.budget.tokens,
                                    "turn_minutes": r.budget.turn_minutes,
                                }));
                            json!({
                                "role": a.role, "vm": a.vm, "host": self.hosts[self.host_index(&a.vm)].host.name,
                                "status": a.status, "turns": a.turns,
                                "tokens": a.tokens, "in_turn": a.in_turn, "budget": budget,
                                "started": a.started,
                                "waiting_for_answer": if a.in_turn { None } else { a.asked.clone() },
                                "parked_since": a.parked_since, "parked_reason": a.parked_reason,
                                "wake_failing": self.wake_failing.get(&a.vm).map(|(since, error)| json!({"since": since, "error": error})),
                                "waiting_for_human": if a.in_turn { None } else { a.waiting.as_ref().map(|w| json!({"message": w.message, "type": w.kind})) },
                            })
                        })
                        .collect();
                    let mut v = json!({
                        "ticket": id, "title": t.title, "state": t.state, "pull_request": t.pull_request,
                        "reason": t.reason, "agents": agents, "repo": t.repo, "role": t.role,
                    });
                    // Why a queued ticket isn't starting, if it's that.
                    if t.state == State::Queued
                        && let Some((role, other)) = self.held_by(t)
                    {
                        v["waiting"] = json!(format!(
                            "waits for {other}: one {role} ticket runs at a time"
                        ));
                    }
                    if t.state == State::Queued && self.host_waiting.contains(id) {
                        v["waiting"] = json!("waits for a slot on the host");
                    }
                    // What holds it, as a word for the web app: every slot is in
                    // use ("slots"), or the instance runs its `max_agents` while
                    // slots are free ("cap").
                    if t.state == State::Queued {
                        if self.host_waiting.contains(id)
                            || (0..self.hosts.len()).all(|i| self.host_full(i))
                        {
                            v["waits"] = json!("slots");
                        } else if self.running() + self.waiting_wakes() >= self.max_agents() {
                            v["waits"] = json!("cap");
                        }
                    }
                    // The text of a ticket that hasn't started (a draft or a queued
                    // one), for the web app's ticket page and Edit. Once it runs, its
                    // conversation carries the brief.
                    if matches!(t.state, State::Draft | State::Queued) {
                        v["text"] = json!(t.text);
                    }
                    // The leads that follow it, and the tickets it follows itself.
                    if !t.followers.is_empty() {
                        v["followers"] = json!(t.followers);
                    }
                    let follows: Vec<&String> = self
                        .tickets
                        .iter()
                        .filter_map(|(k, o)| Some((k, o.as_ref().ok()?)))
                        .filter(|(_, o)| !o.state.finished() && o.followers.contains(id))
                        .map(|(k, _)| k)
                        .collect();
                    if !follows.is_empty() {
                        v["follows"] = json!(follows);
                    }
                    // Who proposed it, and the ticket that VM was on, if that can be found.
                    if let Some(o) = &t.origin {
                        v["origin"] = json!(o);
                        v["origin_ticket"] = json!(self.ticket_of(o));
                    }
                    out.push(v);
                }
            }
        }
        out
    }

    // ---- A pass ----

    /// A pass on what the looks last said. Never waits for a look.
    async fn pass_now(&mut self) {
        self.passes += 1;
        self.apply_found_down();
        self.reconcile().await;
        self.notify().await;
        self.apply_found_down();
    }

    /// A look at every host, then a pass: how the tests step.
    #[cfg(test)]
    async fn pass(&mut self) {
        self.look_all().await;
        self.pass_now().await;
    }

    /// One batch of the loop: waits for an event, handles it and every one
    /// already waiting, then runs one pass if any of them asked for it.
    /// False when no event can come any more.
    async fn step(&mut self, rx: &mut mpsc::UnboundedReceiver<Event>) -> bool {
        let Some(event) = rx.recv().await else {
            return false;
        };
        let mut pass = self.on_event(event).await;
        while let Ok(event) = rx.try_recv() {
            pass |= self.on_event(event).await;
        }
        if pass {
            self.pass_now().await;
        }
        true
    }

    /// Handles one event. Whether a pass should follow: not for a read-only
    /// ask, which is answered from the state as it is.
    async fn on_event(&mut self, event: Event) -> bool {
        self.apply_found_down();
        match event {
            Event::Tick => true,
            Event::Bus(m) => {
                let last = m.last().and_then(|m| m["id"].as_str()).map(String::from);
                self.bus(m).await;
                if let Some(id) = last {
                    self.handled(&id).await;
                }
                true
            }
            Event::Runner(report) => {
                self.report(*report).await;
                true
            }
            Event::Ask((req, reply)) => {
                let read_only = matches!(
                    req["op"].as_str(),
                    Some("ls" | "types" | "instance" | "show" | "follow")
                );
                let answer = self.ask(&req).await;
                let _ = reply.send(answer);
                !read_only
            }
            Event::Look {
                host,
                asked,
                result,
            } => {
                self.apply_look(host, asked, result);
                self.run_waiting_removals().await;
                true
            }
        }
    }

    /// One task per listed host, which asks `jete ls --json` on its own
    /// schedule (every `POLL`; sooner after a change here, or while it
    /// doesn't answer) and sends what it says to the loop. A host that's
    /// slow holds up nothing else.
    fn spawn_looks(&mut self, tx: &mpsc::UnboundedSender<Event>) {
        self.look_now.clear();
        for (i, h) in self.hosts.iter().enumerate() {
            let nudge = Arc::new(tokio::sync::Notify::new());
            self.look_now.push(nudge.clone());
            if h.unlisted {
                continue;
            }
            let (host, tx, generation) = (h.host.clone(), tx.clone(), h.generation.clone());
            tokio::spawn(async move {
                loop {
                    let asked = generation.load(std::sync::atomic::Ordering::SeqCst);
                    let result = host.vms().await;
                    let wait = if result.is_ok() { POLL } else { RETRY_LOOK };
                    if tx
                        .send(Event::Look {
                            host: i,
                            asked,
                            result,
                        })
                        .is_err()
                    {
                        return;
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(wait) => {}
                        _ = nudge.notified() => {}
                    }
                }
            });
        }
    }

    /// Asks the host of `vm` to look again soon: something changed there.
    fn look_soon(&self, vm: &str) {
        if let Some(n) = self.look_now.get(self.host_index(vm)) {
            n.notify_one();
        }
    }

    /// Looks at every listed host at once and applies each answer.
    #[cfg(test)]
    async fn look_all(&mut self) {
        self.apply_found_down();
        let tasks: Vec<_> = self
            .hosts
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.unlisted)
            .map(|(i, h)| {
                let host = h.host.clone();
                let asked = h.generation.load(std::sync::atomic::Ordering::SeqCst);
                (i, asked, tokio::spawn(async move { host.vms().await }))
            })
            .collect();
        for (i, asked, t) in tasks {
            let look = t.await.unwrap_or_else(|e| Err(format!("looking: {e}")));
            self.apply_look(i, asked, look);
        }
        self.run_waiting_removals().await;
    }

    /// What a host's look says. A host that doesn't answer counts no free
    /// slots, and nothing is concluded about its agents: its last look is
    /// kept, and the next look asks again. One event when it becomes
    /// unreachable and one when it answers again. With one host, a failed
    /// look is an error event, and the passes wait for the next look.
    fn apply_look(&mut self, i: usize, asked: u64, look: Result<Vms, String>) {
        let listed = self.hosts.iter().filter(|h| !h.unlisted).count();
        let name = self.hosts[i].host.name.clone();
        self.hosts[i].looked = true;
        // Asked before a change made here: it says the host answers, but not
        // what its VMs are now. Keep what regisseur knows, and look again.
        let stale = asked
            < self.hosts[i]
                .generation
                .load(std::sync::atomic::Ordering::SeqCst);
        let look = match look {
            Ok(_) if stale => {
                if let Some(n) = self.look_now.get(i) {
                    n.notify_one();
                }
                Ok(None)
            }
            Ok(v) => Ok(Some(v)),
            Err(e) => Err(e),
        };
        match look {
            Ok(None) => {
                let h = &mut self.hosts[i];
                if !h.reachable {
                    h.reachable = true;
                    if listed > 1 {
                        self.event(json!({"event": "host.reachable", "host": name}));
                    }
                }
            }
            Ok(Some(v)) => {
                let own = self
                    .agents
                    .values()
                    .filter(|a| self.host_index(&a.vm) == i && v.vm_alive(&a.vm))
                    .count();
                let h = &mut self.hosts[i];
                h.others = v.host_running.saturating_sub(own);
                h.refused = false;
                h.vms = v;
                if !h.reachable {
                    h.reachable = true;
                    if listed > 1 {
                        self.event(json!({"event": "host.reachable", "host": name}));
                    }
                }
            }
            Err(e) => {
                let was = std::mem::replace(&mut self.hosts[i].reachable, false);
                if listed == 1 {
                    self.event(json!({"event": "error", "error": format!("listing VMs: {e}")}));
                } else if was {
                    self.event(json!({"event": "host.unreachable", "host": name, "error": e}));
                }
            }
        }
        // One that was cancelled, or went on another way, isn't waiting.
        let tickets = &self.tickets;
        self.host_waiting.retain(|id| {
            tickets
                .get(id)
                .is_some_and(|t| t.as_ref().is_ok_and(|t| t.state == State::Queued))
        });
    }

    /// Removals that waited on a host that answers now.
    async fn run_waiting_removals(&mut self) {
        let mut pending: Vec<String> = self.remove_waiting.iter().cloned().collect();
        pending.sort();
        for vm in pending {
            if !self.agents.contains_key(&vm) {
                self.remove_waiting.remove(&vm);
            } else if self.reachable(&vm) {
                self.remove(&vm).await;
            }
        }
    }

    async fn reconcile(&mut self) {
        if self.polled.is_none_or(|p| self.clock.since(p) >= POLL) {
            self.polled = Some(self.clock.instant());
            self.poll().await;
        }
        // With one host, nothing is done while it can't be asked.
        if self.hosts.iter().filter(|h| !h.unlisted).count() == 1 && !self.hosts[0].usable() {
            return;
        }
        if self.instance.is_none() || self.work.is_none() {
            return;
        }
        self.check_human_changes().await;
        self.schedules_pass().await;
        self.reconcile_vms().await;
        self.ensure_attached().await;
        self.rooms_pass().await;
        self.wake_for_messages();
        // Wakes before queued tickets.
        self.wakes().await;

        // Oldest first, as the queue goes.
        let mut order: Vec<(u64, String)> = self
            .tickets
            .iter()
            .filter_map(|(id, t)| t.as_ref().ok().map(|_| id.clone()))
            .map(|id| (self.known.get(&id).map_or(0, |k| k.first_seen), id))
            .collect();
        order.sort();
        for (_, id) in order {
            let Some(Ok(t)) = self.tickets.get(&id).cloned() else {
                continue;
            };
            let agent = self.agents.values().find(|a| a.ticket == id).cloned();
            let max = self.max_agents();
            let held = self.held_by(&t);
            let seen = Seen {
                ticket: &t,
                agent: agent.as_ref(),
                // An agent whose host can't be asked is taken to be there.
                vm_alive: agent.as_ref().is_some_and(|a| {
                    !self.reachable(&a.vm)
                        || self.vm_alive(&a.vm)
                        || (a.status == Status::Parked && self.vms_of(&a.vm).has(&a.vm))
                }),
                pull: self.pulls.get(&id).and_then(|p| p.as_ref()),
                slot: self.running() + self.waiting_wakes() < max && self.some_host_has_slot(),
                held_by: held.as_ref().map(|h| h.1.as_str()),
            };
            for d in lifecycle::decide(&seen) {
                if let Err(e) = self.act(&t, agent.as_ref(), d).await {
                    self.event(json!({"event": "error", "ticket": id, "error": e}));
                }
            }
        }
        // A slot freed by the loop above goes to a wake first.
        self.wakes().await;
        self.rules().await;
        self.keep_running().await;
        self.parking_pass();
        self.push().await;
    }

    /// The schedules in the work repo's clone: each parsed and checked
    /// against the instance, or why it isn't (and then it makes no runs).
    fn read_schedules(&mut self) {
        let Some(work) = &self.work else { return };
        let files = work.schedules();
        let mut out = BTreeMap::new();
        for (name, raw) in files {
            let parsed = schedule::Schedule::parse(&name, &raw).and_then(|s| {
                if let Some(i) = self.instance.as_ref() {
                    i.check_schedule(&s)?;
                }
                Ok(s)
            });
            if let Err(e) = &parsed
                && !matches!(self.schedules.get(&name), Some(Err(old)) if old == e)
            {
                self.event(json!({"event": "schedule.invalid", "schedule": name, "error": e}));
            }
            out.insert(name, parsed);
        }
        self.schedules = out;
    }

    /// Each schedule's run, if one is due (docs/design/schedules.md): the
    /// latest scheduled time at or before now that hasn't been dealt with.
    /// A schedule seen for the first time, resumed, or with its cron or zone
    /// changed starts from now: what came before isn't run.
    async fn schedules_pass(&mut self) {
        if self.instance.is_none() {
            return;
        }
        self.read_schedules();
        self.forget_gone();
        let now = self.clock.epoch() as i64;
        let schedules: Vec<schedule::Schedule> = self
            .schedules
            .values()
            .filter_map(|s| s.as_ref().ok().cloned())
            .collect();
        for s in schedules {
            if let Err(e) = self.schedule_pass(&s, now).await {
                self.event(json!({"event": "error", "schedule": s.name, "error": e}));
            }
        }
    }

    /// What's kept of a schedule whose file is gone (deleted) is dropped, so
    /// one added again under the name starts from now.
    fn forget_gone(&mut self) {
        // A clone that isn't there says nothing of what's deleted.
        if !self
            .work
            .as_ref()
            .is_some_and(|w| w.dir.join(".git").exists())
        {
            return;
        }
        let before = self.scheduled.len();
        let schedules = &self.schedules;
        self.scheduled.retain(|n, _| schedules.contains_key(n));
        if self.scheduled.len() != before {
            self.save_scheduled();
        }
    }

    /// What's kept of `s`, if it is to run by its times from now on. A
    /// paused one isn't, and one new, resumed or with other timing is
    /// started from now instead: its latest time is taken as dealt with.
    fn settle(&mut self, s: &schedule::Schedule, now: i64) -> Option<Last> {
        let key = s.timing_key();
        let kept = self.scheduled.get(&s.name).cloned();
        if s.paused {
            if !kept.as_ref().is_some_and(|l| l.paused) {
                let mut l = kept.unwrap_or_default();
                l.paused = true;
                self.remember(&s.name, l);
            }
            return None;
        }
        match kept {
            Some(l) if !l.paused && l.timing == key => Some(l),
            other => {
                let due = schedule::Timing::parse(&s.cron, &s.tz)
                    .ok()
                    .and_then(|t| t.latest(now))
                    .unwrap_or(now);
                let mut l = other.unwrap_or_default();
                l.handled = due;
                l.timing = key;
                l.paused = false;
                self.remember(&s.name, l);
                None
            }
        }
    }

    async fn schedule_pass(&mut self, s: &schedule::Schedule, now: i64) -> Result<(), String> {
        let timing = schedule::Timing::parse(&s.cron, &s.tz)?;
        let Some(last) = self.settle(s, now) else {
            return Ok(());
        };
        let Some(due) = timing.latest(now) else {
            return Ok(());
        };
        if due <= last.handled {
            return Ok(());
        }
        let (id, date) = timing.stamp(&s.name, due).ok_or("a time out of range")?;
        let when = schedule::rfc3339(due);
        let skip = |r: &Self, time: i64, why: &str, open: Option<&str>| {
            let mut e = json!({"event": "schedule.skipped", "schedule": s.name,
                "time": schedule::rfc3339(time), "why": why});
            if let Some(o) = open {
                e["ticket"] = json!(o);
            }
            r.event(e);
        };
        // The older times there were since: dropped, and said so.
        let (missed, more) = timing.between(last.handled, due);
        for t in missed.iter().take(20) {
            skip(self, *t, "missed: a later time is due", None);
        }
        if missed.len() > 20 || more {
            self.event(json!({"event": "schedule.skipped", "schedule": s.name,
                "why": "missed: a later time is due", "more": missed.len().saturating_sub(20),
                "at_least": more}));
        }
        let mut next = Last {
            handled: due,
            ..last
        };
        let open = self.tickets.iter().find_map(|(tid, t)| {
            let t = t.as_ref().ok()?;
            (tid != &id
                && t.origin.as_deref().and_then(ticket::schedule_of) == Some(s.name.as_str())
                && !t.state.finished())
            .then(|| tid.clone())
        });
        let taken = self.tickets.contains_key(&id)
            || self.known.contains_key(&id)
            || self.record.mentions(&id).unwrap_or(true);
        if let Some(o) = open {
            skip(self, due, &format!("{o} is still open"), Some(&o));
        } else if taken {
            skip(self, due, &format!("{id} is taken already"), None);
        } else {
            let (title, text) = s.fill(&date);
            let run = author::Run {
                id: id.clone(),
                schedule: s.name.clone(),
                title,
                text,
                repo: s.repo.clone(),
                role: s.role.clone(),
                state: if s.state == "draft" {
                    State::Draft
                } else {
                    State::Queued
                },
                time: when.clone(),
            };
            self.author(&Op::Run(run)).await?;
            self.event(
                json!({"event": "schedule.ran", "schedule": s.name, "time": when, "ticket": id}),
            );
            next.ran = Some(due);
            next.ticket = Some(id);
        }
        self.remember(&s.name, next);
        Ok(())
    }

    fn remember(&mut self, name: &str, last: Last) {
        self.scheduled.insert(name.to_string(), last);
        self.save_scheduled();
    }

    fn save_scheduled(&self) {
        if let Err(e) = self.store.save_schedules(&self.scheduled) {
            eprintln!("regisseur: saving the schedules' state: {e}");
        }
    }

    /// A run's agent is up: the running lead of its schedule's `followed_by`
    /// follows it, as on the human's Follow. No lead running, nothing.
    async fn follow_run(&mut self, t: &Ticket) {
        let Some(name) = t.origin.as_deref().and_then(ticket::schedule_of) else {
            return;
        };
        let Some(role) = self
            .schedules
            .get(name)
            .and_then(|s| s.as_ref().ok())
            .and_then(|s| s.followed_by.clone())
        else {
            return;
        };
        let Some(lead) = self
            .agents
            .values()
            .find(|a| {
                a.role == role
                    && a.delivers_messages()
                    && a.status == Status::Active
                    && self.vm_alive(&a.vm)
            })
            .map(|a| a.ticket.clone())
        else {
            return;
        };
        let op = Op::Follow {
            ticket: t.id.clone(),
            lead: lead.clone(),
            on: true,
            by: Some(format!("schedule:{name}")),
        };
        match self.author(&op).await {
            Ok(c) if !c.unchanged => {
                let followers = match self.tickets.get(&t.id) {
                    Some(Ok(t)) => t.followers.clone(),
                    _ => vec![],
                };
                self.event(json!({
                    "event": "ticket.followers", "ticket": t.id, "lead": lead,
                    "followers": followers, "why": c.why, "by": format!("schedule:{name}"),
                }));
                self.catch_up(&t.id, &lead).await;
            }
            Ok(_) => {}
            Err(e) => self.event(json!({"event": "error", "ticket": t.id,
                "error": format!("attaching {lead} as a follower: {e}")})),
        }
    }

    /// Reads the instance, the work repo and GitHub again.
    async fn poll(&mut self) {
        let inst_repo = github_repo(&self.instance_repo.url).unwrap();
        let synced = match self.gh.token(&inst_repo, true).await {
            Ok(t) => self.instance_repo.sync(&t).await,
            Err(e) => Err(e),
        };
        match synced.and_then(|_| Instance::load(&self.instance_repo.dir)) {
            Ok(inst) => {
                let url = inst.settings().work.clone();
                if self.work.as_ref().is_none_or(|w| w.url != url) {
                    self.work = Some(Checkout::new(&url, &self.state_dir.join("work")));
                }
                let head = self.instance_repo.head().await;
                for w in inst.platform_type_warnings() {
                    if self.warned.insert(w.clone()) {
                        self.event(json!({"event": "instance.warning", "warning": w}));
                    }
                }
                // Asked of the host, which reads no value: a credential a rule
                // names that the owner hasn't installed.
                let held = inst.static_warnings(self.home()).await;
                for w in &held {
                    if self.warned.insert(w.clone()) {
                        self.event(json!({"event": "instance.warning", "warning": w}));
                    }
                }
                let mut described =
                    inst.describe(&self.instance_repo.url, head.as_deref(), &self.clock.now());
                if let Some(w) = described["warnings"].as_array_mut() {
                    w.extend(held.into_iter().map(Value::from));
                }
                self.described = Some(described);
                self.instance = Some(inst);
            }
            Err(e) => self.event(json!({"event": "error", "error": format!("the instance: {e}")})),
        }
        let Some(work) = &self.work else { return };
        let work_repo = github_repo(&work.url).unwrap();
        let synced = match self.gh.token(&work_repo, false).await {
            Ok(t) => work.sync(&t).await,
            Err(e) => Err(e),
        };
        if let Err(e) = synced {
            self.event(json!({"event": "error", "error": format!("the work repo: {e}")}));
            return;
        }
        let mut tickets = BTreeMap::new();
        for (id, raw) in work.tickets() {
            let parsed = ticket::parse(&id, &raw);
            if let Err(e) = &parsed
                && !matches!(self.tickets.get(&id), Some(Err(old)) if old == e)
            {
                self.event(json!({"event": "ticket.invalid", "ticket": id, "error": e}));
            }
            tickets.insert(id, parsed);
        }
        self.tickets = tickets;

        // The pull requests of tickets with work out.
        let watched: Vec<(String, String)> = self
            .tickets
            .values()
            .filter_map(|t| t.as_ref().ok())
            .filter(|t| matches!(t.state, State::InFlight | State::Review))
            .filter_map(|t| {
                self.agents
                    .values()
                    .find(|a| a.ticket == t.id && !a.delivers_messages())
                    .map(|a| (t.id.clone(), a.repo.clone()))
            })
            .collect();
        for (id, repo) in watched {
            match self
                .gh
                .pulls_from(&repo, &format!("ticket/{id}"), false)
                .await
            {
                Ok(p) => {
                    self.pulls.insert(id, p.into_iter().next());
                }
                Err(e) => self.event(json!({"event": "error", "ticket": id, "error": e})),
            }
        }

        // What the rules react to: reviews of pull requests in review, and
        // main, for the repos with branches in review.
        let settings = self.instance.as_ref().map(|i| i.settings());
        let send_review = settings.is_some_and(|s| s.has_rule("send-review"));
        let update = settings.is_some_and(|s| s.has_rule("update-branches"));
        let in_review: Vec<(String, String, u64)> = self
            .tickets
            .values()
            .filter_map(|t| t.as_ref().ok())
            .filter(|t| t.state == State::Review)
            .filter_map(|t| {
                let a = self.agents.values().find(|a| a.ticket == t.id)?;
                let p = self.pulls.get(&t.id)?.as_ref()?;
                Some((t.id.clone(), a.repo.clone(), p.number))
            })
            .collect();
        if send_review {
            for (id, repo, number) in &in_review {
                match self.gh.reviews(repo, *number).await {
                    Ok(r) => {
                        self.reviews.insert(id.clone(), r);
                    }
                    Err(e) => self.event(json!({"event": "error", "ticket": id, "error": e})),
                }
            }
        }
        if update {
            let repos: BTreeSet<String> = in_review.iter().map(|(_, r, _)| r.clone()).collect();
            for repo in repos {
                match self.gh.head(&repo).await {
                    Ok(h) => {
                        self.heads.insert(repo, h);
                    }
                    Err(e) => self.event(json!({"event": "error", "repo": repo, "error": e})),
                }
            }
        }
    }

    /// The rules the instance turns on, for tickets in review: a review
    /// goes to the agent, and its branch is brought up to main.
    async fn rules(&mut self) {
        let in_review: Vec<(Ticket, Agent, Pull)> = self
            .tickets
            .values()
            .filter_map(|t| t.as_ref().ok())
            .filter(|t| t.state == State::Review)
            .filter_map(|t| {
                let a = self.agents.values().find(|a| a.ticket == t.id)?;
                let p = self.pulls.get(&t.id)?.as_ref()?;
                (matches!(a.status, Status::Active | Status::Parked) && p.open)
                    .then(|| (t.clone(), a.clone(), p.clone()))
            })
            .collect();
        for (t, a, p) in in_review {
            if let Err(e) = self.review_rule(&t, &a, &p).await {
                self.event(json!({"event": "error", "ticket": t.id, "error": e}));
            }
        }
    }

    /// The gate for regisseur's own work in an agent's VM (`jete exec`),
    /// work that can't wait for the agent's next message: true if the VM
    /// runs and the work may go ahead now. A parked agent's VM is stopped:
    /// it's woken for `why`, the usual way (slot-limited, retried), and the
    /// work goes ahead on a later pass; then `done_with_vm`. Every such step
    /// goes through here, so none runs in a stopped VM, and none is skipped.
    /// Messages need nothing of this: any message wakes the agent itself.
    fn needs_vm(&mut self, a: &Agent, why: &'static str) -> bool {
        match a.status {
            Status::Active => self.vm_alive(&a.vm),
            Status::Parked => {
                if !self.wakes.contains(&a.vm) {
                    self.wakes.push(a.vm.clone());
                }
                self.woken_for
                    .entry(a.vm.clone())
                    .or_insert_with(|| WokenFor {
                        why,
                        turns: a.turns,
                    });
                false
            }
            Status::Blocked { .. } => false,
        }
    }

    /// regisseur's work in the VM is done: an agent woken only for it is
    /// parked again at once, for what it waits on now, if nothing came
    /// of it (no turn since, no message for one). The handshake still checks
    /// it's idle. One with a turn to take (a conflict, a message) goes on.
    fn done_with_vm(&mut self, vm: &str) {
        let Some(w) = self.woken_for.remove(vm) else {
            return;
        };
        let Some(a) = self.agents.get(vm).cloned() else {
            return;
        };
        if a.status == Status::Active
            && !a.in_turn
            && a.turns == w.turns
            && crate::runner::only_proposed(&a.pending)
        {
            let why = match self.ticket_state(&a.ticket) {
                _ if a.asked.is_some() => "question",
                Some(State::Review) => "review",
                _ => "in-flight",
            };
            self.ask_to_park(&a, why);
        }
    }

    async fn review_rule(&mut self, t: &Ticket, a: &Agent, p: &Pull) -> Result<(), String> {
        let app = self.role_app(&a.role)?;
        let bot = format!("{app}[bot]");
        let reviews = self.reviews.get(&t.id).cloned().unwrap_or_default();
        let new: Vec<Review> = lifecycle::new_reviews(&reviews, a.reviews_seen, &bot)
            .into_iter()
            .cloned()
            .collect();
        if let Some(last) = new.last() {
            for r in &new {
                let state = if r.state == "CHANGES_REQUESTED" {
                    "changes-requested"
                } else {
                    "commented"
                };
                let body =
                    json!({"pull_request": p.url, "review": r.url, "state": state, "by": r.author});
                let id = self
                    .home()
                    .send("review", &a.vm, std::slice::from_ref(&p.url), &body)
                    .await?;
                if let Some(ag) = self.agents.get_mut(&a.vm) {
                    ag.review_sent = Some(id);
                }
                self.save(&a.vm);
                self.event(json!({"event": "review", "ticket": t.id, "vm": a.vm, "review": r.url, "state": state}));
            }
            if let Some(ag) = self.agents.get_mut(&a.vm) {
                ag.reviews_seen = last.id;
            }
            self.save(&a.vm);
            self.wait_end(&a.vm, "review", Some("ready-for-review"));
            let why = format!("{} reviewed it: {}", last.author, last.url);
            return self
                .set(t, State::InFlight, Some(p.url.clone()), None, &why)
                .await;
        }

        // Up to main, unless a turn is running: then the agent is at work
        // in its clone, and this waits for the next pass. A parked one is
        // woken for it (`needs_vm`).
        let Some(head) = self.heads.get(&a.repo).cloned() else {
            return Ok(());
        };
        if a.main.as_deref() == Some(head.as_str()) {
            self.done_with_vm(&a.vm);
            return Ok(());
        }
        if a.in_turn || !self.needs_vm(a, "main moved") {
            return Ok(());
        }
        let harness = Harness::get(&a.harness)?;
        let (_, email) = self.bot(&app).await?;
        let name = format!("{} (µVM {})", a.role, a.vm);
        let mut argv: Vec<String> = ["runuser", "-u", &harness.user, "--", "env"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        for k in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
            argv.push(format!("{k}={name}"));
        }
        for k in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
            argv.push(format!("{k}={email}"));
        }
        argv.extend(["bash", "-c", lifecycle::UPDATE, "update", &a.workspace].map(String::from));
        let out = self.up(&a.vm)?.exec(&a.vm, &argv).await?;
        let result =
            lifecycle::updated(out.code, &String::from_utf8_lossy(&out.stdout), &out.stderr)?;
        if let Some(ag) = self.agents.get_mut(&a.vm) {
            ag.main = Some(head.clone());
        }
        self.save(&a.vm);
        match result {
            Updated::Current => {
                self.done_with_vm(&a.vm);
                Ok(())
            }
            Updated::Merged => {
                self.event(
                    json!({"event": "branch.updated", "ticket": t.id, "vm": a.vm, "main": head}),
                );
                self.done_with_vm(&a.vm);
                Ok(())
            }
            Updated::Conflict(files) => {
                // It has a turn to take: not parked again.
                self.woken_for.remove(&a.vm);
                let body = json!({"pull_request": p.url, "main": head, "files": files});
                self.home()
                    .send("conflict", &a.vm, std::slice::from_ref(&p.url), &body)
                    .await?;
                self.event(
                    json!({"event": "conflict", "ticket": t.id, "vm": a.vm, "files": files}),
                );
                self.wait_end(&a.vm, "conflict", None);
                let why = format!(
                    "main ({}) conflicts with it, in {}",
                    &head[..12],
                    files.join(", ")
                );
                self.set(t, State::InFlight, Some(p.url.clone()), None, &why)
                    .await
            }
        }
    }

    /// The human may queue, hold back or cancel a ticket; any other change
    /// to its state is put back, with why.
    async fn check_human_changes(&mut self) {
        let now = self.clock.epoch();
        let ids: Vec<String> = self.tickets.keys().cloned().collect();
        for id in ids {
            let Some(Ok(t)) = self.tickets.get(&id).cloned() else {
                continue;
            };
            let prev = self.known.get(&id).map(|k| k.state);
            if prev.is_none() {
                // The first time regisseur sees it: where cycle time starts.
                self.event(seen_event(&id, t.state));
            }
            if lifecycle::human_may(prev, t.state) {
                if prev != Some(t.state) {
                    if let Some(from) = prev {
                        let why = self.human_why(&id, t.state).await;
                        self.event(human_state_event(&id, from, t.state, &why));
                    }
                    let first_seen = self.known.get(&id).map_or(now, |k| k.first_seen);
                    self.known.insert(
                        id.clone(),
                        Known {
                            state: t.state,
                            first_seen,
                        },
                    );
                    let _ = self.store.save_known(&self.known);
                }
                continue;
            }
            let prev = match prev {
                Some(p) => p,
                None => {
                    // Seen first in a state the human can't set: it was
                    // never known, so it's put back to draft, from draft.
                    self.known.insert(
                        id.clone(),
                        Known {
                            state: State::Draft,
                            first_seen: now,
                        },
                    );
                    State::Draft
                }
            };
            let why = format!(
                "back to {prev}: the human may set draft, queued or cancelled, not {}",
                t.state
            );
            let reason = if prev == State::Blocked {
                t.reason.clone()
            } else {
                None
            };
            if let Err(e) = self
                .set(&t, prev, t.pull_request.clone(), reason, &why)
                .await
            {
                self.event(json!({"event": "error", "ticket": id, "error": e}));
            }
        }
    }

    /// What the human's change to `to` says for the record: what they set it
    /// to, and the work repo's commit that has it, if at hand.
    async fn human_why(&self, id: &str, to: State) -> String {
        let mut why = format!("the human set it to {to}");
        if let Some(work) = &self.work
            && let Some(sha) = work.last_commit(&format!("tickets/{id}.md")).await
        {
            why.push_str(&format!(", in the work repo's commit {sha}"));
        }
        why
    }

    async fn act(&mut self, t: &Ticket, agent: Option<&Agent>, d: Do) -> Result<(), String> {
        match d {
            Do::Spawn => self.spawn(t).await,
            Do::Remove(vm) => {
                self.remove(&vm).await;
                Ok(())
            }
            Do::Set {
                state,
                pull_request,
                reason,
            } => {
                let why = reason.clone().unwrap_or_default();
                // An agent that was blocked says why; without one, it's `other`.
                let kind = match agent.map(|a| &a.status) {
                    Some(Status::Blocked { kind, .. }) => Some(kind.as_str()),
                    _ => None,
                };
                let o = Origin {
                    kind,
                    ..Default::default()
                };
                self.set_via(
                    t,
                    state,
                    pull_request.or(t.pull_request.clone()),
                    reason,
                    &why,
                    o,
                )
                .await
            }
            Do::Block(kind, reason) => {
                if let Some(a) = agent {
                    self.block(&a.vm, kind, reason.clone());
                }
                self.set_blocked(t, kind, t.pull_request.clone(), reason)
                    .await
            }
            Do::CheckReady => {
                let a = agent.ok_or("no agent")?.clone();
                let ready = a.ready.clone().ok_or("nothing to check")?;
                let app = self.role_app(&a.role)?;
                // Looking again after GitHub's lag: not before it's time.
                let looked = self.lag.get(&a.vm).cloned();
                if looked.as_ref().is_some_and(|(id, _, at)| {
                    *id == ready.id && self.clock.since(*at) < lifecycle::LOOK_EVERY
                }) {
                    return Ok(());
                }
                let pulls = self.gh.pulls_from(&a.repo, &a.branch, true).await?;
                let checked = lifecycle::check_ready(&ready, &pulls, &a.branch, &app);
                let n = looked.filter(|(id, ..)| *id == ready.id).map_or(0, |l| l.1) + 1;
                let checked = match checked {
                    Err(e) => match lifecycle::verdict(e, n) {
                        lifecycle::Verdict::Wait => {
                            // The rest of the pass goes on; a timer wakes the loop.
                            self.lag
                                .insert(a.vm.clone(), (ready.id.clone(), n, self.clock.instant()));
                            let tick = self.wake.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(lifecycle::LOOK_EVERY).await;
                                let _ = tick.send(Event::Tick);
                            });
                            return Ok(());
                        }
                        lifecycle::Verdict::Refuse(why) => Err(why),
                    },
                    Ok(url) => Ok(url),
                };
                self.lag.remove(&a.vm);
                if let Some(a) = self.agents.get_mut(&a.vm) {
                    a.ready = None;
                    a.checked = Some(ready.id.clone());
                }
                self.save(&a.vm);
                match checked {
                    Ok(url) => {
                        self.pulls
                            .insert(t.id.clone(), pulls.into_iter().find(|p| p.url == url));
                        if t.state != State::Review {
                            self.set(t, State::Review, Some(url), None, "ready for review")
                                .await?;
                        }
                        self.wait_start(&a.vm, ready.id.clone(), "ready-for-review");
                        Ok(())
                    }
                    Err(why) => {
                        self.event(not_ready_event(&t.id, &a.vm, &why, "check"));
                        self.home()
                            .send(
                                "not-ready",
                                &a.vm,
                                &[ready.pull_request],
                                &json!({"reason": why}),
                            )
                            .await
                            .map(drop)
                    }
                }
            }
        }
    }

    /// The repos a role's GitHub token is narrowed to, and whether it's read
    /// only: a worker's own repo, with write; a lead's repos and the work
    /// repo, read only.
    fn github_scope(&self, role: &str, repo: &str) -> (Vec<String>, bool) {
        let Some(inst) = self.instance.as_ref() else {
            return (vec![repo.to_string()], false);
        };
        if !inst.delivers_messages(role) {
            return (vec![repo.to_string()], false);
        }
        let mut repos = inst.repos_of(role);
        if let Some(w) = github_repo(&inst.settings().work)
            && !repos.contains(&w)
        {
            repos.push(w);
        }
        (repos, true)
    }

    fn role_app(&self, role: &str) -> Result<String, String> {
        self.instance
            .as_ref()
            .and_then(|i| i.roles.get(role))
            .and_then(|r| r.github_app.clone())
            .ok_or_else(|| format!("no role {role}, or it has no github_app"))
    }

    async fn bot(&mut self, app: &str) -> Result<(String, String), String> {
        let id = match self.bots.get(app) {
            Some(id) => *id,
            None => {
                let id = self.gh.bot_id(app).await?;
                self.bots.insert(app.to_string(), id);
                id
            }
        };
        Ok((format!("{app}[bot]"), github::bot_email(app, id)))
    }

    /// Writes the ticket's state, and the fields with it, and commits it.
    async fn set(
        &mut self,
        t: &Ticket,
        state: State,
        pull_request: Option<String>,
        reason: Option<String>,
        why: &str,
    ) -> Result<(), String> {
        self.set_via(t, state, pull_request, reason, why, Origin::default())
            .await
    }

    /// `set` into blocked, with its kind.
    async fn set_blocked(
        &mut self,
        t: &Ticket,
        kind: &str,
        pull_request: Option<String>,
        reason: String,
    ) -> Result<(), String> {
        let o = Origin {
            kind: Some(kind),
            ..Default::default()
        };
        self.set_via(
            t,
            State::Blocked,
            pull_request,
            Some(reason.clone()),
            &reason,
            o,
        )
        .await
    }

    /// `set`, with where the change came from, for the event.
    async fn set_via(
        &mut self,
        t: &Ticket,
        state: State,
        pull_request: Option<String>,
        reason: Option<String>,
        why: &str,
        origin: Origin<'_>,
    ) -> Result<(), String> {
        let work = self.work.as_ref().ok_or("no work repo yet")?;
        let path = format!("tickets/{}.md", t.id);
        let file = work.dir.join(&path);
        let raw = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
        let agents: BTreeMap<String, String> = self
            .agents
            .values()
            .filter(|a| a.ticket == t.id)
            .map(|a| (a.role.clone(), a.vm.clone()))
            .collect();
        let mut changes = vec![("state", Some(state.as_str().to_string()))];
        if !agents.is_empty() {
            changes.push(("agents", Some(ticket::yaml_agents(&agents))));
            // A ticket that delivers messages has no branch.
            if !self
                .agents
                .values()
                .any(|a| a.ticket == t.id && a.delivers_messages())
            {
                changes.push(("branch", Some(ticket::yaml_str(&t.branch()))));
            }
        }
        changes.push((
            "pull_request",
            pull_request.as_deref().map(ticket::yaml_str),
        ));
        changes.push(("reason", reason.as_deref().map(ticket::yaml_str)));
        let new = ticket::edit(&raw, &changes)?;
        if new == raw {
            return Ok(());
        }
        std::fs::write(&file, &new).map_err(|e| format!("{path}: {e}"))?;
        let token = self
            .gh
            .token(&github_repo(&work.url).unwrap(), false)
            .await?;
        let app = self.gh.app.clone();
        let author = self.bot(&app).await?;
        let mut message = format!("{}: {state}", t.id);
        if !why.is_empty() {
            message.push_str(&format!("\n\n{why}"));
        }
        let work = self.work.as_ref().unwrap();
        work.commit(&token, &path, &message, (&author.0, &author.1))
            .await?;
        self.dirty = true;
        if let Ok(parsed) = ticket::parse(&t.id, &new) {
            self.tickets.insert(t.id.clone(), Ok(parsed));
        }
        let first_seen = self
            .known
            .get(&t.id)
            .map_or(self.clock.epoch(), |k| k.first_seen);
        let from = self
            .known
            .insert(t.id.clone(), Known { state, first_seen })
            .map(|k| k.state);
        let _ = self.store.save_known(&self.known);
        self.event(state_event(&t.id, from, state, why, origin));
        Ok(())
    }

    async fn push(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let Some(work) = &self.work else { return };
        let token = match self.gh.token(&github_repo(&work.url).unwrap(), false).await {
            Ok(t) => t,
            Err(e) => return self.event(json!({"event": "error", "error": e})),
        };
        match work.push(&token).await {
            Ok(Pushed::Yes) => {}
            Ok(Pushed::Behind) => {
                self.event(json!({"event": "work.behind", "note": "someone pushed first; the next pass does it again"}));
                self.polled = None;
            }
            Err(e) => {
                self.event(
                    json!({"event": "error", "error": format!("pushing the work repo: {e}")}),
                );
                self.polled = None;
            }
        }
    }

    // ---- Agents ----

    async fn spawn(&mut self, t: &Ticket) -> Result<(), String> {
        let inst = self.instance.as_ref().unwrap();
        let (role, repo) = match inst.assign(t.role.as_deref(), t.repo.as_deref()) {
            Ok(x) => x,
            Err(e) => return self.set_blocked(t, "spawn-failed", None, e).await,
        };
        let r = &inst.roles[&role];
        let harness = Harness::get(&r.harness)?;
        // The program's own configuration, read before a VM is started.
        let files = harness.files_for(
            r.model.as_deref(),
            role_endpoints(r).first().map(String::as_str),
        )?;
        let budget = r.budget.clone();
        let app = r.github_app.clone().unwrap();
        // The credentials the role needs were checked when the instance loaded.
        let config = inst.mime_config(&role)?;
        let rules = r.allow.clone();
        let work_url = self.work_url().unwrap_or_default();
        // What a lead reads: the repos its role lists, cloned, and the work
        // repo's tickets, through GitHub. Read only, the App's own limit too.
        let messages = inst.delivers_messages(&role);
        let clones = if messages {
            inst.repos_of(&role)
        } else {
            Vec::new()
        };
        let (scope, read_only) = self.github_scope(&role, &repo);
        let statics = inst.static_credentials(&role);
        // The skills, read before a VM is started: a missing one blocks the
        // ticket with no VM to remove.
        let skills = match harness.skills.clone() {
            None => None,
            Some(dir) => match crate::skills::load(inst, &role)
                .and_then(|(f, n)| Ok((dir, crate::skills::tar(&f)?, n)))
            {
                Ok(s) => Some(s),
                Err(e) => return self.set_blocked(t, "spawn-failed", None, e).await,
            },
        };

        // A VM that won't boot blocks the ticket, with why, rather than
        // being tried again every pass.
        // The reachable host with the most free slots; one that refuses is
        // marked full and the next is tried before the ticket waits.
        let mut tried = Vec::new();
        let (vm, host_name) = loop {
            let Some(hi) = self.pick_host(&tried) else {
                // Every host runs all it may: the ticket stays queued and
                // tries again when a slot frees, as at max_agents. It says so once.
                if self.host_waiting.insert(t.id.clone()) {
                    self.event(json!({"event": "ticket.waiting-for-host", "ticket": t.id,
                        "reason": "the host runs all the VMs it may (max_vms)"}));
                }
                return Ok(());
            };
            match self.hosts[hi].host.vm_run(&rules).await {
                Ok(vm) => {
                    self.host_waiting.remove(&t.id);
                    // It runs now: known here before any look can say so,
                    // and a look asked before this is stale for it.
                    self.hosts[hi].vms.running.insert(vm.clone());
                    self.hosts[hi].changed();
                    if let Some(n) = self.look_now.get(hi) {
                        n.notify_one();
                    }
                    break (vm, self.hosts[hi].host.name.clone());
                }
                Err(e) if host::no_slot(&e) => {
                    self.hosts[hi].refused = true;
                    tried.push(hi);
                }
                Err(e) => {
                    let reason = format!("its VM didn't start: {e}");
                    return self.set_blocked(t, "spawn-failed", None, reason).await;
                }
            }
        };
        let name = repo.split('/').nth(1).unwrap_or_default().to_string();
        let workspace = if messages {
            format!("/home/{}/repos", harness.user)
        } else {
            format!("/home/{}/{name}", harness.user)
        };
        let agent = Agent {
            vm: vm.clone(),
            ticket: t.id.clone(),
            role: role.clone(),
            repo: repo.clone(),
            // No branch: that is what says it delivers messages.
            branch: if messages { String::new() } else { t.branch() },
            workspace: workspace.clone(),
            harness: r.harness.clone(),
            status: Status::Active,
            host: Some(host_name),
            session: None,
            seen: None,
            pending: Vec::new(),
            turns: 0,
            tokens: 0,
            in_turn: false,
            turn_messages: Vec::new(),
            failures: 0,
            nudges: 0,
            asked: None,
            asks: Vec::new(),
            waiting: None,
            ready: None,
            checked: None,
            review_sent: None,
            reviews_seen: 0,
            main: None,
            note_turn: false,
            turn_for: vec![],
            woken: false,
            parked_since: None,
            parked_reason: None,
            parked_at: None,
            idle_since: None,
            woken_at: None,
            started: self.clock.now(),
        };
        self.agents.insert(vm.clone(), agent);
        self.save(&vm);
        self.event(spawned_event(&vm, &t.id, &role, &repo, &budget));

        let prepared = async {
            self.up(&vm)?.attach(&vm, &role, &config).await?;
            self.up(&vm)?.credentials(
&vm,
                    harness.credentials.iter().any(|c| c == "claude"),
                    &statics,
                    Some((&app, &scope, read_only)),
                )
                .await?;
            let url = format!("{}/blob/HEAD/tickets/{}.md", work_url, t.id);
            if messages {
                // Read-only clones on the default branch, one per repo, and no branch.
                let script = "cd && for r in \"$@\"; do git clone --quiet \"https://github.com/$r\" \"repos/$r\" || exit 1; done";
                let mut argv: Vec<String> = [
                    "runuser", "-u", &harness.user, "--", "bash", "-c", script, "prepare",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect();
                argv.extend(clones.iter().cloned());
                let out = self.up(&vm)?.exec(&vm, &argv).await?;
                if out.code != Some(0) {
                    return Err(format!("preparing its clones: {}", out.stderr.trim()));
                }
                self.copy_skills(&vm, &harness.user, &skills).await?;
                self.copy_files(&vm, &harness.user, &files).await?;
                let body = json!({
                    "ticket": t.id, "title": t.title, "text": t.text,
                    "repos": clones, "workspace": workspace,
                });
                return self.home().send("task", &vm, &[url], &body).await.map(drop);
            }
            // Its clone, on the ticket's branch: from the remote if it was
            // pushed before.
            let script = "cd && git clone --quiet \"https://github.com/$1\" \"$2\" && cd \"$2\" && \
                if git ls-remote --exit-code --heads origin \"$3\" >/dev/null; then \
                git checkout --quiet -b \"$3\" \"origin/$3\"; else git checkout --quiet -b \"$3\"; fi";
            let argv: Vec<String> = [
                "runuser", "-u", &harness.user, "--", "bash", "-c", script, "prepare", &repo, &name,
                &t.branch(),
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            let out = self.up(&vm)?.exec(&vm, &argv).await?;
            if out.code != Some(0) {
                return Err(format!("preparing its clone: {}", out.stderr.trim()));
            }
            self.copy_skills(&vm, &harness.user, &skills).await?;
                self.copy_files(&vm, &harness.user, &files).await?;
            let body = json!({
                "ticket": t.id, "title": t.title, "text": t.text, "repo": repo,
                "branch": t.branch(), "workspace": workspace,
            });
            self.home().send("task", &vm, &[url], &body).await.map(drop)
        }
        .await;
        if let Err(e) = prepared {
            let reason = format!("its agent couldn't be set up: {e}");
            self.block(&vm, "spawn-failed", reason.clone());
            return self.set_blocked(t, "spawn-failed", None, reason).await;
        }
        self.refreshed.insert(vm.clone(), self.clock.instant());
        self.start_runner(&vm).await?;
        self.set(
            t,
            State::InFlight,
            None,
            None,
            &format!("{role} in µVM {vm}"),
        )
        .await?;
        self.follow_run(t).await;
        Ok(())
    }

    /// Copies the tool skill and the role's into the harness's skills
    /// directory, as its user: at spawn only, so a woken agent keeps what it
    /// started with.
    async fn copy_skills(
        &self,
        vm: &str,
        user: &str,
        skills: &Option<(String, Vec<u8>, Vec<String>)>,
    ) -> Result<(), String> {
        let Some((dir, tar, names)) = skills else {
            return Ok(());
        };
        let mut argv: Vec<String> = [
            "runuser",
            "-u",
            user,
            "--",
            "sh",
            "-c",
            crate::skills::INSTALL,
            "skills",
            dir,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        argv.extend(names.iter().cloned());
        let out = self.up(vm)?.exec_with(vm, &argv, Some(tar)).await?;
        if out.code != Some(0) {
            return Err(format!("copying its skills: {}", out.stderr.trim()));
        }
        Ok(())
    }

    /// Writes the harness's configuration files, as its user, at spawn.
    async fn copy_files(
        &self,
        vm: &str,
        user: &str,
        files: &[(String, u32, String)],
    ) -> Result<(), String> {
        for (path, mode, content) in files {
            let mode = format!("{mode:o}");
            let argv: Vec<String> = [
                "runuser",
                "-u",
                user,
                "--",
                "sh",
                "-c",
                crate::harness::WRITE_FILE,
                "write",
                path,
                &mode,
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            let out = self
                .up(vm)?
                .exec_with(vm, &argv, Some(content.as_bytes()))
                .await?;
            if out.code != Some(0) {
                return Err(format!("writing {path}: {}", out.stderr.trim()));
            }
        }
        Ok(())
    }

    async fn start_runner(&mut self, vm: &str) -> Result<(), String> {
        let a = self.agents.get(vm).ok_or("no agent")?.clone();
        let inst = self.instance.as_ref().ok_or("no instance")?;
        let role = inst
            .roles
            .get(&a.role)
            .ok_or_else(|| format!("no role {}", a.role))?;
        let harness = Harness::get(&a.harness)?;
        let budget = role.budget.clone();
        let model = role.model.clone();
        let wait_after = inst.wait_after();
        let (repos, work) = (inst.repos_of(&a.role), inst.settings().work.clone());
        let preamble = crate::instructions::preamble(
            inst,
            &a.role,
            &crate::instructions::Facts {
                role: &a.role,
                ticket: &a.ticket,
                workspace: &a.workspace,
                repo: &a.repo,
                branch: &a.branch,
                repos: &repos,
                work: &work,
            },
        )
        .map_err(|e| format!("its instructions: {e}"))?;
        let app = self.role_app(&a.role)?;
        let (_, email) = self.bot(&app).await?;
        let (stop, stop_rx) = watch::channel(false);
        let (ctl_tx, ctl) = mpsc::unbounded_channel();
        let parked = a.status == Status::Parked;
        let runner = Runner {
            host: self.home().clone(),
            vm_host: self.host_of(vm).clone(),
            author: (format!("{} (µVM {})", a.role, a.vm), email),
            agent: a,
            harness,
            model,
            budget,
            preamble,
            wait_after,
            reports: self.reports.clone(),
            stop: stop_rx,
            ctl,
            parked,
            hold: Default::default(),
            clock: self.clock.clone(),
        };
        self.runners.insert(vm.to_string(), stop);
        self.ctls.insert(vm.to_string(), ctl_tx);
        tokio::spawn(runner.run());
        self.start_inbox(vm, None, 0);
        // After a restart, notes may have been closed already: the same
        // attach again is harmless.
        self.close_notes(vm).await;
        Ok(())
    }

    /// Runners for active agents whose VMs are there, after a restart; and
    /// fresh GitHub tokens for them, before the last ones end.
    async fn keep_running(&mut self) {
        let active: Vec<Agent> = self
            .agents
            .values()
            .filter(|a| match a.status {
                Status::Active => self.vm_alive(&a.vm),
                // A parked agent's runner waits for its messages, with no VM running.
                Status::Parked => self.vms_of(&a.vm).has(&a.vm),
                Status::Blocked { .. } => false,
            })
            .cloned()
            .collect();
        for a in active {
            if !self.runners.contains_key(&a.vm)
                && let Err(e) = self.start_runner(&a.vm).await
            {
                self.event(json!({"event": "error", "vm": a.vm, "error": format!("starting its runner: {e}")}));
            }
            let due = a.status == Status::Active
                && self.reachable(&a.vm)
                && self
                    .refreshed
                    .get(&a.vm)
                    .is_none_or(|t| self.clock.since(*t) >= REFRESH);
            if due {
                let first = !self.refreshed.contains_key(&a.vm);
                let app = match self.role_app(&a.role) {
                    Ok(app) => app,
                    Err(_) => continue,
                };
                // After a restart, barre may have lost the Claude token too
                // (it keeps credentials in memory, under /run).
                let (scope, read_only) = self.github_scope(&a.role, &a.repo);
                let statics = match (first, self.instance.as_ref()) {
                    (true, Some(i)) => i.static_credentials(&a.role),
                    _ => vec![],
                };
                let sent = match self.up(&a.vm) {
                    Ok(h) => {
                        h.credentials(&a.vm, first, &statics, Some((&app, &scope, read_only)))
                            .await
                    }
                    Err(e) => Err(e),
                };
                match sent {
                    Ok(()) => {
                        self.refreshed.insert(a.vm.clone(), self.clock.instant());
                    }
                    Err(e) => self.event(json!({"event": "error", "vm": a.vm, "error": format!("refreshing its credentials: {e}")})),
                }
            }
        }
    }

    /// The agent waits on the human for `message`.
    fn wait_start(&mut self, vm: &str, message: String, kind: &str) {
        let Some(a) = self.agents.get_mut(vm) else {
            return;
        };
        a.waiting = Some(Wait {
            message: message.clone(),
            kind: kind.into(),
        });
        let ticket = a.ticket.clone();
        self.save(vm);
        self.event(json!({"event": "wait.started", "ticket": ticket, "vm": vm, "message": message, "type": kind}));
    }

    /// The wait is over, if it's of `only` (any when `None`).
    fn wait_end(&mut self, vm: &str, why: &str, only: Option<&str>) {
        let Some(a) = self.agents.get_mut(vm) else {
            return;
        };
        if !a
            .waiting
            .as_ref()
            .is_some_and(|w| only.is_none_or(|k| w.kind == k))
        {
            return;
        }
        let w = a.waiting.take().unwrap();
        let ticket = a.ticket.clone();
        self.save(vm);
        self.event(json!({"event": "wait.ended", "ticket": ticket, "vm": vm, "message": w.message, "type": w.kind, "why": why}));
    }

    async fn remove(&mut self, vm: &str) {
        self.stop_runner(vm);
        self.wake_tries.remove(vm);
        self.wake_failing.remove(vm);
        self.woken_for.remove(vm);
        // Its host can't be asked: the VM stays, and so does the agent.
        if !self.reachable(vm) {
            if self.remove_waiting.insert(vm.to_string()) {
                let host = self.host_of(vm).name.clone();
                let ticket = self.agents.get(vm).map(|a| a.ticket.clone());
                self.event(json!({"event": "agent.remove-waiting", "vm": vm, "ticket": ticket, "host": host}));
            }
            return;
        }
        if self.vms_of(vm).has(vm)
            && let Err(e) = self.host_of(vm).vm_rm(vm).await
        {
            self.event(json!({"event": "error", "vm": vm, "error": format!("removing it: {e}")}));
            return;
        }
        self.remove_waiting.remove(vm);
        {
            let i = self.host_index(vm);
            self.hosts[i].vms.running.remove(vm);
            self.hosts[i].vms.stopped.remove(vm);
            self.hosts[i].changed();
        }
        self.look_soon(vm);
        self.wait_end(vm, "removed", None);
        let ticket = self.agents.remove(vm).map(|a| a.ticket);
        self.refreshed.remove(vm);
        let _ = self.store.forget(vm);
        self.event(json!({"event": "agent.removed", "vm": vm, "ticket": ticket}));
    }
}

/// For `regisseur serve`: runs until it's stopped.
pub async fn run(config: Config, paths: Paths) -> Result<(), String> {
    tokio::select! {
        r = serve(config, paths) => r,
        _ = tokio::signal::ctrl_c() => Ok(()),
        _ = async {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
            term.recv().await
        } => Ok(()),
    }
}

/// The `n` most recently finished tickets, newest first, from the record:
/// agents are gone by then. Those it never saw finish go last.
fn finished_listing(
    tickets: &BTreeMap<String, Result<crate::ticket::Ticket, String>>,
    spent: &BTreeMap<String, crate::events::Spent>,
    n: usize,
) -> Vec<Value> {
    let mut done: Vec<(Option<&str>, &str, &crate::ticket::Ticket)> = tickets
        .iter()
        .filter_map(|(id, t)| Some((id.as_str(), t.as_ref().ok()?)))
        .filter(|(_, t)| t.state.finished())
        .map(|(id, t)| (spent.get(id).and_then(|s| s.finished.as_deref()), id, t))
        .collect();
    // RFC 3339 times in UTC sort as text; None sorts before any time.
    done.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    done.into_iter()
        .take(n)
        .map(|(finished, id, t)| {
            let s = spent.get(id);
            let mut v = json!({
                "ticket": id, "title": t.title, "state": t.state,
                "pull_request": t.pull_request, "reason": t.reason, "role": t.role, "origin": t.origin,
                "finished": finished,
                "turns": s.map_or(0, |s| s.turns), "tokens": s.map_or(0, |s| s.tokens),
                "agents": [],
            });
            // One that never started (no agent, no turns) is a document: its text is sent.
            if t.agents.is_empty() && s.is_none_or(|s| s.turns == 0 && s.tokens == 0) {
                v["text"] = json!(t.text);
            }
            v
        })
        .collect()
}

#[cfg(test)]
mod lead_tests;

#[cfg(test)]
mod tests {
    fn config(text: &str) -> Result<Vec<String>, String> {
        let dir = std::env::temp_dir().join(format!(
            "regisseur-config-{}-{}",
            std::process::id(),
            text.len()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c.toml");
        let head = "instance = \"https://github.com/o/i\"\ngithub_app = \"a\"\nname = \"n\"\n";
        std::fs::write(&path, format!("{head}{text}")).unwrap();
        let c = Config::load(&path);
        let _ = std::fs::remove_dir_all(&dir);
        c?.host_list()
            .map(|l| l.into_iter().map(|h| h.name).collect())
    }

    #[test]
    fn no_hosts_means_one_home_host_named_by_the_machine() {
        let hosts = config("").unwrap();
        assert_eq!(hosts, [hostname()]);
    }

    #[test]
    fn one_home_host_among_the_entries_is_enough() {
        let hosts = config("[[hosts]]\nname = \"a\"\n").unwrap();
        assert_eq!(hosts, ["a"]);
    }

    #[test]
    fn a_host_name_is_checked_as_mime_checks_it() {
        for bad in ["a b", ".a", "a/b", "é", &"x".repeat(65)] {
            let e = config(&format!("[[hosts]]\nname = \"{bad}\"\n")).unwrap_err();
            assert!(e.contains("host name"), "{bad}: {e}");
        }
        assert!(config("[[hosts]]\nname = \"box-1.lan_x\"\n").is_ok());
    }

    #[test]
    fn two_home_hosts_or_none_are_refused() {
        let e = config("[[hosts]]\nname = \"a\"\n[[hosts]]\nname = \"b\"\n").unwrap_err();
        assert!(e.contains("more than one home host"), "{e}");
        let e = config("[[hosts]]\nname = \"a\"\n[[hosts]]\nname = \"a\"\n").unwrap_err();
        assert!(e.contains("listed twice"), "{e}");
    }

    #[test]
    fn an_entry_with_ssh_is_a_remote_host_and_the_home_host_comes_first() {
        let hosts =
            config("[[hosts]]\nname = \"b\"\nssh = \"u@b\"\n[[hosts]]\nname = \"a\"\n").unwrap();
        assert_eq!(hosts, ["a", "b"]);
        let e = config(
            "[[hosts]]\nname = \"b\"\nssh = \"u@b\"\n[[hosts]]\nname = \"c\"\nssh = \"u@c\"\n",
        )
        .unwrap_err();
        assert!(e.contains("no home host"), "{e}");
    }

    use super::*;
    use crate::events::Spent;

    #[test]
    fn the_work_url_is_one_definition_with_no_git_or_slash() {
        for w in [
            "https://github.com/o/w",
            "https://github.com/o/w/",
            "https://github.com/o/w.git",
        ] {
            assert_eq!(normal_work_url(w), "https://github.com/o/w", "{w}");
        }
        // Not a GitHub repo: as given, less the slash.
        assert_eq!(normal_work_url("file:///x/work/"), "file:///x/work");
    }

    fn test_agent() -> Agent {
        Agent {
            vm: "v".into(),
            ticket: "t".into(),
            role: "worker".into(),
            repo: "o/r".into(),
            branch: "ticket/t".into(),
            workspace: "/w".into(),
            harness: "claude-code".into(),
            status: Status::Active,
            host: None,
            session: None,
            seen: None,
            pending: vec![],
            turns: 0,
            tokens: 0,
            in_turn: false,
            turn_messages: Vec::new(),
            failures: 0,
            nudges: 0,
            asked: None,
            asks: Vec::new(),
            waiting: None,
            ready: None,
            checked: None,
            review_sent: None,
            reviews_seen: 0,
            main: None,
            note_turn: false,
            turn_for: vec![],
            woken: false,
            parked_since: None,
            parked_reason: None,
            parked_at: None,
            idle_since: None,
            woken_at: None,
            started: String::new(),
        }
    }

    #[tokio::test]
    async fn stop_refuses_a_draft_and_leaves_its_file() {
        let dir = std::env::temp_dir().join(format!("regisseur-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host::default();
        let (tx, _rx) = mpsc::unbounded_channel::<Event>();
        let (reports, _rr) = mpsc::unbounded_channel::<Report>();
        let (events, _) = broadcast::channel(16);
        let clock = Clock::fake();
        let mut r = Regisseur {
            gh: GitHub::fake("app", host.clone()),
            hosts: vec![Pooled {
                looked: true,
                ..Pooled::new(host)
            }],
            store: Store::new(&dir.join("state")).unwrap(),
            instance_repo: Checkout::new("https://github.com/o/i", &dir.join("instance")),
            work: None,
            instance: None,
            described: None,
            warned: Default::default(),
            tickets: BTreeMap::new(),
            known: BTreeMap::new(),
            scheduled: BTreeMap::new(),
            schedules: BTreeMap::new(),
            agents: BTreeMap::new(),
            runners: HashMap::new(),
            inboxes: HashMap::new(),
            pulls: HashMap::new(),
            lag: HashMap::new(),
            wake: tx,
            reviews: HashMap::new(),
            heads: HashMap::new(),
            ctls: HashMap::new(),
            wakes: Vec::new(),
            asking: HashMap::new(),
            wake_tries: HashMap::new(),
            wake_failing: HashMap::new(),
            host_waiting: HashSet::new(),
            remove_waiting: HashSet::new(),
            woken_for: HashMap::new(),
            said: Default::default(),
            busy: HashMap::new(),
            skipped: HashMap::new(),
            vm_dir: PathBuf::from(crate::parking::VM_DIR),
            min_free: crate::parking::MIN_FREE_BYTES,
            clock: clock.clone(),
            refreshed: HashMap::new(),
            bots: HashMap::new(),
            polled: None,
            passes: 0,
            look_now: Vec::new(),
            dirty: false,
            notices: Default::default(),
            found_down: Default::default(),
            reports,
            events,
            record: Arc::new(Record::open(&dir.join("events"), clock.clone()).unwrap()),
            state_dir: dir.clone(),
        };
        let file = dir.join("d.md");
        let text = "---\ntitle: d\nstate: draft\n---\nbody\n";
        std::fs::write(&file, text).unwrap();
        let t = crate::ticket::parse("d", text).unwrap();
        assert_eq!(t.state, State::Draft);
        r.tickets.insert("d".into(), Ok(t));
        let a = r
            .ask(&json!({"op": "stop", "ticket": "d", "via": "viewer"}))
            .await;
        assert_eq!(a["ok"], false, "{a}");
        assert_eq!(a["error"], "d is a draft: discard it, or queue it");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert_eq!(r.tickets["d"].as_ref().unwrap().state, State::Draft);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn turn_started_carries_what_the_turn_is_for() {
        let dir = std::env::temp_dir().join(format!("regisseur-for-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host::default();
        let (tx, _rx) = mpsc::unbounded_channel::<Event>();
        let (reports, _rr) = mpsc::unbounded_channel::<Report>();
        let (events, mut sub) = broadcast::channel(16);
        let clock = Clock::fake();
        let mut r = Regisseur {
            gh: GitHub::fake("app", host.clone()),
            hosts: vec![Pooled {
                looked: true,
                ..Pooled::new(host)
            }],
            store: Store::new(&dir.join("state")).unwrap(),
            instance_repo: Checkout::new("https://github.com/o/i", &dir.join("instance")),
            work: None,
            instance: None,
            described: None,
            warned: Default::default(),
            tickets: BTreeMap::new(),
            known: BTreeMap::new(),
            scheduled: BTreeMap::new(),
            schedules: BTreeMap::new(),
            agents: BTreeMap::new(),
            runners: HashMap::new(),
            inboxes: HashMap::new(),
            pulls: HashMap::new(),
            lag: HashMap::new(),
            wake: tx,
            reviews: HashMap::new(),
            heads: HashMap::new(),
            ctls: HashMap::new(),
            wakes: Vec::new(),
            asking: HashMap::new(),
            wake_tries: HashMap::new(),
            wake_failing: HashMap::new(),
            host_waiting: HashSet::new(),
            remove_waiting: HashSet::new(),
            woken_for: HashMap::new(),
            said: Default::default(),
            busy: HashMap::new(),
            skipped: HashMap::new(),
            vm_dir: PathBuf::from(crate::parking::VM_DIR),
            min_free: crate::parking::MIN_FREE_BYTES,
            clock: clock.clone(),
            refreshed: HashMap::new(),
            bots: HashMap::new(),
            polled: None,
            passes: 0,
            look_now: Vec::new(),
            dirty: false,
            notices: Default::default(),
            found_down: Default::default(),
            reports,
            events,
            record: Arc::new(Record::open(&dir.join("events"), clock.clone()).unwrap()),
            state_dir: dir.clone(),
        };
        let a = Agent {
            vm: "v".into(),
            ticket: "t".into(),
            role: "worker".into(),
            repo: "o/r".into(),
            branch: "ticket/t".into(),
            workspace: "/w".into(),
            harness: "claude-code".into(),
            status: Status::Active,
            host: None,
            session: None,
            seen: None,
            pending: vec![],
            turns: 0,
            tokens: 0,
            in_turn: false,
            turn_messages: Vec::new(),
            failures: 0,
            nudges: 0,
            asked: None,
            asks: Vec::new(),
            waiting: None,
            ready: None,
            checked: None,
            review_sent: None,
            reviews_seen: 0,
            main: None,
            note_turn: false,
            turn_for: vec![],
            woken: false,
            parked_since: None,
            parked_reason: None,
            parked_at: None,
            idle_since: None,
            woken_at: None,
            started: String::new(),
        };
        r.agents.insert("v".into(), a.clone());
        let mut p = a;
        p.in_turn = true;
        p.turn_for = vec!["answer".into(), "note".into()];
        r.report(Report::Progress(Box::new(crate::runner::Progress::of(&p))))
            .await;
        let mut started = None;
        while let Ok(e) = sub.try_recv() {
            if e["event"] == "turn.started" {
                started = Some(e);
            }
        }
        let e = started.expect("a turn.started event");
        assert_eq!(e["for"], json!(["answer", "note"]), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stop_says_where_it_came_from() {
        assert_eq!(stop_why(None), "stopped by the human, with regisseur stop");
        assert_eq!(
            stop_why(Some("viewer")),
            "stopped by the human, from the web app"
        );
        let e = state_event(
            "t",
            Some(State::Queued),
            State::Cancelled,
            stop_why(Some("viewer")),
            Origin {
                via: Some("viewer"),
                by: Some("human"),
                ..Default::default()
            },
        );
        assert_eq!(e["via"], "viewer");
        assert_eq!(e["by"], "human");
        assert!(e.get("kind").is_none(), "{e}");
        assert_eq!(e["why"], "stopped by the human, from the web app");
        let e = state_event(
            "t",
            Some(State::Queued),
            State::Cancelled,
            stop_why(None),
            Origin::default(),
        );
        assert!(e.get("via").is_none(), "{e}");
        let o = Origin {
            kind: Some("turn-timeout"),
            ..Default::default()
        };
        let e = state_event("t", Some(State::InFlight), State::Blocked, "w", o);
        assert_eq!(
            (e["kind"].as_str(), e["by"].as_str()),
            (Some("turn-timeout"), Some("regisseur"))
        );
        let e = state_event(
            "t",
            Some(State::InFlight),
            State::Blocked,
            "w",
            Origin::default(),
        );
        assert_eq!(e["kind"], "other");
    }

    #[test]
    fn turn_ended_has_each_kind_of_token_the_harness_gave() {
        let o = crate::harness::Outcome {
            tokens: 115,
            tokens_in: Some(10),
            tokens_out: Some(5),
            tokens_cache_write: Some(100),
            tokens_cache_read: None,
            ..Default::default()
        };
        let e = turn_ended_event("vm", "t", "dev", 3, 7, Some(&o), &None, false, None);
        assert_eq!(e["tokens"], 115);
        assert_eq!(
            (e["tokens_in"].as_u64(), e["tokens_out"].as_u64()),
            (Some(10), Some(5))
        );
        assert_eq!(e["tokens_cache_write"], 100);
        assert!(e.get("tokens_cache_read").is_none(), "{e}");
        let e = turn_ended_event("vm", "t", "dev", 3, 7, None, &None, false, None);
        assert_eq!(e["tokens"], Value::Null);
        assert!(e.get("tokens_in").is_none(), "{e}");
    }

    #[test]
    fn spawned_has_the_budget() {
        let b = crate::instance::Budget {
            turns: 4,
            tokens: 900,
            turn_minutes: 12,
        };
        let e = spawned_event("vm", "t", "dev", "o/r", &b);
        assert_eq!(
            e["budget"],
            json!({"turns": 4, "tokens": 900, "turn_minutes": 12})
        );
        assert_eq!(e["repo"], "o/r");
    }

    #[test]
    fn seen_and_human_changes() {
        let e = seen_event("t", State::Queued);
        assert_eq!(
            (e["event"].as_str(), e["state"].as_str()),
            (Some("ticket.seen"), Some("queued"))
        );
        let e = human_state_event(
            "t",
            State::Draft,
            State::Queued,
            "the human set it to queued",
        );
        assert_eq!(
            (e["by"].as_str(), e["from"].as_str()),
            (Some("human"), Some("draft"))
        );
        assert_eq!(e["why"], "the human set it to queued");
    }

    #[test]
    fn proposed_says_what_became_of_it() {
        let ok = Ok(author::Change {
            id: "x".into(),
            from: None,
            to: Some(State::Draft),
            content: None,
            why: String::new(),
            subject: None,
            unchanged: false,
        });
        let (body, refs) = proposed_body("x", &ok, Some("https://github.com/o/work"));
        assert_eq!(body, json!({"ticket": "x", "outcome": "draft"}));
        assert_eq!(refs, ["https://github.com/o/work/blob/HEAD/tickets/x.md"]);
        let (body, refs) = proposed_body("x", &Err("x is in use".into()), None);
        assert_eq!(
            body,
            json!({"ticket": "x", "outcome": "refused", "reason": "x is in use"})
        );
        assert!(refs.is_empty());
        // Both fit the type's schema.
        let schema: Value = serde_json::from_str(include_str!("../types/proposed.json")).unwrap();
        let v = jsonschema::validator_for(&schema).unwrap();
        assert!(v.is_valid(&json!({"ticket": "x", "outcome": "draft"})));
        assert!(v.is_valid(&body));
        assert!(!v.is_valid(&json!({"ticket": "x", "outcome": "maybe"})));
    }

    #[test]
    fn not_ready_has_a_kind() {
        assert_eq!(not_ready_event("t", "vm", "r", "nudge")["kind"], "nudge");
        assert_eq!(
            not_ready_event("t", "vm", "r", "check")["event"],
            "not-ready"
        );
    }

    #[test]
    fn lists_the_latest_finished_newest_first() {
        let t = |id: &str, state: &str| {
            let raw = format!(
                "---\ntitle: T {id}\nrole: lead\norigin: \"lead:vm1\"\nstate: {state}\npull_request: https://x/pull/1\n---\n"
            );
            (id.to_string(), crate::ticket::parse(id, &raw))
        };
        let tickets: BTreeMap<_, _> = [
            t("old", "done"),
            t("new", "cancelled"),
            t("lost", "done"),
            t("busy", "in-flight"),
        ]
        .into();
        let at = |s: &str, turns, tokens| Spent {
            finished: Some(s.into()),
            turns,
            tokens,
        };
        let spent: BTreeMap<_, _> = [
            ("old".to_string(), at("2026-01-01T00:00:00Z", 3, 300)),
            ("new".to_string(), at("2026-02-01T00:00:00Z", 1, 50)),
            ("busy".to_string(), at("2025-01-01T00:00:00Z", 1, 1)),
        ]
        .into();
        let all = finished_listing(&tickets, &spent, 10);
        let ids: Vec<_> = all.iter().map(|t| t["ticket"].as_str().unwrap()).collect();
        assert_eq!(ids, ["new", "old", "lost"]);
        assert_eq!(all[0]["state"], "cancelled");
        assert_eq!(all[0]["finished"], "2026-02-01T00:00:00Z");
        assert_eq!(all[1]["turns"], 3);
        assert_eq!(all[1]["tokens"], 300);
        assert_eq!(all[1]["pull_request"], "https://x/pull/1");
        assert_eq!(all[1]["title"], "T old");
        // The role comes with it: the web app marks a finished lead.
        assert_eq!(all[1]["role"], "lead");
        // And its origin: a lead's trace includes the tickets it proposed, finished or not.
        assert_eq!(all[1]["origin"], "lead:vm1");
        assert_eq!(all[2]["finished"], Value::Null);
        assert_eq!(finished_listing(&tickets, &spent, 1).len(), 1);
        assert!(finished_listing(&tickets, &spent, 0).is_empty());
    }

    fn waiting_lab(name: &str) -> (Regisseur, broadcast::Receiver<Value>, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("regisseur-wait-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host::default();
        let (tx, _rx) = mpsc::unbounded_channel::<Event>();
        let (reports, _rr) = mpsc::unbounded_channel::<Report>();
        let (events, sub) = broadcast::channel(64);
        let clock = Clock::fake();
        let mut r = Regisseur {
            gh: GitHub::fake("app", host.clone()),
            hosts: vec![Pooled {
                looked: true,
                ..Pooled::new(host)
            }],
            store: Store::new(&dir.join("state")).unwrap(),
            instance_repo: Checkout::new("https://github.com/o/i", &dir.join("instance")),
            work: None,
            instance: None,
            described: None,
            warned: Default::default(),
            tickets: BTreeMap::new(),
            known: BTreeMap::new(),
            scheduled: BTreeMap::new(),
            schedules: BTreeMap::new(),
            agents: BTreeMap::new(),
            runners: HashMap::new(),
            inboxes: HashMap::new(),
            pulls: HashMap::new(),
            lag: HashMap::new(),
            wake: tx,
            reviews: HashMap::new(),
            heads: HashMap::new(),
            ctls: HashMap::new(),
            wakes: Vec::new(),
            asking: HashMap::new(),
            wake_tries: HashMap::new(),
            wake_failing: HashMap::new(),
            host_waiting: HashSet::new(),
            remove_waiting: HashSet::new(),
            woken_for: HashMap::new(),
            said: Default::default(),
            busy: HashMap::new(),
            skipped: HashMap::new(),
            vm_dir: PathBuf::from(crate::parking::VM_DIR),
            min_free: crate::parking::MIN_FREE_BYTES,
            clock: clock.clone(),
            refreshed: HashMap::new(),
            bots: HashMap::new(),
            polled: None,
            passes: 0,
            look_now: Vec::new(),
            dirty: false,
            notices: Default::default(),
            found_down: Default::default(),
            reports,
            events,
            record: Arc::new(Record::open(&dir.join("events"), clock.clone()).unwrap()),
            state_dir: dir.clone(),
        };
        r.agents.insert("v".into(), test_agent());
        let text = "---\ntitle: T\nstate: review\n---\nbody\n";
        r.tickets
            .insert("t".into(), Ok(crate::ticket::parse("t", text).unwrap()));
        (r, sub, dir)
    }

    fn waits(sub: &mut broadcast::Receiver<Value>) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        while let Ok(e) = sub.try_recv() {
            let k = e["event"].as_str().unwrap_or_default();
            if k == "wait.started" || k == "wait.ended" {
                assert_eq!(e["ticket"], "t");
                assert_eq!(e["vm"], "v");
                out.push((
                    k.to_string(),
                    e["type"].as_str().unwrap().to_string(),
                    e["why"].as_str().unwrap_or("").to_string(),
                ));
            }
        }
        out
    }

    #[tokio::test]
    async fn ls_sends_the_text_of_tickets_that_have_not_started() {
        let (mut r, _sub, dir) = waiting_lab("txt");
        for (id, state) in [("d", "draft"), ("q", "queued")] {
            let raw = format!("---\ntitle: T\nstate: {state}\n---\nbody of {id}\n");
            r.tickets
                .insert(id.into(), Ok(crate::ticket::parse(id, &raw).unwrap()));
        }
        let l = r.listing(None);
        let get = |id: &str| l.iter().find(|v| v["ticket"] == id).unwrap().clone();
        assert_eq!(get("d")["text"], "body of d");
        assert_eq!(get("q")["text"], "body of q");
        // "t" is in review with an agent: its conversation carries the brief.
        assert!(get("t").get("text").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn show_sends_the_text_of_every_ticket() {
        let (mut r, _sub, dir) = waiting_lab("showtxt");
        for (id, state) in [("d", "draft"), ("f", "done")] {
            let raw = format!("---\ntitle: T\nstate: {state}\n---\nbody of {id}\n");
            r.tickets
                .insert(id.into(), Ok(crate::ticket::parse(id, &raw).unwrap()));
        }
        for id in ["d", "t", "f"] {
            let v = r.ask(&json!({"op": "show", "ticket": id})).await;
            assert_eq!(v["ok"], true, "{id}: {v}");
            assert!(v["ticket"]["text"].is_string(), "{id}: {v}");
        }
        let l = r.listing(None);
        assert!(l.iter().any(|v| v["ticket"] == "t"));
        assert!(
            l.iter()
                .filter(|v| v["ticket"] == "t")
                .all(|v| v.get("text").is_none())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finished_ticket_sends_its_text_only_if_it_never_started() {
        let raw = "---\ntitle: T\nstate: cancelled\n---\nthe brief\n";
        let tickets: BTreeMap<_, _> = ["never", "ran"]
            .map(|id| (id.to_string(), crate::ticket::parse(id, raw)))
            .into();
        let spent: BTreeMap<_, _> = [(
            "ran".to_string(),
            Spent {
                finished: None,
                turns: 2,
                tokens: 9,
            },
        )]
        .into();
        let all = finished_listing(&tickets, &spent, 10);
        let get = |id: &str| all.iter().find(|v| v["ticket"] == id).unwrap();
        assert_eq!(get("never")["text"], "the brief");
        assert!(get("ran").get("text").is_none());
    }

    fn api_wait(r: &Regisseur) -> (Value, Value) {
        let l = r.listing(None);
        let a = &l[0]["agents"][0];
        (
            a["waiting_for_human"].clone(),
            a["waiting_for_answer"].clone(),
        )
    }

    fn turn(asked: Option<&str>) -> Report {
        Report::Turn {
            vm: "v".into(),
            outcome: None,
            asked: asked.map(String::from),
            room_asked: Box::default(),
            ready: None,
            seconds: 1,
            failure: None,
            moved: true,
        }
    }

    #[tokio::test]
    async fn a_ready_for_review_is_acknowledged_once_handled_and_read_again_if_not() {
        let (mut r, _sub, dir) = waiting_lab("system-ack");
        let script = dir.join("sudo");
        // Written aside and renamed into place: a script exec'd right after
        // being written can meet ETXTBSY while another test thread forks.
        let aside = dir.join("sudo.new");
        std::fs::write(
            &aside,
            format!(
                "#!/bin/bash\necho \"$*\" >> {}/calls\nexit 0\n",
                dir.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&aside, &script).unwrap();
        r.hosts[0].host = Host {
            name: "home".into(),
            sudo: vec![script.to_string_lossy().into_owned()],
            instance: "test".into(),
            remote: None,
        };
        let ready = json!({"id": "01R1", "from": "worker:v", "type": "ready-for-review",
            "body": {"pull_request": "https://github.com/o/r/pull/1", "head": "abc"}});

        // Handled, but regisseur died before it could say so: no place is
        // saved, the message is read again, and the ticket moves to review.
        r.bus(vec![ready.clone()]).await;
        assert_eq!(r.agents["v"].ready.as_ref().unwrap().id, "01R1");
        assert!(!dir.join("calls").exists());
        assert_eq!(Store::new(&dir.join("state")).unwrap().system_after(), None);
        r.agents.get_mut("v").unwrap().ready = None;
        r.bus(vec![ready]).await;
        assert_eq!(r.agents["v"].ready.as_ref().unwrap().id, "01R1");

        // Handled and saved: the place is kept across a restart, and the
        // message acknowledged.
        r.handled("01R1").await;
        assert_eq!(
            Store::new(&dir.join("state"))
                .unwrap()
                .system_after()
                .as_deref(),
            Some("01R1")
        );
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        assert!(
            calls.contains("ack --instance test --for system --upto 01R1"),
            "{calls}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_question_sets_the_wait_and_an_answer_clears_it() {
        let (mut r, mut sub, dir) = waiting_lab("q");
        r.report(turn(Some("Q1"))).await;
        assert_eq!(
            api_wait(&r),
            (json!({"message": "Q1", "type": "question"}), json!("Q1"))
        );
        // The answer starts a turn.
        let mut p = r.agents["v"].clone();
        p.in_turn = true;
        p.turn_for = vec!["answer".into()];
        r.report(Report::Progress(Box::new(crate::runner::Progress::of(&p))))
            .await;
        assert!(r.agents["v"].waiting.is_none());
        assert_eq!(
            waits(&mut sub),
            [
                ("wait.started".into(), "question".into(), "".into()),
                ("wait.ended".into(), "question".into(), "answer".into())
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_review_wait_is_cleared_by_the_review_or_a_conflict_and_not_by_a_note_or_a_merge_of_main()
     {
        let (mut r, mut sub, dir) = waiting_lab("rv");
        r.wait_start("v", "R1".into(), "ready-for-review");
        // Not a question, so no waiting_for_answer; a note turn leaves it.
        assert_eq!(
            api_wait(&r),
            (
                json!({"message": "R1", "type": "ready-for-review"}),
                Value::Null
            )
        );
        let mut p = r.agents["v"].clone();
        p.in_turn = true;
        p.note_turn = true;
        p.turn_for = vec!["note".into()];
        r.report(Report::Progress(Box::new(crate::runner::Progress::of(&p))))
            .await;
        r.report(turn(None)).await;
        assert!(r.agents["v"].waiting.is_some());
        // A clean branch.updated is no call to wait_end: still waiting.
        r.wait_end("v", "review", Some("question"));
        assert!(r.agents["v"].waiting.is_some());
        // A second ready-for-review sets it again.
        r.wait_start("v", "R2".into(), "ready-for-review");
        assert_eq!(r.agents["v"].waiting.as_ref().unwrap().message, "R2");
        r.wait_end("v", "review", Some("ready-for-review"));
        assert!(r.agents["v"].waiting.is_none());
        r.wait_start("v", "R3".into(), "ready-for-review");
        r.wait_end("v", "conflict", None);
        assert!(r.agents["v"].waiting.is_none());
        let got = waits(&mut sub);
        let why: Vec<&str> = got.iter().map(|w| w.2.as_str()).collect();
        assert_eq!(why, ["", "", "review", "", "conflict"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn removing_an_agent_ends_its_wait() {
        let (mut r, mut sub, dir) = waiting_lab("rm");
        r.wait_start("v", "R1".into(), "ready-for-review");
        r.remove("v").await;
        assert!(r.agents.is_empty());
        let got = waits(&mut sub);
        assert_eq!(
            got[1],
            (
                "wait.ended".into(),
                "ready-for-review".into(),
                "removed".into()
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
