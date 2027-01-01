//! The instance: `instance.toml` in a checkout of the instance repo
//! (docs/design/instances.md), as regisseur reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

/// The message types regisseur sends and reads. Their shapes are its own,
/// so their schemas are here; an instance names them in its channels, but
/// can't define them.
pub const BUILTIN: &[(&str, &str)] = &[
    ("task", include_str!("../types/task.json")),
    (
        "ready-for-review",
        include_str!("../types/ready-for-review.json"),
    ),
    ("not-ready", include_str!("../types/not-ready.json")),
    ("review", include_str!("../types/review.json")),
    ("note", include_str!("../types/note.json")),
    ("question", include_str!("../types/question.json")),
    ("answer", include_str!("../types/answer.json")),
    ("progress", include_str!("../types/progress.json")),
    ("reply", include_str!("../types/reply.json")),
    ("conflict", include_str!("../types/conflict.json")),
    (
        "propose-ticket",
        include_str!("../types/propose-ticket.json"),
    ),
    ("proposed", include_str!("../types/proposed.json")),
    ("nothing-to-do", include_str!("../types/nothing-to-do.json")),
    (
        "propose-review",
        include_str!("../types/propose-review.json"),
    ),
];

/// The names of the web app's role palette (`web/src/style/tokens.ts`, `roles`):
/// a role's `color` is one of them. A test reads the web file to keep the two equal.
pub const ROLE_PALETTE: &[&str] = &["slate", "sage", "mist", "rose", "lilac", "clay"];

/// Role names the platform keeps for itself: they are mime's own parties.
pub const RESERVED_ROLES: &[&str] = &["human", "system", "barre"];

/// The rules there are: an event, and the built-in action it may trigger,
/// with the message type the action sends to the role
/// (docs/design/regisseur.md#rules).
pub const RULES: &[(&str, &str, &str)] = &[
    ("review.submitted", "send-review", "review"),
    ("main.updated", "update-branches", "conflict"),
    ("ticket.state", "notify-proposer", "progress"),
];

/// The rules that concern pull requests: a role that delivers messages never
/// has one, so it needs no channel for them.
pub const PULL_REQUEST_RULES: &[&str] = &["send-review", "update-branches"];

/// The ways a role delivers: a pull request, or messages (it talks with the
/// human and ends only when stopped).
pub const DELIVERS: &[&str] = &["pull-request", "messages"];

/// The channels a role that delivers a pull request needs, for the lifecycle.
const NEEDED: &[(&str, &str)] = &[
    ("system", "task"),
    ("system", "not-ready"),
    ("role", "ready-for-review"),
];

/// What a role that delivers messages needs: its task, and nothing else
/// (no pull request, so no ready-for-review and nothing to nudge).
const NEEDED_MESSAGES: &[(&str, &str)] = &[("system", "task")];

#[derive(Debug, Deserialize)]
pub struct Instance {
    pub name: String,
    #[serde(default)]
    pub roles: BTreeMap<String, Role>,
    #[serde(default)]
    pub repos: Vec<Repo>,
    #[serde(default)]
    pub mime: Option<Mime>,
    #[serde(default)]
    pub regisseur: Option<Settings>,
    /// Tickets written on a timer (docs/design/schedules.md).
    #[serde(default)]
    pub schedules: Vec<crate::schedule::Schedule>,
    /// The instance's directory, for the schema files.
    #[serde(skip)]
    pub dir: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub github_app: Option<String>,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default = "claude_code")]
    pub harness: String,
    /// The model the harness runs, as the model server names it: for a
    /// harness whose adapter takes one (`{model}`), and only for it.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "pull_request")]
    pub delivers: String,
    /// A Markdown file in the instance repo: what the role is for and how
    /// the team works. The lifecycle's default if it's left out.
    #[serde(default)]
    pub instructions: Option<String>,
    /// Folders of `skills/` in the instance repo, copied into the agent's
    /// VM at spawn, with the tool skill every role gets.
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub budget: Budget,
    /// How many open drafts (`state: draft`, proposed by it) one VM of the
    /// role may have.
    #[serde(default = "three")]
    pub drafts: usize,
    /// When its idle agents are parked; none, if it's left out.
    #[serde(default)]
    pub parking: crate::parking::Parking,
    /// A name in the web app's palette (`ROLE_PALETTE`): the role's colour in
    /// the GUI. Left out, the app takes one from the role's name.
    #[serde(default)]
    pub color: Option<String>,
}

fn three() -> usize {
    3
}

fn claude_code() -> String {
    "claude-code".into()
}

fn pull_request() -> String {
    "pull-request".into()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Budget {
    /// Turns over the ticket's life.
    pub turns: u32,
    /// One turn longer than this is stopped.
    pub turn_minutes: u64,
    /// Tokens, as the harness counts them.
    pub tokens: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            turns: 30,
            turn_minutes: 60,
            tokens: 5_000_000,
        }
    }
}

