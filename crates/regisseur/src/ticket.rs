//! Tickets: one Markdown file each in the work repo, `tickets/<id>.md`, with
//! YAML front matter (docs/design/regisseur.md#tickets).
//!
//! regisseur reads the whole front matter, but changes it line by line: it
//! rewrites only the fields it owns, so what the human wrote, comments
//! included, stays as it was.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// Fields kept for what comes later, so no ticket uses them for something
/// else now (docs/design/regisseur.md#tickets).
const RESERVED: &[&str] = &["workflow", "stage", "after", "parent", "priority", "origin"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Front {
    title: String,
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    role: Option<String>,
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
#[serde(deny_unknown_fields)]
struct AgentRef {
    vm: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ticket {
    pub id: String,
    pub title: String,
    pub repo: Option<String>,
    pub role: Option<String>,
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

/// Parses `tickets/<id>.md`; the error says what's wrong, for the human.
pub fn parse(id: &str, raw: &str) -> Result<Ticket, String> {
    if !crate::is_name(id) {
        return Err(format!(
            "{id}: a ticket's file name must be lowercase letters, digits and dashes"
        ));
    }
    let (lines, text) = split(raw)?;
    let yaml = lines.join("\n");
    let fields: BTreeMap<String, Value> =
        serde_saphyr::from_str(&yaml).map_err(|e| format!("its front matter: {e}"))?;
    if let Some(k) = fields.keys().find(|k| RESERVED.contains(&k.as_str())) {
        return Err(format!("{k} is reserved for later, and can't be used yet"));
    }
    // serde's message for a bad variant doesn't say which field it was.
    if let Some(s) = fields.get("state")
        && serde_json::from_value::<State>(s.clone()).is_err()
    {
        return Err(format!(
            "state must be draft, queued, in-flight, review, done, blocked or cancelled, not {s}"
        ));
    }
    let front: Front = serde_json::from_value(Value::Object(fields.into_iter().collect()))
        .map_err(|e| format!("its front matter: {e}"))?;
    if front.title.trim().is_empty() {
        return Err("its title is empty".into());
    }
    if let Some(r) = &front.repo
        && !crate::is_repo(r)
    {
        return Err(format!("repo must be OWNER/REPO: {r}"));
    }
    if let Some(r) = &front.role
        && !crate::is_name(r)
    {
        return Err(format!("bad role name: {r}"));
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
        assert!(bad("---\ntitle: x\nstate: started\n---\n").contains("state"));
        assert!(bad("---\ntitle: x\nstate: queued\nlabels: [a]\n---\n").contains("labels"));
        assert!(bad("---\ntitle: x\nstate: queued\nafter: [y]\n---\n").contains("reserved"));
        assert!(bad("---\ntitle: x\nstate: queued\nrepo: nope\n---\n").contains("OWNER/REPO"));
        assert!(bad("---\ntitle: x\nstate: queued\nbranch: main\n---\n").contains("always"));
        assert!(parse("Bad_Id", "---\ntitle: x\nstate: queued\n---\n").is_err());
    }
}
