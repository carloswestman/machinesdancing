//! Tickets: one Markdown file each in the work repo, `tickets/<id>.md`, with
//! YAML front matter (docs/design/regisseur.md#tickets).
//!
//! regisseur reads the whole front matter, but changes it line by line: it
//! rewrites only the fields it owns, so what the human wrote, comments
//! included, stays as it was.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use jsonschema::Validator;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Draft,
    Queued,
    InFlight,
    Review,
    Done,
    Blocked,
    Cancelled,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Draft => "draft",
            State::Queued => "queued",
            State::InFlight => "in-flight",
            State::Review => "review",
            State::Done => "done",
            State::Blocked => "blocked",
            State::Cancelled => "cancelled",
        }
    }

    /// Done or cancelled: nothing more happens to it.
    pub fn finished(self) -> bool {
        matches!(self, State::Done | State::Cancelled)
    }
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The schema (types/ticket.json): the front matter, and in `$defs` what
/// its author writes.
const SCHEMA: &str = include_str!("../types/ticket.json");

fn schema() -> Value {
    serde_json::from_str(SCHEMA).expect("types/ticket.json is JSON")
}

/// The validator for the front matter.
fn front_validator() -> &'static Validator {
    static V: OnceLock<Validator> = OnceLock::new();
    V.get_or_init(|| jsonschema::validator_for(&schema()).expect("types/ticket.json is a schema"))
}

/// The validator for `$defs/authored`.
fn authored_validator() -> &'static Validator {
    static V: OnceLock<Validator> = OnceLock::new();
    V.get_or_init(|| {
        let s = json!({"$ref": "#/$defs/authored", "$defs": schema()["$defs"]});
        jsonschema::validator_for(&s).expect("$defs/authored is a schema")
    })
}

/// What the schema refuses in `v`, for the human: each error as the field
/// it's about and what's wrong, `; ` apart. `what` names the whole, for
/// an error that isn't about one field.
fn refusals(validator: &Validator, v: &Value, what: &str) -> Option<String> {
    let mut errors: Vec<String> = validator
        .iter_errors(v)
        .map(|e| {
            let path = e.instance_path().to_string();
            let path = path.trim_start_matches('/').replace('/', ".");
            if path.is_empty() {
                format!("{what}: {e}")
            } else {
                format!("{path}: {e}")
            }
        })
        .collect();
    errors.sort();
    errors.dedup();
    (!errors.is_empty()).then(|| errors.join("; "))
}

