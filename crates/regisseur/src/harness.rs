//! Harness adapters: what the runner needs to know about an agent program,
//! one file each in `harnesses/` (docs/architecture.md#harnesses-plug-and-play).
//! They're facts about the program, not about a team, so they're built in.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

const ADAPTERS: &[(&str, &str)] = &[(
    "claude-code",
    include_str!("../../../harnesses/claude-code.toml"),
)];

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    pub user: String,
    pub start: Vec<String>,
    #[serde(rename = "continue")]
    pub continue_: Vec<String>,
    pub session: String,
    pub result: String,
    pub failed: String,
    #[serde(default)]
    pub tokens: Vec<String>,
    /// Where the program's own account of what it used is, kept whole in
    /// the event record.
    #[serde(default)]
    pub usage: Option<String>,
    #[serde(default)]
    pub credentials: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// What a turn's output says.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub session: Option<String>,
    pub result: String,
    pub failed: bool,
    pub tokens: u64,
    pub usage: Option<Value>,
}

impl Harness {
    pub fn get(name: &str) -> Result<Harness, String> {
        let (_, text) = ADAPTERS
            .iter()
            .find(|(n, _)| *n == name)
            .ok_or_else(|| format!("no harness {name}"))?;
        toml::from_str(text).map_err(|e| format!("harness {name}: {e}"))
    }

    /// The command for a turn: a new session, or `session` continued.
    pub fn argv(&self, prompt: &str, session: Option<&str>) -> Vec<String> {
        let template = if session.is_some() {
            &self.continue_
        } else {
            &self.start
        };
        template
            .iter()
            .map(|a| match a.as_str() {
                "{prompt}" => prompt.to_string(),
                "{session}" => session.unwrap_or_default().to_string(),
                _ => a.clone(),
            })
            .collect()
    }

    /// Reads a turn's output; None if it isn't what the program prints.
    pub fn outcome(&self, output: &[u8]) -> Option<Outcome> {
        let v: Value = serde_json::from_slice(output).ok()?;
        v.as_object()?;
        Some(Outcome {
            session: v
                .pointer(&self.session)
                .and_then(Value::as_str)
                .map(String::from),
            result: v
                .pointer(&self.result)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            failed: v
                .pointer(&self.failed)
                .and_then(Value::as_bool)
                .unwrap_or(false),
            tokens: self
                .tokens
                .iter()
                .filter_map(|p| v.pointer(p).and_then(Value::as_u64))
                .sum(),
            usage: self.usage.as_ref().and_then(|p| v.pointer(p)).cloned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code() {
        let h = Harness::get("claude-code").unwrap();
        assert_eq!(h.user, "agent");
        assert_eq!(h.credentials, ["claude"]);
        let a = h.argv("do it", None);
        assert_eq!(a.last().unwrap(), "do it");
        assert!(!a.contains(&"--resume".to_string()));
        let a = h.argv("more", Some("s-1"));
        let i = a.iter().position(|x| x == "--resume").unwrap();
        assert_eq!(a[i + 1], "s-1");
        assert_eq!(a.last().unwrap(), "more");

        let out = br#"{"type":"result","is_error":false,"result":"Done.","session_id":"s-1",
            "usage":{"input_tokens":10,"output_tokens":5,"cache_creation_input_tokens":100,"cache_read_input_tokens":9999}}"#;
        assert_eq!(
            h.outcome(out).unwrap(),
            Outcome {
                session: Some("s-1".into()),
                result: "Done.".into(),
                failed: false,
                tokens: 115,
                usage: Some(serde_json::json!({"input_tokens":10,"output_tokens":5,
                    "cache_creation_input_tokens":100,"cache_read_input_tokens":9999})),
            }
        );
        assert!(h.outcome(b"not json").is_none());
        assert!(Harness::get("other").is_err());
    }
}