impl Budget {
    /// Why a note can't be taken after `turns` turns and `tokens` tokens,
    /// if the budget is spent: a note costs a turn.
    pub fn refuses_notes(&self, turns: u32, tokens: u64) -> Option<String> {
        if turns >= self.turns {
            Some(format!(
                "a note costs a turn, and this ticket's budget of {} turns is spent",
                self.turns
            ))
        } else if tokens >= self.tokens {
            Some(format!(
                "a note costs a turn, and this ticket's budget of {} tokens is spent",
                self.tokens
            ))
        } else {
            None
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Repo {
    pub url: String,
    #[serde(default)]
    pub roles: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Mime {
    #[serde(default)]
    pub wait_after: Option<Vec<String>>,
    #[serde(default)]
    pub types: BTreeMap<String, String>,
    #[serde(default)]
    pub channels: Vec<Channel>,
    /// The room templates (docs/design/rooms.md).
    #[serde(default)]
    pub rooms: Vec<crate::rooms::Template>,
}

#[derive(Clone, Debug, Deserialize, serde::Serialize)]
pub struct Channel {
    pub from: String,
    pub to: String,
    pub types: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The work repo, https://github.com/OWNER/REPO.
    pub work: String,
    /// regisseur's GitHub App. The host's configuration says it too, since
    /// it's needed to read the instance; install-regisseur copies it there.
    pub github_app: String,
    #[serde(default = "two")]
    pub max_agents: usize,
    /// Whether the web app's Post on a proposed review posts it, as
    /// regisseur's App (docs/design/lead-assists.md). Off unless set.
    #[serde(default)]
    pub post_reviews: bool,
    /// The reactions beyond the lifecycle.
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub on: String,
    #[serde(rename = "do")]
    pub action: String,
}

impl Settings {
    /// Whether the instance turns on the rule with this action.
    pub fn has_rule(&self, action: &str) -> bool {
        self.rules.iter().any(|r| r.action == action)
    }
}

fn two() -> usize {
    2
}

/// A barre rule, `name[:ports][@credential]`, as its parts: the credential's
/// name, never a value.
fn allow_rule(rule: &str) -> Value {
    let (target, credential) = match rule.split_once('@') {
        Some((t, c)) => (t, Some(c)),
        None => (rule, None),
    };
    let (name, ports) = match target.split_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (target, None),
    };
    json!({"rule": rule, "name": name, "ports": ports, "credential": credential})
}

/// OWNER/REPO from https://github.com/OWNER/REPO(.git).
pub fn github_repo(url: &str) -> Option<String> {
    let r = url
        .strip_prefix("https://github.com/")?
        .trim_end_matches('/')
        .trim_end_matches(".git");
    crate::is_repo(r).then(|| r.to_string())
}

/// The credentials barre sets itself from what the host mints or holds for
/// every instance; any other a rule names is one the owner installed.
pub const BUILT_IN_CREDENTIALS: [&str; 3] = ["claude", "github-git", "github-api"];

/// The credential in an allow rule (`name[:ports]@credential`), if any.
pub fn rule_credential(rule: &str) -> Option<&str> {
    rule.split_once('@').map(|(_, c)| c)
}

/// The model endpoints a role's rules name (`x.endpoint.internal@cred`):
/// the reserved names, once each.
pub fn role_endpoints(role: &Role) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for rule in &role.allow {
        let name = rule.split_once('@').map_or(rule.as_str(), |(n, _)| n);
        let name = name.split(':').next().unwrap_or_default();
        if name.ends_with(crate::harness::ENDPOINT_SUFFIX) && !out.iter().any(|o| o == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// Whether `model` is safe to put in a command and a JSON file: the
/// characters a model server's names have.
fn is_model_name(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 200
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/@+-".contains(c))
}

/// The required fields of regisseur's own type `name`, from its schema, as
/// "`field` (description), ...": what an agent is told in its preamble, so
/// no hand-written list can drift from the schema.
pub fn required_fields(name: &str) -> String {
    let schema: Value = BUILTIN
        .iter()
        .find(|(b, _)| *b == name)
        .and_then(|(_, s)| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let props = &schema["properties"];
    schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|f| match props[f]["description"].as_str() {
            Some(d) => {
                // Lower-case a first word's capital, so it reads mid-sentence.
                let mut c = d.trim_end_matches('.').chars();
                let text = match (c.next(), c.clone().next()) {
                    (Some(a), Some(b)) if a.is_uppercase() && b.is_lowercase() => {
                        format!("{}{}", a.to_lowercase(), c.as_str())
                    }
                    _ => d.trim_end_matches('.').to_string(),
                };
                format!("`{f}` ({text})")
            }
            None => format!("`{f}`"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The properties of `schema`, at any depth, with no `description` (a
/// property that is a local `$ref` has its target's), as dotted paths.
pub fn undescribed_fields(schema: &Value) -> Vec<String> {
    fn described(root: &Value, v: &Value) -> bool {
        if v.get("description")
            .is_some_and(|d| d.as_str().is_some_and(|d| !d.trim().is_empty()))
        {
            return true;
        }
        v.get("$ref")
            .and_then(Value::as_str)
            .and_then(|r| r.strip_prefix('#'))
            .and_then(|p| root.pointer(p))
            .is_some_and(|t| described(root, t))
    }
    fn walk(root: &Value, v: &Value, path: &str, out: &mut Vec<String>) {
        let Some(o) = v.as_object() else { return };
        if let Some(props) = o.get("properties").and_then(Value::as_object) {
            for (k, p) in props {
                let at = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                if !described(root, p) {
                    out.push(at.clone());
                }
                walk(root, p, &at, out);
            }
        }
        for k in ["items", "additionalProperties"] {
            if let Some(i) = o.get(k) {
                walk(root, i, path, out);
            }
        }
        if let Some(defs) = o.get("$defs").and_then(Value::as_object) {
            for (k, d) in defs {
                walk(root, d, &format!("$defs.{k}"), out);
            }
        }
    }
    let mut out = vec![];
    walk(schema, schema, "", &mut out);
    out
}

impl Instance {
    /// Reads and checks `dir/instance.toml`.
    pub fn load(dir: &Path) -> Result<Instance, String> {
        let path = dir.join("instance.toml");
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut inst: Instance =
            toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        inst.dir = dir.to_path_buf();
        inst.check()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(inst)
    }

    /// The platform types the instance still defines in `[mime.types]`. For
    /// now a warning: the definition is ignored, the built-in schema is used.
    /// It is to become an error once the instance repos are clean.
    pub fn platform_type_warnings(&self) -> Vec<String> {
        let Some(mime) = &self.mime else {
            return vec![];
        };
        mime.types
            .keys()
            .filter(|t| BUILTIN.iter().any(|(b, _)| b == *t))
            .map(|t| {
                format!(
                    "{t} is a platform type: its definition here is ignored; remove it from mime/types"
                )
            })
            .collect()
    }

    /// The credentials the host holds that `role`'s rules use (`name@CRED`,
    /// not built in), sorted, once each: names only, never a value.
    pub fn static_credentials(&self, role: &str) -> Vec<String> {
        let all: BTreeSet<&str> = self
            .roles
            .get(role)
            .into_iter()
            .flat_map(|r| r.allow.iter())
            .filter_map(|a| rule_credential(a))
            .filter(|c| !BUILT_IN_CREDENTIALS.contains(c))
            .collect();
        all.into_iter().map(String::from).collect()
    }

    /// Warnings for the credentials the roles' rules use that the host
    /// doesn't have installed (`agent-credentials --check-static`, which
    /// reads no value). If the host can't be asked, that is the warning.
    pub async fn static_warnings(&self, host: &crate::host::Host) -> Vec<String> {
        let mut w = vec![];
        for role in self.roles.keys() {
            let names = self.static_credentials(role);
            if names.is_empty() {
                continue;
            }
            match host.missing_static(&names).await {
                Ok(missing) => w.extend(missing.into_iter().map(|c| {
                    format!(
                        "role {role}: credential {c} isn't installed for {n} (scripts/install-credential {n} {c})",
                        n = self.name
                    )
                })),
                Err(e) => w.push(format!(
                    "role {role}: couldn't ask whether its credentials {} are installed: {e}",
                    names.join(", ")
                )),
            }
        }
        w
    }

    /// Everything wrong with the instance that needs no files: reserved
    /// role names, and credentials a
    /// role's `allow` lacks. All of them, so `regisseur check` reports the lot.
    fn setup_problems(&self) -> Vec<String> {
        let mut out = vec![];
        for (name, role) in &self.roles {
            if name == "schedule" {
                out.push(
                    "role name schedule is reserved: a scheduled ticket's origin is schedule:NAME"
                        .to_string(),
                );
            }
            if let Some(c) = &role.color {
                if !ROLE_PALETTE.contains(&c.as_str()) {
                    out.push(format!(
                        "role {name}: color {c:?} isn't in the palette ({})",
                        ROLE_PALETTE.join(", ")
                    ));
                }
            }
            if RESERVED_ROLES.contains(&name.as_str()) {
                out.push(format!(
                    "role name {name} is reserved ({}): rename the role",
                    RESERVED_ROLES.join(", ")
                ));
            }
            let mut needs: Vec<String> = match crate::harness::Harness::get(&role.harness) {
                Ok(h) => {
                    match (&role.model, h.takes_model()) {
                        (None, true) => out.push(format!(
                            "role {name}: harness {} runs a model: set model = \"...\"",
                            role.harness
                        )),
                        (Some(_), false) => out.push(format!(
                            "role {name}: harness {} takes no model: remove model",
                            role.harness
                        )),
                        (Some(m), true) if !is_model_name(m) => out.push(format!(
                            "role {name}: model {m:?} has characters a model name doesn't (letters, digits and . _ : / @ + -)"
                        )),
                        _ => {}
                    }
                    if h.takes_endpoint() {
                        let n = role_endpoints(role).len();
                        if n != 1 {
                            out.push(format!(
                                "role {name}: harness {} needs exactly one model endpoint in allow (x{}@credential), not {n}",
                                role.harness,
                                crate::harness::ENDPOINT_SUFFIX
                            ));
                        }
                    }
                    h.credentials
                }
                Err(e) => {
                    out.push(format!("role {name}: {e}"));
                    vec![]
                }
            };
            if role.delivers == "pull-request" {
                needs.extend(["github-git".into(), "github-api".into()]);
            }
            for c in needs {
                if !role.allow.iter().any(|a| a.ends_with(&format!("@{c}"))) {
                    out.push(format!(
                        "role {name}'s allow rules give no credential {c} (NAME@{c})"
                    ));
                }
            }
        }
        out
    }

    fn check(&self) -> Result<(), String> {
        let problems = self.setup_problems();
        if !problems.is_empty() {
            return Err(problems.join("\n"));
        }
        let settings = self
            .regisseur
            .as_ref()
            .ok_or("no [regisseur] section: regisseur needs one")?;
        github_repo(&settings.work).ok_or_else(|| {
            format!(
                "regisseur.work must be https://github.com/OWNER/REPO: {}",
                settings.work
            )
        })?;
        for r in &settings.rules {
            if !RULES
                .iter()
                .any(|(on, action, _)| *on == r.on && *action == r.action)
            {
                let known: Vec<String> = RULES
                    .iter()
                    .map(|(on, a, _)| format!("{a} on {on}"))
                    .collect();
                return Err(format!(
                    "no rule {} on {}; there are: {}",
                    r.action,
                    r.on,
                    known.join(", ")
                ));
            }
        }
        for r in &self.repos {
            github_repo(&r.url).ok_or_else(|| {
                format!("repo url must be https://github.com/OWNER/REPO: {}", r.url)
            })?;
        }
        let mime = self
            .mime
            .as_ref()
            .ok_or("no [mime] section: regisseur's agents are on the bus")?;
        let rooms = crate::rooms::problems(self);
        if !rooms.is_empty() {
            return Err(rooms.join("\n"));
        }
        for (name, role) in &self.roles {
            if !crate::is_name(name) {
                return Err(format!("bad role name: {name}"));
            }
            if !DELIVERS.contains(&role.delivers.as_str()) {
                return Err(format!(
                    "role {name} delivers {}: it may be {}",
                    role.delivers,
                    DELIVERS.join(" or ")
                ));
            }
            if role.github_app.is_none() {
                return Err(format!("role {name} has no github_app"));
            }
            // Every channel the lifecycle uses must be declared: nothing is
            // added silently.
            let needed = if role.delivers == "messages" {
                NEEDED_MESSAGES
            } else {
                NEEDED
            };
            for (from, ty) in needed {
                let (from, to) = if *from == "system" {
                    ("system", name.as_str())
                } else {
                    (name.as_str(), "system")
                };
                if !mime
                    .channels
                    .iter()
                    .any(|c| c.from == from && c.to == to && c.types.iter().any(|t| t == ty))
                {
                    return Err(format!(
                        "regisseur needs a mime channel from {from} to {to} carrying {ty}"
                    ));
                }
            }
            // A role that may propose hears back.
            let proposes = mime.channels.iter().any(|c| {
                c.from == *name && c.to == "system" && c.types.iter().any(|t| t == "propose-ticket")
            });
            if proposes
                && !mime.channels.iter().any(|c| {
                    c.from == "system" && c.to == *name && c.types.iter().any(|t| t == "proposed")
                })
            {
                return Err(format!(
                    "{name} may send propose-ticket, so regisseur needs a mime channel from system to {name} carrying proposed"
                ));
            }
            // A messages role may be a follower, if a template has one: it is told too.
            let follows = role.delivers == "messages"
                && mime
                    .rooms
                    .iter()
                    .any(|t| t.members.iter().any(|m| m.who == "follower"));
            // And those the rules use. notify-proposer writes to proposers and followers only.
            for (_, action, ty) in RULES {
                if settings.has_rule(action)
                    && (*action != "notify-proposer" || proposes || follows)
                    && !(role.delivers == "messages" && PULL_REQUEST_RULES.contains(action))
                    && !mime.channels.iter().any(|c| {
                        c.from == "system" && c.to == *name && c.types.iter().any(|t| t == ty)
                    })
                {
                    return Err(format!(
                        "the rule {action} needs a mime channel from system to {name} carrying {ty}"
                    ));
                }
            }
            // And the attach configuration must build.
            self.mime_config(name)?;
            let (errors, _) = crate::instructions::check_role(self, name);
            if let Some(e) = errors.into_iter().next() {
                return Err(e);
            }
            let (errors, _) = crate::skills::check_role(self, name);
            if let Some(e) = errors.into_iter().next() {
                return Err(e);
            }
        }
        let schedules = self.schedule_problems();
        if !schedules.is_empty() {
            return Err(schedules.join("\n"));
        }
        Ok(())
    }

    /// Everything wrong with the schedules: all of it.
    fn schedule_problems(&self) -> Vec<String> {
        let mut out = vec![];
        let mut seen = BTreeSet::new();
        for s in &self.schedules {
            if !seen.insert(&s.name) {
                out.push(format!("schedule name {} is used twice", s.name));
                continue;
            }
            out.extend(crate::schedule::problems(s));
            let fine = crate::instructions::relative(&s.template);
            let who = format!("schedule {}", s.name);
            if fine {
                match std::fs::read_to_string(self.dir.join(&s.template))
                    .map_err(|e| format!("template {}: {e}", s.template))
                    .and_then(|raw| {
                        crate::schedule::Template::parse(&raw)
                            .map_err(|e| format!("template {}: {e}", s.template))
                    }) {
                    Ok(t) => {
                        if let Err(e) = self.assign(t.role.as_deref(), t.repo.as_deref()) {
                            out.push(format!("{who}: template {}: {e}", s.template));
                        }
                    }
                    Err(e) => out.push(format!("{who}: {e}")),
                }
            }
            if let Some(f) = &s.followed_by {
                match self.roles.get(f) {
                    None => out.push(format!("{who}: followed_by {f} is not a role of the instance")),
                    Some(r) if r.delivers != "messages" => out.push(format!(
                        "{who}: followed_by {f} must be a role that delivers messages (a lead's), not {}",
                        r.delivers
                    )),
                    Some(_) => {}
                }
            }
        }
        out
    }

    /// Each schedule, as the `instance` op and `regisseur check` say it:
    /// with the next time it runs after `now` (epoch seconds).
    pub fn describe_schedules(&self, now: i64) -> Vec<Value> {
        self.schedules
            .iter()
            .map(|s| {
                let next = crate::schedule::Timing::parse(&s.cron, &s.tz)
                    .ok()
                    .and_then(|t| t.after(now))
                    .map(crate::schedule::rfc3339);
                json!({
                    "name": s.name, "template": s.template, "cron": s.cron, "tz": s.tz,
                    "state": s.state, "followed_by": s.followed_by, "next": next,
                })
            })
            .collect()
    }

    /// Every warning `regisseur check` prints for a loaded instance.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = self.platform_type_warnings();
        w.extend(self.description_warnings());
        w.extend(self.headline_warnings());
        for r in self.roles.keys() {
            w.extend(crate::instructions::check_role(self, r).1);
        }
        for r in self.roles.keys() {
            w.extend(crate::skills::check_role(self, r).1);
        }
        w
    }

    /// Warnings, one per field without a `description` in a type a channel
    /// carries, regisseur's own or the instance's: the type, the field and
    /// the file. Not errors: an instance that hasn't described its fields
    /// yet still loads.
    pub fn description_warnings(&self) -> Vec<String> {
        let Some(mime) = &self.mime else {
            return vec![];
        };
        let names: BTreeSet<&String> = mime.channels.iter().flat_map(|c| &c.types).collect();
        let mut out = vec![];
        for t in names {
            let (file, text) = if let Some((_, s)) = BUILTIN.iter().find(|(b, _)| b == t) {
                (format!("regisseur's types/{t}.json"), s.to_string())
            } else if let Some(f) = mime.types.get(t) {
                let path = self.dir.join(f);
                match std::fs::read_to_string(&path) {
                    Ok(s) => (path.display().to_string(), s),
                    Err(_) => continue, // mime_config reports it
                }
            } else {
                continue;
            };
            let Ok(schema) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            for field in undescribed_fields(&schema) {
                out.push(format!(
                    "type {t}: field {field} has no description ({file})"
                ));
            }
        }
        out
    }

    pub fn settings(&self) -> &Settings {
        self.regisseur.as_ref().unwrap()
    }

    /// The questions the agent waits on an answer to.
    pub fn wait_after(&self) -> Vec<String> {
        self.mime
            .as_ref()
            .and_then(|m| m.wait_after.clone())
            .unwrap_or_else(|| vec!["question".into()])
    }

    /// The schema of a type, regisseur's own or the instance's.
    fn type_schema(&self, t: &str) -> Result<Value, String> {
        let mime = self.mime.as_ref().ok_or("no [mime] section")?;
        if let Some((_, s)) = BUILTIN.iter().find(|(b, _)| *b == t) {
            return Ok(serde_json::from_str(s).unwrap());
        }
        let file = mime
            .types
            .get(t)
            .ok_or_else(|| {
                format!(
                    "a mime channel carries {t}, which is neither a platform type nor defined in [mime.types]; \
                     the platform's types are in {} (an instance's own go in [mime.types])",
                    crate::message_types::REFERENCE
                )
            })?;
        let path = self.dir.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("mime type {t}: {}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("mime type {t}: {}: {e}", path.display()))
    }

    /// `{TYPE: SCHEMA}` for every type any channel carries: what the web
    /// app renders a message from.
    pub fn all_types(&self) -> Result<Value, String> {
        let mime = self.mime.as_ref().ok_or("no [mime] section")?;
        let names: BTreeSet<&String> = mime.channels.iter().flat_map(|c| &c.types).collect();
        let mut types = serde_json::Map::new();
        for t in names {
            types.insert(t.clone(), self.type_schema(t)?);
        }
        Ok(Value::Object(types))
    }

    /// Warnings, one per type a channel carries that has no `x-headline`,
    /// or names a field the type doesn't have.
    pub fn headline_warnings(&self) -> Vec<String> {
        let Ok(Value::Object(types)) = self.all_types() else {
            return vec![];
        };
        types
            .iter()
            .filter_map(|(t, schema)| match schema.get("x-headline") {
                None => Some(format!(
                    "type {t}: no x-headline (the field its message leads with)"
                )),
                Some(Value::String(f)) if schema.pointer(&format!("/properties/{f}")).is_some() => {
                    None
                }
                Some(h) => Some(format!(
                    "type {t}: x-headline {h} is not a field of the type"
                )),
            })
            .collect()
    }

    /// For `mime attach`: the channels to and from `role`, and the schemas
    /// of the types they carry and of the types it posts or reads in rooms
    /// (mime checks a room post against the sender's schemas, and the
    /// human's against the members').
    pub fn mime_config(&self, role: &str) -> Result<Value, String> {
        let mime = self.mime.as_ref().ok_or("no [mime] section")?;
        let channels: Vec<&Channel> = mime
            .channels
            .iter()
            .filter(|c| c.from == role || c.to == role)
            .collect();
        let mut names: BTreeSet<String> = channels
            .iter()
            .flat_map(|c| c.types.iter().cloned())
            .collect();
        names.extend(crate::instructions::room_types(self, role));
        let mut types = serde_json::Map::new();
        for t in names {
            let schema = self.type_schema(&t)?;
            types.insert(t, schema);
        }
        Ok(json!({"types": types, "channels": channels}))
    }

    /// What the `instance` op answers, from what is loaded: the instance's
    /// configuration, as written, and the commit it was loaded at. It names
    /// credentials and holds none, and has no host path. Reads the role
    /// files, so it's built when the instance is loaded, not per request.
    pub fn describe(&self, repo_url: &str, commit: Option<&str>, loaded_at: &str) -> Value {
        let settings = self.settings();
        let roles: BTreeMap<&String, Value> = self
            .roles
            .iter()
            .map(|(name, r)| {
                let access = if r.delivers == "messages" {
                    "read"
                } else {
                    "write"
                };
                let repos: Vec<Value> = self
                    .repos_of(name)
                    .into_iter()
                    .map(|repo| json!({"repo": repo, "access": access}))
                    .collect();
                let allow: Vec<Value> = r.allow.iter().map(|a| allow_rule(a)).collect();
                let mut v = json!({
                    "github_app": r.github_app,
                    "delivers": r.delivers,
                    "repos": repos,
                    "allow": allow,
                    "budget": {
                        "turns": r.budget.turns,
                        "turn_minutes": r.budget.turn_minutes,
                        "tokens": r.budget.tokens,
                    },
                    "drafts": r.drafts,
                    "skills": r.skills,
                    "instructions": self.role_text(r),
                    "instructions_file": r.instructions,
                    "color": r.color,
                });
                if r.parking.any() {
                    let mut p = serde_json::Map::new();
                    for (k, secs) in [
                        ("in-flight", r.parking.in_flight),
                        ("review", r.parking.review),
                        ("question", r.parking.question),
                    ] {
                        if let Some(s) = secs {
                            p.insert(k.into(), json!(s));
                        }
                    }
                    v["parking"] = Value::Object(p);
                }
                (name, v)
            })
            .collect();
        let (channels, types) = match &self.mime {
            Some(m) => (json!(m.channels), json!(m.types.keys().collect::<Vec<_>>())),
            None => (json!([]), json!([])),
        };
        let rules: Vec<Value> = settings
            .rules
            .iter()
            .map(|r| json!({"event": r.on, "action": r.action}))
            .collect();
        let (short, full) = match commit {
            Some(c) => (json!(c.chars().take(7).collect::<String>()), json!(c)),
            None => (Value::Null, Value::Null),
        };
        // The schema of every type a channel carries, as the text of its file,
        // and which of them are the platform's.
        let schemas: BTreeMap<String, String> = match self.all_types() {
            Ok(Value::Object(m)) => m
                .into_iter()
                .map(|(k, v)| (k, serde_json::to_string_pretty(&v).unwrap_or_default()))
                .collect(),
            _ => BTreeMap::new(),
        };
        let platform: Vec<&str> = BUILTIN.iter().map(|(n, _)| *n).collect();
        json!({
            "ok": true,
            "name": self.name,
            "repo": repo_url,
            "commit": {"short": short, "full": full},
            "loaded_at": loaded_at,
            "work": crate::serve::normal_work_url(&settings.work),
            "max_agents": settings.max_agents,
            "post_reviews": settings.post_reviews,
            "rules": rules,
            "roles": roles,
            "channels": channels,
            "rooms": self.room_templates(),
            "types": types,
            "platform_types": platform,
            "schemas": schemas,
            "warnings": self.warnings(),
        })
    }

    /// The text a role is given from the instance: its file as written, or
    /// the lifecycle's default, with the placeholders left as they are (they
    /// are filled per agent). Not regisseur's preamble.
    fn role_text(&self, r: &Role) -> String {
        let text = match &r.instructions {
            Some(path) => std::fs::read_to_string(self.dir.join(path))
                .unwrap_or_else(|_| "(the file couldn't be read)".into()),
            None if r.delivers == "messages" => include_str!("../roles/messages.md").into(),
            None => include_str!("../roles/pull-request.md").into(),
        };
        text.trim().to_string()
    }

    /// The repos (OWNER/REPO) that list `role`.
    pub fn repos_of(&self, role: &str) -> Vec<String> {
        self.repos
            .iter()
            .filter(|r| r.roles.iter().any(|x| x == role))
            .filter_map(|r| github_repo(&r.url))
            .collect()
    }

    /// Whether `role` delivers messages, not a pull request.
    pub fn delivers_messages(&self, role: &str) -> bool {
        self.roles
            .get(role)
            .is_some_and(|r| r.delivers == "messages")
    }

    /// The role a ticket goes to, and the repo it works on (none, for a
    /// role that delivers messages and was given none).
    pub fn assign(
        &self,
        role: Option<&str>,
        repo: Option<&str>,
    ) -> Result<(String, String), String> {
        let role = match role {
            Some(r) => {
                if !self.roles.contains_key(r) {
                    return Err(format!("the instance has no role {r}"));
                }
                r.to_string()
            }
            // A ticket with no role goes to the one role that delivers a pull
            // request: a lead is only for a ticket that says `role: lead`.
            None => {
                let mut workers = self
                    .roles
                    .iter()
                    .filter(|(_, r)| r.delivers == "pull-request")
                    .map(|(n, _)| n);
                match (workers.next(), workers.next()) {
                    (Some(only), None) => only.clone(),
                    _ => {
                        return Err("the instance has several roles: say which, with role".into());
                    }
                }
            }
        };
        let mine = self.repos_of(&role);
        // A role that delivers messages reads all its repos: none is its one.
        if self.roles[&role].delivers == "messages" {
            return match repo {
                Some(r) if !mine.iter().any(|m| m == r) => {
                    Err(format!("role {role} doesn't work on {r}"))
                }
                _ => Ok((role, repo.unwrap_or_default().to_string())),
            };
        }
        let repo = match repo {
            Some(r) if mine.iter().any(|m| m == r) => r.to_string(),
            Some(r) => return Err(format!("role {role} doesn't work on {r}")),
            None if mine.len() == 1 => mine[0].clone(),
            None if mine.is_empty() => return Err(format!("role {role} works on no repo")),
            None => {
                return Err(format!(
                    "role {role} works on several repos: say which, with repo"
                ));
            }
        };
        Ok((role, repo))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample(dir: &Path, types: &str, extra: &str) -> Result<Instance, String> {
        std::fs::create_dir_all(dir.join("mime")).unwrap();
        std::fs::write(
            dir.join("mime/ask.json"),
            r#"{"type": "object", "required": ["text"]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("instance.toml"),
            format!(
                r#"
name = "example"

[roles.worker]
github_app = "example-worker"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]

[[repos]]
url = "https://github.com/o/r"
roles = ["worker"]

[regisseur]
work = "https://github.com/o/work"
github_app = "example-regisseur"

[mime.types]
ask = "mime/ask.json"
{types}

[[mime.channels]]
from = "worker"
to = "human"
types = ["ask"]
{extra}
"#
            ),
        )
        .unwrap();
        Instance::load(dir)
    }

    const SYSTEM: &str = r#"
[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review"]
"#;

    #[test]
    fn describe_has_the_configuration_and_nothing_secret() {
        let dir =
            std::env::temp_dir().join(format!("regisseur-describe-op-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inst = sample(&dir, "", SYSTEM).unwrap();
        let v = inst.describe(
            "https://github.com/o/instance",
            Some("0123456789abcdef0123456789abcdef01234567"),
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(v["name"], "example");
        assert_eq!(v["commit"]["short"], "0123456");
        assert_eq!(
            v["commit"]["full"],
            "0123456789abcdef0123456789abcdef01234567"
        );
        assert_eq!(v["loaded_at"], "2026-01-01T00:00:00Z");
        assert_eq!(v["work"], "https://github.com/o/work");
        assert_eq!(v["max_agents"], 2);
        let w = &v["roles"]["worker"];
        assert_eq!(w["github_app"], "example-worker");
        assert_eq!(w["delivers"], "pull-request");
        assert_eq!(w["repos"], json!([{"repo": "o/r", "access": "write"}]));
        assert_eq!(w["allow"][0]["name"], "api.anthropic.com");
        assert_eq!(w["allow"][0]["credential"], "claude");
        assert_eq!(w["budget"]["turns"], 30);
        assert_eq!(w["drafts"], 3);
        assert!(w["instructions"].as_str().unwrap().len() > 10);
        assert_eq!(v["channels"][0]["from"], "worker");
        assert_eq!(v["types"], json!(["ask"]));
        // The platform's types are told apart, and every type's schema is there.
        assert!(
            v["platform_types"]
                .as_array()
                .unwrap()
                .contains(&json!("task"))
        );
        assert!(
            !v["platform_types"]
                .as_array()
                .unwrap()
                .contains(&json!("ask"))
        );
        assert!(
            v["schemas"]["task"]
                .as_str()
                .unwrap()
                .contains("\"title\": \"task\"")
        );
        assert!(v["schemas"]["ask"].is_string());
        assert!(v["warnings"].is_array());
        // The credential is named; no host path is anywhere in it.
        let text = v.to_string();
        assert!(!text.contains(&dir.display().to_string()), "{text}");
        assert!(!text.contains("/var/") && !text.contains("/etc/"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn allow_rules_split_into_name_ports_and_credential() {
        assert_eq!(
            allow_rule("registry.npmjs.org:443"),
            json!({"rule": "registry.npmjs.org:443", "name": "registry.npmjs.org", "ports": "443", "credential": null})
        );
        assert_eq!(
            allow_rule("github.com@github-git")["credential"],
            "github-git"
        );
    }

    #[test]
    fn every_field_of_regisseurs_own_types_has_a_description() {
        let mut bad = vec![];
        let ticket = ("ticket", include_str!("../types/ticket.json"));
        for (name, text) in BUILTIN.iter().chain([&ticket]) {
            let schema: Value = serde_json::from_str(text).unwrap();
            for f in undescribed_fields(&schema) {
                bad.push(format!("types/{name}.json: {f}"));
            }
        }
        assert!(bad.is_empty(), "undescribed fields: {bad:#?}");
    }

    #[test]
    fn an_undescribed_field_in_an_instance_type_warns_but_loads() {
        let dir = std::env::temp_dir().join(format!("regisseur-describe-{}", std::process::id()));
        let inst = sample(&dir, "", SYSTEM).unwrap();
        assert!(inst.description_warnings().is_empty());
        std::fs::write(
            dir.join("mime/ask.json"),
            r#"{"type": "object", "properties": {"text": {"type": "string"}, "ok": {"description": "d", "type": "string"}}}"#,
        )
        .unwrap();
        let w = Instance::load(&dir).unwrap().description_warnings();
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].contains("type ask") && w[0].contains("field text"),
            "{w:?}"
        );
        assert!(w[0].contains("ask.json"), "{w:?}");
    }

    #[test]
    fn every_type_of_regisseurs_own_names_a_headline_that_is_a_field() {
        for (name, text) in BUILTIN {
            let schema: Value = serde_json::from_str(text).unwrap();
            let f = schema["x-headline"]
                .as_str()
                .unwrap_or_else(|| panic!("{name}: no x-headline"));
            assert!(schema["properties"].get(f).is_some(), "{name}: {f}");
        }
    }

    #[test]
    fn a_type_without_a_headline_or_with_a_missing_one_warns() {
        let dir = std::env::temp_dir().join(format!("regisseur-headline-{}", std::process::id()));
        let inst = sample(&dir, "", SYSTEM).unwrap();
        let w = inst.headline_warnings();
        assert!(
            w.iter().any(|w| w.contains("type ask: no x-headline")),
            "{w:?}"
        );
        std::fs::write(
            dir.join("mime/ask.json"),
            r#"{"x-headline": "nope", "type": "object", "properties": {"text": {"type": "string"}}}"#,
        )
        .unwrap();
        let w = Instance::load(&dir).unwrap().headline_warnings();
        assert!(
            w.iter()
                .any(|w| w.contains("type ask") && w.contains("not a field")),
            "{w:?}"
        );
        std::fs::write(
            dir.join("mime/ask.json"),
            r#"{"x-headline": "text", "type": "object", "properties": {"text": {"type": "string"}}}"#,
        )
        .unwrap();
        let inst = Instance::load(&dir).unwrap();
        assert!(inst.headline_warnings().is_empty());
        assert!(inst.all_types().unwrap()["ask"].is_object());
    }

    #[test]
    fn a_parking_policy_names_real_states_and_durations() {
        let dir = std::env::temp_dir().join(format!("regisseur-parking-{}", std::process::id()));
        let with = |p: &str| sample(&dir, "", &format!("{SYSTEM}\n[roles.worker.parking]\n{p}"));
        let inst = with("review = \"10m\"\nquestion = \"30m\"\n").unwrap();
        let p = &inst.roles["worker"].parking;
        assert_eq!(
            (p.review, p.question, p.in_flight),
            (Some(600), Some(1800), None)
        );
        // No table: nothing is parked.
        assert!(
            !sample(&dir, "", SYSTEM).unwrap().roles["worker"]
                .parking
                .any()
        );
        // Anything but a ticket state or `question` is refused, and says so.
        for key in ["idle = \"10m\"", "in_review = \"10m\"", "queued = \"1m\""] {
            let e = with(key).unwrap_err();
            assert!(e.contains("unknown field"), "{key}: {e}");
        }
        let e = with("review = \"ten minutes\"").unwrap_err();
        assert!(e.contains("isn't a duration"), "{e}");
        let e = with("review = 600").unwrap_err();
        assert!(e.contains("invalid type"), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rules_need_their_channels() {
        let dir = std::env::temp_dir().join(format!("regisseur-rules-{}", std::process::id()));
        let rules = "\n[[regisseur.rules]]\non = \"review.submitted\"\ndo = \"send-review\"\n";
        // The rule's table goes in [regisseur]'s place: after the sample's.
        let with = |channels: &str| sample(&dir, "", &format!("{rules}{SYSTEM}{channels}"));
        let e = with("").unwrap_err();
        assert!(
            e.contains("send-review needs a mime channel from system to worker carrying review"),
            "{e}"
        );
        let inst =
            with("\n[[mime.channels]]\nfrom = \"system\"\nto = \"worker\"\ntypes = [\"review\"]\n")
                .unwrap();
        assert!(inst.settings().has_rule("send-review"));
        assert!(!inst.settings().has_rule("update-branches"));
        let bad = sample(
            &dir,
            "",
            "\n[[regisseur.rules]]\non = \"main.updated\"\ndo = \"send-review\"\n",
        )
        .unwrap_err();
        assert!(bad.contains("no rule send-review on main.updated"), "{bad}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn loads_and_builds_the_attach_configuration() {
        let dir = std::env::temp_dir().join(format!("regisseur-inst-{}", std::process::id()));
        let inst = sample(&dir, "", SYSTEM).unwrap();
        assert_eq!(inst.settings().max_agents, 2);
        assert_eq!(inst.roles["worker"].budget.turns, 30);
        let c = inst.mime_config("worker").unwrap();
        assert_eq!(c["channels"].as_array().unwrap().len(), 3);
        assert_eq!(c["types"]["ask"]["required"][0], "text");
        assert_eq!(c["types"]["task"]["title"], "task");
        assert_eq!(
            inst.assign(None, None).unwrap(),
            ("worker".to_string(), "o/r".to_string())
        );
        assert!(inst.assign(None, Some("o/other")).is_err());
        assert!(inst.assign(Some("planner"), None).is_err());

        // A missing channel is named.
        let e = sample(&dir, "", "").unwrap_err();
        assert!(e.contains("from system to worker carrying task"), "{e}");
        // regisseur's own types can't be redefined, the ones agents talk with
        // (question, answer, progress) included: for now the definition is
        // ignored, with a warning, and the built-in schema is used.
        for t in ["task", "question", "answer", "progress"] {
            let inst = sample(&dir, &format!("{t} = \"mime/ask.json\""), SYSTEM).unwrap();
            let w = inst.warnings();
            assert!(
                w.iter().any(|w| w.contains(&format!(
                    "{t} is a platform type: its definition here is ignored; remove it from mime/types"
                ))),
                "{w:?}"
            );
            let own: Value =
                serde_json::from_str(BUILTIN.iter().find(|(b, _)| *b == t).unwrap().1).unwrap();
            assert_eq!(inst.type_schema(t).unwrap(), own);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn proposing_needs_a_way_back() {
        let dir = std::env::temp_dir().join(format!("regisseur-propose-{}", std::process::id()));
        let propose = "\n[[mime.channels]]\nfrom = \"worker\"\nto = \"system\"\ntypes = [\"propose-ticket\"]\n";
        let e = sample(&dir, "", &format!("{SYSTEM}{propose}")).unwrap_err();
        assert!(e.contains("system to worker carrying proposed"), "{e}");
        let back =
            "\n[[mime.channels]]\nfrom = \"system\"\nto = \"worker\"\ntypes = [\"proposed\"]\n";
        let inst = sample(&dir, "", &format!("{SYSTEM}{propose}{back}")).unwrap();
        assert_eq!(inst.roles["worker"].drafts, 3);
        let c = inst.mime_config("worker").unwrap();
        assert_eq!(c["types"]["propose-ticket"]["title"], "propose-ticket");
        assert_eq!(c["types"]["proposed"]["title"], "proposed");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const LEAD: &str = r#"
[roles.lead]
delivers = "messages"
github_app = "example-lead"
allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]
drafts = 20

[[mime.channels]]
from = "lead"
to = "human"
types = ["question", "reply", "progress"]

[[mime.channels]]
from = "lead"
to = "system"
types = ["propose-ticket"]
"#;

    fn to_lead(types: &str) -> String {
        format!("\n[[mime.channels]]\nfrom = \"system\"\nto = \"lead\"\ntypes = [{types}]\n")
    }

    #[test]
    fn the_attach_config_has_the_types_of_the_roles_rooms() {
        let dir = std::env::temp_dir().join(format!("regisseur-room-types-{}", std::process::id()));
        let rooms = r#"
[[mime.rooms]]
for = ["worker"]
members = [
  { who = "agent",    post = ["question", "progress"], wake = ["answer", "note"] },
  { who = "human",    post = ["answer", "note"] },
  { who = "proposer", read = true, wake = ["question"] },
]

[[mime.rooms]]
for = ["lead"]
members = [
  { who = "agent", post = ["propose-review"], wake = ["answer"] },
  { who = "human", post = ["answer"] },
]
"#;
        let inst = sample(
            &dir,
            "",
            &format!(
                "{SYSTEM}{LEAD}{}{rooms}",
                to_lead("\"task\", \"proposed\", \"progress\"")
            ),
        )
        .unwrap();
        // The worker posts question and progress in its room and reads the
        // human's answer and note there, though no channel carries them.
        let w = inst.mime_config("worker").unwrap();
        for t in ["question", "progress", "answer", "note"] {
            assert!(
                w["types"].get(t).is_some(),
                "worker lacks {t}: {}",
                w["types"]
            );
        }
        // The lead posts propose-review in its own room, and reads its
        // proposals' rooms as proposer.
        let l = inst.mime_config("lead").unwrap();
        for t in ["propose-review", "answer", "question", "progress", "note"] {
            assert!(
                l["types"].get(t).is_some(),
                "lead lacks {t}: {}",
                l["types"]
            );
        }
        // Channels are as before: rooms add types, not channels.
        assert!(
            w["channels"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["from"] != "human")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_role_that_delivers_messages_needs_its_task_and_no_pull_request_channels() {
        let dir = std::env::temp_dir().join(format!("regisseur-lead-{}", std::process::id()));
        let with =
            |lead: &str, rules: &str| sample(&dir, "", &format!("{SYSTEM}{LEAD}{lead}{rules}"));
        // Its task and what it's told of its proposals: loads, with no
        // not-ready or ready-for-review channel.
        let inst = with(&to_lead("\"task\", \"proposed\""), "").unwrap();
        assert_eq!(inst.roles["lead"].delivers, "messages");
        assert_eq!(inst.roles["lead"].drafts, 20);
        assert!(inst.delivers_messages("lead") && !inst.delivers_messages("worker"));
        assert!(inst.mime_config("lead").is_ok());
        // No role named still means the worker; a lead is for `role: lead`,
        // and has no one repo.
        assert_eq!(inst.assign(None, None).unwrap().0, "worker");
        assert_eq!(
            inst.assign(Some("lead"), None).unwrap(),
            ("lead".to_string(), String::new())
        );
        assert!(inst.assign(Some("lead"), Some("o/other")).is_err());
        // Without system -> lead: task, it's refused, with why.
        let e = with(&to_lead("\"proposed\""), "").unwrap_err();
        assert!(e.contains("from system to lead carrying task"), "{e}");
        // Some other way to deliver doesn't exist.
        let e = sample(
            &dir,
            "",
            &format!("{SYSTEM}{}", LEAD.replace("messages", "report")),
        )
        .unwrap_err();
        assert!(
            e.contains("delivers report: it may be pull-request or messages"),
            "{e}"
        );

        // notify-proposer: the proposer needs system -> lead: progress.
        let rule = "\n[[regisseur.rules]]\non = \"ticket.state\"\ndo = \"notify-proposer\"\n";
        let e = with(&to_lead("\"task\", \"proposed\""), rule).unwrap_err();
        assert!(
            e.contains("the rule notify-proposer needs a mime channel from system to lead carrying progress"),
            "{e}"
        );
        let inst = with(&to_lead("\"task\", \"proposed\", \"progress\""), rule).unwrap();
        assert!(inst.settings().has_rule("notify-proposer"));
        // The rule is on ticket.state, nothing else.
        let bad = "\n[[regisseur.rules]]\non = \"main.updated\"\ndo = \"notify-proposer\"\n";
        let e = with(&to_lead("\"task\", \"proposed\", \"progress\""), bad).unwrap_err();
        assert!(e.contains("no rule notify-proposer on main.updated"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    const ALL_RULES: &str = "\n[[regisseur.rules]]\non = \"review.submitted\"\ndo = \"send-review\"\n\n[[regisseur.rules]]\non = \"main.updated\"\ndo = \"update-branches\"\n\n[[regisseur.rules]]\non = \"ticket.state\"\ndo = \"notify-proposer\"\n";

    fn to_worker(types: &str) -> String {
        format!("\n[[mime.channels]]\nfrom = \"system\"\nto = \"worker\"\ntypes = [{types}]\n")
    }

    #[test]
    fn pull_request_rules_skip_roles_that_deliver_messages() {
        let dir = std::env::temp_dir().join(format!("regisseur-skip-{}", std::process::id()));
        let with = |worker: &str, lead: &str| {
            sample(
                &dir,
                "",
                &format!(
                    "{SYSTEM}{LEAD}{ALL_RULES}{}{}",
                    to_worker(worker),
                    to_lead(lead)
                ),
            )
        };
        let lead = "\"task\", \"proposed\", \"progress\"";
        // The lead has no review or conflict channel: it passes.
        with("\"review\", \"conflict\"", lead).unwrap();
        // A pull request role still needs both.
        let e = with("\"conflict\"", lead).unwrap_err();
        assert!(
            e.contains("send-review needs a mime channel from system to worker carrying review"),
            "{e}"
        );
        let e = with("\"review\"", lead).unwrap_err();
        assert!(
            e.contains(
                "update-branches needs a mime channel from system to worker carrying conflict"
            ),
            "{e}"
        );
        // A messages role that proposes still needs progress.
        let e = with("\"review\", \"conflict\"", "\"task\", \"proposed\"").unwrap_err();
        assert!(
            e.contains(
                "notify-proposer needs a mime channel from system to lead carrying progress"
            ),
            "{e}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_role_must_have_what_it_needs_and_a_name_that_is_free() {
        let dir = std::env::temp_dir().join(format!("regisseur-needs-{}", std::process::id()));
        // The sample's worker has everything; take its credentials away.
        let bare = |a: &str| {
            let _ = sample(&dir, "", SYSTEM);
            let t = std::fs::read_to_string(dir.join("instance.toml")).unwrap();
            let t = t.replace(
                r#"allow = ["api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api"]"#,
                a,
            );
            std::fs::write(dir.join("instance.toml"), t).unwrap();
            Instance::load(&dir)
        };
        let e = bare(r#"allow = ["api.anthropic.com@claude", "api.github.com@github-api"]"#)
            .unwrap_err();
        assert!(e.contains("role worker") && e.contains("github-git"), "{e}");
        let e =
            bare(r#"allow = ["github.com@github-git", "api.github.com@github-api"]"#).unwrap_err();
        assert!(e.contains("role worker") && e.contains("claude"), "{e}");
        // Every missing one is reported, not the first only.
        let e = bare("allow = []").unwrap_err();
        assert!(
            e.contains("claude") && e.contains("github-git") && e.contains("github-api"),
            "{e}"
        );
        // A role that delivers messages needs no GitHub credentials.
        let lead = LEAD.replace(
            r#", "github.com@github-git", "api.github.com@github-api""#,
            "",
        );
        let inst = sample(
            &dir,
            "",
            &format!("{SYSTEM}{lead}{}", to_lead("\"task\", \"proposed\"")),
        );
        assert!(inst.is_ok(), "{inst:?}");
        let t = std::fs::read_to_string(dir.join("instance.toml")).unwrap();
        for name in RESERVED_ROLES {
            std::fs::write(
                dir.join("instance.toml"),
                t.replace("[roles.lead]", &format!("[roles.{name}]")),
            )
            .unwrap();
            let e = Instance::load(&dir).unwrap_err();
            assert!(e.contains(&format!("role name {name} is reserved")), "{e}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repo_urls() {
        assert_eq!(
            github_repo("https://github.com/o/r.git").as_deref(),
            Some("o/r")
        );
        assert_eq!(
            github_repo("https://github.com/o/r/").as_deref(),
            Some("o/r")
        );
        assert_eq!(github_repo("https://gitlab.com/o/r"), None);
        assert_eq!(github_repo("https://github.com/o/r/x"), None);
    }
}

#[cfg(test)]
mod room_tests {
    use super::tests::sample;
    use super::*;

    const SYSTEM: &str = r#"
[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready"]

[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review"]

[roles.lead]
delivers = "messages"
github_app = "example-lead"
allow = ["api.anthropic.com@claude"]

[[mime.channels]]
from = "system"
to = "lead"
types = ["task"]
"#;

    fn load(name: &str, rooms: &str) -> Result<Instance, String> {
        let dir =
            std::env::temp_dir().join(format!("regisseur-rooms-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        sample(&dir, "", &format!("{SYSTEM}{rooms}"))
    }

    const GOOD: &str = r#"
[[mime.rooms]]
for = ["worker"]
members = [
  { who = "agent", post = ["question", "progress", "reply"], wake = ["answer", "note"] },
  { who = "human", post = ["answer", "note", "ask"] },
  { who = "proposer", read = true, wake = ["question"] },
  { who = "lead", read = true },
]

[[mime.rooms]]
for = ["lead"]
members = [{ who = "agent", post = ["question"] }, { who = "human", post = ["answer"] }]
"#;

    #[test]
    fn good_templates_load_and_are_shown_as_loaded() {
        let inst = load("good", GOOD).unwrap();
        assert_eq!(inst.room_templates().len(), 2);
        assert_eq!(inst.room_template("lead").unwrap().roles, ["lead"]);
        let v = inst.describe("https://github.com/o/i", None, "now");
        assert_eq!(v["rooms"][0]["for"], json!(["worker"]));
        assert_eq!(v["rooms"][0]["members"][2]["who"], "proposer");
        assert_eq!(v["rooms"][0]["members"][2]["wake"], json!(["question"]));
    }

    #[test]
    fn follower_is_a_template_word_once_and_with_known_types() {
        let t = |m: &str| format!("\n[[mime.rooms]]\nfor = [\"worker\"]\nmembers = [{m}]\n");
        let inst = load(
            "follower",
            &t(r#"{ who = "follower", read = true, wake = ["question"] }"#),
        )
        .unwrap();
        assert!(crate::rooms::has_follower(&inst));
        assert!(!crate::rooms::has_follower(&load("good-nf", GOOD).unwrap()));
        refused(
            "follower-twice",
            &t(r#"{ who = "follower", read = true }, { who = "follower", read = true }"#),
            "follower is a member twice",
        );
        refused(
            "follower-type",
            &t(r#"{ who = "follower", post = ["nonesuch"] }"#),
            "follower's post has nonesuch",
        );
    }

    #[test]
    fn check_warns_of_followers_where_the_template_has_no_follower_member() {
        let f = vec!["lead-1".to_string()];
        let none = load("fw-none", GOOD).unwrap();
        let w = crate::rooms::follower_warning(&none, "worker", "w-1", &f).unwrap();
        assert!(
            w.contains("w-1 has followers (lead-1)") && w.contains("no effect"),
            "{w}"
        );
        assert!(crate::rooms::follower_warning(&none, "worker", "w-1", &[]).is_none());
        let some = load(
            "fw-some",
            &GOOD.replace("who = \"lead\"", "who = \"follower\""),
        )
        .unwrap();
        assert!(crate::rooms::follower_warning(&some, "worker", "w-1", &f).is_none());
    }

    #[test]
    fn an_instance_without_templates_has_none() {
        let inst = load("none", "").unwrap();
        assert!(inst.room_templates().is_empty());
        let v = inst.describe("https://github.com/o/i", None, "now");
        assert_eq!(v["rooms"], json!([]));
    }

    fn refused(name: &str, rooms: &str, why: &str) {
        let e = load(name, rooms).unwrap_err();
        assert!(e.contains(why), "{e}");
    }

    #[test]
    fn each_bad_template_is_refused_with_its_reason() {
        let t = |m: &str| format!("\n[[mime.rooms]]\nfor = [\"worker\"]\nmembers = [{m}]\n");
        refused(
            "type",
            &t(r#"{ who = "agent", post = ["nonesuch"] }"#),
            "agent's post has nonesuch, which is neither a platform type nor defined",
        );
        refused(
            "wake",
            &t(r#"{ who = "agent", post = ["question"], wake = ["nonesuch"] }"#),
            "agent's wake has nonesuch",
        );
        refused(
            "who",
            &t(r#"{ who = "nobody", read = true }"#),
            "who = nobody is neither a role nor one of agent, human, proposer, follower",
        );
        refused(
            "system",
            &t(r#"{ who = "system", read = true }"#),
            "system can't be a member",
        );
        refused(
            "twice",
            &t(r#"{ who = "human", read = true }, { who = "human", read = true }"#),
            "human is a member twice",
        );
        refused(
            "role",
            "\n[[mime.rooms]]\nfor = [\"ghost\"]\nmembers = []\n",
            "`for` names ghost, which is not a role",
        );
        refused(
            "two",
            "\n[[mime.rooms]]\nfor = [\"worker\"]\nmembers = []\n[[mime.rooms]]\nfor = [\"worker\", \"lead\"]\nmembers = []\n",
            "role worker is in the `for` of room templates 1 and 2",
        );
    }
}