/// Checks a `write` request's authored fields (`id`, `title`, `text`,
/// `repo?`, `role?`, and nothing else) against `$defs/authored`.
pub fn check_authored(fields: &Value) -> Result<(), String> {
    match refusals(authored_validator(), fields, "the ticket") {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[derive(Deserialize)]
struct Front {
    title: String,
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    followers: Vec<String>,
    state: State,
    #[serde(default)]
    agents: BTreeMap<String, AgentRef>,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    pull_request: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct AgentRef {
    vm: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ticket {
    pub id: String,
    pub title: String,
    pub repo: Option<String>,
    pub role: Option<String>,
    /// Who proposed it, `<role>:<vm>`, if an agent did.
    pub origin: Option<String>,
    /// The lead tickets that follow it, set on the human's `follow`.
    pub followers: Vec<String>,
    pub state: State,
    /// The agents on it, by role: their VMs.
    pub agents: BTreeMap<String, String>,
    pub pull_request: Option<String>,
    pub reason: Option<String>,
    /// The ticket's text, after the front matter.
    pub text: String,
}

impl Ticket {
    pub fn branch(&self) -> String {
        format!("ticket/{}", self.id)
    }
}

/// The front matter's lines and the text after it.
fn split(raw: &str) -> Result<(Vec<&str>, &str), String> {
    let rest = raw
        .strip_prefix("---\n")
        .or_else(|| raw.strip_prefix("---\r\n"))
        .ok_or("doesn't start with front matter (a line `---`)")?;
    let mut lines = Vec::new();
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        let l = line.trim_end_matches(['\n', '\r']);
        if l == "---" {
            return Ok((lines, &rest[at..]));
        }
        lines.push(l);
    }
    Err("its front matter doesn't end (no second `---` line)".into())
}

/// A file's front matter, as fields, and the text after it: no schema applied.
pub fn front(raw: &str) -> Result<(Value, &str), String> {
    let (lines, text) = split(raw)?;
    let fields: BTreeMap<String, Value> =
        serde_saphyr::from_str(&lines.join("\n")).map_err(|e| format!("its front matter: {e}"))?;
    Ok((Value::Object(fields.into_iter().collect()), text))
}

/// The schedule that made a ticket, from its `origin` (`schedule:<name>`).
pub fn schedule_of(origin: &str) -> Option<&str> {
    origin.strip_prefix("schedule:")
}

/// The role and VM of whoever proposed a ticket, from its `origin`
/// (`<role>:<vm>`): none for a schedule's origin, which has no one to tell.
pub fn proposer(origin: &str) -> Option<(&str, &str)> {
    if schedule_of(origin).is_some() {
        return None;
    }
    origin.split_once(':')
}

/// Whether `id` can be a ticket's: the file's name.
pub fn check_id(id: &str) -> Result<(), String> {
    if crate::is_name(id) {
        Ok(())
    } else {
        Err(format!(
            "{id}: a ticket's id must be lowercase letters, digits and dashes"
        ))
    }
}

/// Parses `tickets/<id>.md`; the error says what's wrong, for the human.
pub fn parse(id: &str, raw: &str) -> Result<Ticket, String> {
    check_id(id)?;
    let (lines, text) = split(raw)?;
    let yaml = lines.join("\n");
    let fields: BTreeMap<String, Value> =
        serde_saphyr::from_str(&yaml).map_err(|e| format!("its front matter: {e}"))?;
    let fields = Value::Object(fields.into_iter().collect());
    if let Some(e) = refusals(front_validator(), &fields, "its front matter") {
        return Err(e);
    }
    let front: Front =
        serde_json::from_value(fields).map_err(|e| format!("its front matter: {e}"))?;
    // The schema can't say how much is blank.
    if front.title.trim().is_empty() {
        return Err("title: it is empty".into());
    }
    let branch = format!("ticket/{id}");
    if let Some(b) = &front.branch
        && *b != branch
    {
        return Err(format!("its branch is always {branch}, not {b}"));
    }
    Ok(Ticket {
        id: id.to_string(),
        title: front.title,
        repo: front.repo,
        role: front.role,
        origin: front.origin,
        followers: front.followers,
        state: front.state,
        agents: front.agents.into_iter().map(|(r, a)| (r, a.vm)).collect(),
        pull_request: front.pull_request,
        reason: front.reason,
        text: text.trim().to_string(),
    })
}

/// A string as YAML: JSON's quoting is YAML's double-quoted style.
pub fn yaml_str(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

/// The followers, as one line of YAML: `["lead-1", "lead-2"]`.
pub fn yaml_list(items: &[String]) -> String {
    serde_json::to_string(items).unwrap()
}

/// The agents, as one line of YAML: `{worker: {vm: "cfb213e9"}}`.
pub fn yaml_agents(agents: &BTreeMap<String, String>) -> String {
    let inner: Vec<String> = agents
        .iter()
        .map(|(role, vm)| format!("{role}: {{vm: {}}}", yaml_str(vm)))
        .collect();
    format!("{{{}}}", inner.join(", "))
}

/// Sets (Some) or removes (None) top-level fields in the front matter,
/// leaving every other line as it was. A value is YAML, on one line.
pub fn edit(raw: &str, changes: &[(&str, Option<String>)]) -> Result<String, String> {
    let (lines, text) = split(raw)?;
    let mut lines: Vec<String> = lines.into_iter().map(String::from).collect();
    for (key, value) in changes {
        let prefix = format!("{key}:");
        let found = lines.iter().position(|l| l.starts_with(&prefix));
        let at = match found {
            Some(i) => {
                // The field's own line, and any lines that continue it:
                // indented ones, or a block list's items.
                let mut end = i + 1;
                while end < lines.len()
                    && (lines[end].starts_with([' ', '\t']) || lines[end].starts_with("- "))
                {
                    end += 1;
                }
                lines.drain(i..end);
                i
            }
            None => lines.len(),
        };
        if let Some(v) = value {
            lines.insert(at, format!("{key}: {v}"));
        }
    }
    Ok(format!("---\n{}\n---\n{text}", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = "---\n\
        title: \"README: mention mime\"   # the human's comment\n\
        repo: OWNER/REPO\n\
        state: queued\n\
        ---\n\
        \n\
        Add it.\n";

    #[test]
    fn parses_and_edits_only_its_fields() {
        let t = parse("readme-mime", RAW).unwrap();
        assert_eq!(t.title, "README: mention mime");
        assert_eq!(t.repo.as_deref(), Some("OWNER/REPO"));
        assert_eq!(t.state, State::Queued);
        assert_eq!(t.text, "Add it.");
        assert_eq!(t.branch(), "ticket/readme-mime");

        let agents = [("worker".to_string(), "cfb213e9".to_string())].into();
        let raw = edit(
            RAW,
            &[
                ("state", Some("in-flight".into())),
                ("agents", Some(yaml_agents(&agents))),
                ("branch", Some(yaml_str("ticket/readme-mime"))),
                ("reason", None),
            ],
        )
        .unwrap();
        assert!(raw.contains("# the human's comment"), "{raw}");
        assert!(raw.contains("state: in-flight\n"), "{raw}");
        assert!(raw.ends_with("---\n\nAdd it.\n"), "{raw}");
        let t = parse("readme-mime", &raw).unwrap();
        assert_eq!(t.state, State::InFlight);
        assert_eq!(t.agents, agents);

        // A value with quotes and a newline survives the round trip.
        let reason = "budget: \"turns\"\nran out";
        let raw = edit(
            &raw,
            &[
                ("state", Some("blocked".into())),
                ("reason", Some(yaml_str(reason))),
            ],
        )
        .unwrap();
        let t = parse("readme-mime", &raw).unwrap();
        assert_eq!(
            (t.state, t.reason.as_deref()),
            (State::Blocked, Some(reason))
        );
        // Removing it removes its line.
        let raw = edit(&raw, &[("reason", None)]).unwrap();
        assert!(!raw.contains("reason"), "{raw}");
    }

    #[test]
    fn replaces_a_block_value_whole() {
        let raw =
            "---\ntitle: x\nstate: queued\nagents:\n  worker:\n    vm: \"aaaa0000\"\n---\nText\n";
        let t = parse("x", raw).unwrap();
        assert_eq!(t.agents["worker"], "aaaa0000");
        let agents = [("worker".to_string(), "bbbb1111".to_string())].into();
        let raw = edit(raw, &[("agents", Some(yaml_agents(&agents)))]).unwrap();
        assert_eq!(parse("x", &raw).unwrap().agents, agents);
        assert!(!raw.contains("aaaa0000"), "{raw}");
    }

    #[test]
    fn refuses_what_it_cant_take_with_why() {
        let bad = |raw: &str| parse("t", raw).unwrap_err();
        assert!(bad("no front matter").contains("front matter"));
        assert!(bad("---\ntitle: x\n").contains("doesn't end"));
        // The schema's path and message.
        let e = bad("---\ntitle: x\nstate: started\n---\n");
        assert!(e.starts_with("state: ") && e.contains("started"), "{e}");
        let e = bad("---\ntitle: x\nstate: queued\nlabels: [a]\n---\n");
        assert!(e.contains("labels"), "{e}");
        for reserved in ["after", "workflow", "stage", "parent", "priority"] {
            let e = bad(&format!(
                "---\ntitle: x\nstate: queued\n{reserved}: y\n---\n"
            ));
            assert!(e.contains(reserved), "{e}");
        }
        let e = bad("---\ntitle: x\nstate: queued\nrepo: nope\n---\n");
        assert!(e.starts_with("repo: ") && e.contains("nope"), "{e}");
        let e = bad("---\ntitle: x\nstate: queued\nrole: Bad_Role\n---\n");
        assert!(e.starts_with("role: "), "{e}");
        let e = bad("---\ntitle: \"\"\nstate: queued\n---\n");
        assert!(e.starts_with("title: "), "{e}");
        assert!(bad("---\ntitle: \"  \"\nstate: queued\n---\n").contains("title"));
        let e = bad("---\nstate: queued\n---\n");
        assert!(e.contains("title"), "{e}");
        let e = bad("---\ntitle: x\nstate: queued\nagents:\n  worker: {vm: a, x: 1}\n---\n");
        assert!(e.starts_with("agents.worker: "), "{e}");
        assert!(bad("---\ntitle: x\nstate: queued\nbranch: main\n---\n").contains("always"));
        assert!(parse("Bad_Id", "---\ntitle: x\nstate: queued\n---\n").is_err());
    }

    /// Front matter as the design shows it, and as regisseur writes it.
    #[test]
    fn the_schema_takes_real_front_matter() {
        let samples = [
            ("readme-mime", RAW),
            ("minimal", "---\ntitle: x\nstate: draft\n---\n"),
            (
                "in-flight",
                "---\ntitle: \"A: b\"\nrepo: OWNER/REPO\nrole: worker\nstate: in-flight\n\
                 agents: {worker: {vm: \"cfb213e9\"}}\nbranch: \"ticket/in-flight\"\n---\n\nText\n",
            ),
            (
                "in-review",
                "---\ntitle: x\nstate: review\nagents:\n  worker:\n    vm: cfb213e9\n\
                 branch: ticket/in-review\npull_request: \"https://github.com/OWNER/REPO/pull/3\"\n---\n",
            ),
            (
                "stuck",
                "---\ntitle: x\nstate: blocked\nreason: \"budget: ran out\"\n---\n",
            ),
            (
                "gone",
                "---\ntitle: x\nstate: cancelled\nreason: \"stopped by the human\"\n---\n",
            ),
            ("finished", "---\ntitle: x\nstate: done\n---\n"),
            ("waiting", "---\ntitle: x\nstate: queued\n---\n"),
        ];
        for (id, raw) in samples {
            parse(id, raw).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }

    #[test]
    fn followers_are_a_short_list_of_lead_ticket_ids() {
        let t = parse(
            "t",
            "---\ntitle: x\nstate: queued\nfollowers: [lead-1, lead-2]\n---\n",
        )
        .unwrap();
        assert_eq!(t.followers, ["lead-1", "lead-2"]);
        assert!(
            parse("t", "---\ntitle: x\nstate: queued\n---\n")
                .unwrap()
                .followers
                .is_empty()
        );
        let raw = edit(
            "---\ntitle: x\nstate: queued\n---\nText\n",
            &[("followers", Some(yaml_list(&["a".into(), "b".into()])))],
        )
        .unwrap();
        assert_eq!(parse("t", &raw).unwrap().followers, ["a", "b"]);
        for bad in [
            "followers: [a, b, c, d]",
            "followers: [a, a]",
            "followers: [Bad_Id]",
            "followers: a",
        ] {
            let e = parse("t", &format!("---\ntitle: x\nstate: queued\n{bad}\n---\n")).unwrap_err();
            assert!(e.contains("followers"), "{bad}: {e}");
        }
    }

    #[test]
    fn checks_what_an_author_writes() {
        let ok = json!({"id": "a-1", "title": "x", "text": "", "repo": "O/R", "role": "worker"});
        check_authored(&ok).unwrap();
        for (field, value) in [
            ("id", json!("Bad_Id")),
            ("id", json!("-x")),
            ("title", json!("")),
            ("repo", json!("nope")),
            ("role", json!("Worker")),
            ("text", json!(3)),
            ("state", json!("draft")),
            ("origin", json!("planner")),
            ("followers", json!(["lead-1"])),
        ] {
            let mut v = ok.clone();
            v[field] = value;
            let e = check_authored(&v).unwrap_err();
            assert!(e.contains(field), "{field}: {e}");
        }
        let e = check_authored(&json!({"id": "a"})).unwrap_err();
        assert!(e.contains("title") && e.contains("text"), "{e}");
    }
}
