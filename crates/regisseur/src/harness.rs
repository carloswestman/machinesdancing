//! Harness adapters: what the runner needs to know about an agent program,
//! one file each in `harnesses/` (docs/architecture.md#harnesses-plug-and-play).
//! They're facts about the program, not about a team, so they're built in.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

const ADAPTERS: &[(&str, &str)] = &[
    (
        "claude-code",
        include_str!("../../../harnesses/claude-code.toml"),
    ),
    ("opencode", include_str!("../../../harnesses/opencode.toml")),
];

/// The suffix of a model endpoint's reserved name in barre.
pub const ENDPOINT_SUFFIX: &str = ".endpoint.internal";

/// What the VM runs to write a configuration file, with the content on
/// standard input: `write PATH MODE`. The file is made private first.
pub const WRITE_FILE: &str =
    "umask 077; mkdir -p \"$(dirname \"$1\")\" && cat > \"$1\" && chmod \"$2\" \"$1\"";

/// How a turn's output is laid out.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Output {
    /// One JSON object.
    #[default]
    Json,
    /// JSON lines, one event each.
    Lines,
}

/// A file written in the VM at spawn, as the harness's user: the program's
/// configuration. `{model}` and `{endpoint}` in the content are replaced.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessFile {
    pub path: String,
    /// Octal, like "0600".
    #[serde(default = "default_mode")]
    pub mode: String,
    pub content: String,
}

fn default_mode() -> String {
    "0600".into()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    pub user: String,
    pub start: Vec<String>,
    #[serde(rename = "continue")]
    pub continue_: Vec<String>,
    #[serde(default)]
    pub output: Output,
    pub session: String,
    pub result: String,
    /// Where a failure is, as a boolean; with lines, `error_on` says it.
    #[serde(default)]
    pub failed: Option<String>,
    /// With lines: `[pointer, value]`. Only an event whose pointer is the
    /// value carries the result (the last one wins), the tokens (summed over
    /// all of them) or an error. The session is the first line's that has it.
    #[serde(default)]
    pub result_on: Option<[String; 2]>,
    #[serde(default)]
    pub tokens_on: Option<[String; 2]>,
    #[serde(default)]
    pub error_on: Option<[String; 2]>,
    /// With lines: where an error event's message is; it becomes the
    /// result, which is what a failed turn is reported with.
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub tokens: Vec<String>,
    /// Where the program's own account of what it used is, kept whole in
    /// the event record.
    #[serde(default)]
    pub usage: Option<String>,
    /// Where each kind of token is, when the program says: the event's
    /// `tokens_in`, `tokens_out`, `tokens_cache_write` and `tokens_cache_read`.
    #[serde(default)]
    pub tokens_in: Option<String>,
    #[serde(default)]
    pub tokens_out: Option<String>,
    #[serde(default)]
    pub tokens_cache_write: Option<String>,
    #[serde(default)]
    pub tokens_cache_read: Option<String>,
    /// Where the program reads skills from, in the VM; none if it has no
    /// such directory.
    #[serde(default)]
    pub skills: Option<String>,
    #[serde(default)]
    pub credentials: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Written at spawn, in the VM.
    #[serde(default)]
    pub files: Vec<HarnessFile>,
}

/// What a turn's output says.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub session: Option<String>,
    pub result: String,
    pub failed: bool,
    pub tokens: u64,
    pub usage: Option<Value>,
    /// Each as the harness gives it; None if it doesn't.
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
    pub tokens_cache_write: Option<u64>,
    pub tokens_cache_read: Option<u64>,
}

impl Harness {
    pub fn get(name: &str) -> Result<Harness, String> {
        let (_, text) = ADAPTERS
            .iter()
            .find(|(n, _)| *n == name)
            .ok_or_else(|| format!("no harness {name}"))?;
        toml::from_str(text).map_err(|e| format!("harness {name}: {e}"))
    }

    /// Whether the adapter takes the role's `model`.
    pub fn takes_model(&self) -> bool {
        let has = |t: &str| t.contains("{model}");
        self.start.iter().any(|a| has(a))
            || self.continue_.iter().any(|a| has(a))
            || self.files.iter().any(|f| has(&f.content) || has(&f.path))
    }

    /// Whether the adapter's files name the role's model endpoint.
    pub fn takes_endpoint(&self) -> bool {
        self.files
            .iter()
            .any(|f| f.content.contains("{endpoint}") || f.path.contains("{endpoint}"))
    }

    /// The command for a turn: a new session, or `session` continued.
    pub fn argv(&self, prompt: &str, session: Option<&str>, model: Option<&str>) -> Vec<String> {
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
                _ => a.replace("{model}", model.unwrap_or_default()),
            })
            .collect()
    }

    /// The files to write at spawn: path, mode, content.
    pub fn files_for(
        &self,
        model: Option<&str>,
        endpoint: Option<&str>,
    ) -> Result<Vec<(String, u32, String)>, String> {
        self.files
            .iter()
            .map(|f| {
                let mode = u32::from_str_radix(f.mode.trim_start_matches("0o"), 8)
                    .map_err(|_| format!("file {}: mode {} isn't octal", f.path, f.mode))?;
                let sub = |t: &str| {
                    t.replace("{model}", model.unwrap_or_default())
                        .replace("{endpoint}", endpoint.unwrap_or_default())
                };
                Ok((sub(&f.path), mode, sub(&f.content)))
            })
            .collect()
    }

    /// Reads a turn's output; None if it isn't what the program prints.
    pub fn outcome(&self, output: &[u8]) -> Option<Outcome> {
        match self.output {
            Output::Json => {
                let v: Value = serde_json::from_slice(output).ok()?;
                v.as_object()?;
                Some(self.one(&v))
            }
            Output::Lines => self.lines(output),
        }
    }

    fn one(&self, v: &Value) -> Outcome {
        let at = |p: &Option<String>| {
            p.as_ref()
                .and_then(|p| v.pointer(p))
                .and_then(Value::as_u64)
        };
        Outcome {
            session: v
                .pointer(&self.session)
                .and_then(Value::as_str)
                .map(String::from),
            result: v
                .pointer(&self.result)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            failed: self
                .failed
                .as_ref()
                .and_then(|p| v.pointer(p))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            tokens: self
                .tokens
                .iter()
                .filter_map(|p| v.pointer(p).and_then(Value::as_u64))
                .sum(),
            usage: self.usage.as_ref().and_then(|p| v.pointer(p)).cloned(),
            tokens_in: at(&self.tokens_in),
            tokens_out: at(&self.tokens_out),
            tokens_cache_write: at(&self.tokens_cache_write),
            tokens_cache_read: at(&self.tokens_cache_read),
        }
    }

    /// JSON lines: lines that aren't JSON objects are skipped; if none is, it
    /// isn't what the program prints.
    fn lines(&self, output: &[u8]) -> Option<Outcome> {
        let is = |v: &Value, on: &Option<[String; 2]>| {
            on.as_ref()
                .is_some_and(|[p, want]| v.pointer(p).and_then(Value::as_str) == Some(want))
        };
        let events: Vec<Value> = output
            .split(|b| *b == b'\n')
            .filter_map(|l| serde_json::from_slice::<Value>(l).ok())
            .filter(Value::is_object)
            .collect();
        if events.is_empty() {
            return None;
        }
        let mut out = Outcome {
            session: events
                .iter()
                .find_map(|v| v.pointer(&self.session).and_then(Value::as_str))
                .map(String::from),
            ..Outcome::default()
        };
        let sum = |acc: &mut Option<u64>, n: Option<u64>| {
            if let Some(n) = n {
                *acc = Some(acc.unwrap_or(0) + n);
            }
        };
        for v in &events {
            if is(v, &self.result_on)
                && let Some(t) = v.pointer(&self.result).and_then(Value::as_str)
            {
                out.result = t.to_string();
            }
            if is(v, &self.error_on) {
                out.failed = true;
                let m = self
                    .error_message
                    .as_ref()
                    .and_then(|p| v.pointer(p))
                    .and_then(Value::as_str);
                out.result = m.unwrap_or("the program reported an error").to_string();
            }
            if is(v, &self.tokens_on) {
                let e = self.one(v);
                out.tokens += e.tokens;
                sum(&mut out.tokens_in, e.tokens_in);
                sum(&mut out.tokens_out, e.tokens_out);
                sum(&mut out.tokens_cache_write, e.tokens_cache_write);
                sum(&mut out.tokens_cache_read, e.tokens_cache_read);
            }
        }
        Some(out)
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
        let a = h.argv("do it", None, None);
        assert_eq!(a.last().unwrap(), "do it");
        assert!(!a.contains(&"--resume".to_string()));
        let a = h.argv("more", Some("s-1"), None);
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
                tokens_in: Some(10),
                tokens_out: Some(5),
                tokens_cache_write: Some(100),
                tokens_cache_read: Some(9999),
            }
        );
        // A harness that gives no cache figure leaves it out.
        let o = h
            .outcome(br#"{"result":"x","usage":{"input_tokens":1,"output_tokens":2}}"#)
            .unwrap();
        assert_eq!((o.tokens_in, o.tokens_out), (Some(1), Some(2)));
        assert_eq!((o.tokens_cache_write, o.tokens_cache_read), (None, None));
        assert!(h.outcome(b"not json").is_none());
        assert!(Harness::get("other").is_err());
    }

    #[test]
    fn claude_code_takes_no_model_and_writes_no_files() {
        let h = Harness::get("claude-code").unwrap();
        assert!(!h.takes_model() && !h.takes_endpoint());
        assert!(h.files.is_empty());
        assert_eq!(h.output, Output::Json);
    }

    /// What `opencode run --format json` printed (1.19.6), trimmed.
    const OPENCODE: &str = r#"{"type":"step_start","sessionID":"ses_1","part":{"type":"step-start"}}
not json, skipped
{"type":"text","sessionID":"ses_1","part":{"type":"text","text":"first"}}
{"type":"step_finish","sessionID":"ses_1","part":{"type":"step-finish","tokens":{"total":9,"input":5,"output":2,"reasoning":0,"cache":{"write":1,"read":7}}}}
{"type":"text","sessionID":"ses_1","part":{"type":"text","text":"Done."}}
{"type":"step_finish","sessionID":"ses_1","part":{"type":"step-finish","tokens":{"total":9,"input":6,"output":3,"reasoning":0,"cache":{"write":0,"read":8}}}}
"#;

    #[test]
    fn opencode() {
        let h = Harness::get("opencode").unwrap();
        assert!(h.takes_model() && h.takes_endpoint());
        assert!(h.credentials.is_empty());
        let a = h.argv("do it", None, Some("m-1"));
        assert_eq!(
            a,
            [
                "opencode",
                "run",
                "--format",
                "json",
                "-m",
                "local/m-1",
                "do it"
            ]
        );
        let a = h.argv("more", Some("ses_1"), Some("m-1"));
        assert_eq!(
            a,
            [
                "opencode",
                "run",
                "--format",
                "json",
                "-m",
                "local/m-1",
                "-s",
                "ses_1",
                "more"
            ]
        );
        // A prompt that looks like a placeholder is left alone.
        assert_eq!(
            h.argv("{model}", None, Some("x")).last().unwrap(),
            "{model}"
        );

        let o = h.outcome(OPENCODE.as_bytes()).unwrap();
        assert_eq!(o.session.as_deref(), Some("ses_1"));
        assert_eq!(o.result, "Done.");
        assert!(!o.failed);
        assert_eq!(o.tokens, 5 + 2 + 1 + 6 + 3);
        assert_eq!((o.tokens_in, o.tokens_out), (Some(11), Some(5)));
        assert_eq!(
            (o.tokens_cache_write, o.tokens_cache_read),
            (Some(1), Some(15))
        );

        let e = br#"{"type":"error","sessionID":"ses_2","error":{"name":"APIError","data":{"message":"Cannot connect to API"}}}"#;
        let o = h.outcome(e).unwrap();
        assert!(o.failed);
        assert_eq!(o.result, "Cannot connect to API");
        assert_eq!(o.session.as_deref(), Some("ses_2"));
        assert!(h.outcome(b"").is_none());
        assert!(h.outcome(b"plain text\n").is_none());
    }

    #[test]
    fn opencode_config_names_the_endpoint_and_the_model() {
        let h = Harness::get("opencode").unwrap();
        let files = h
            .files_for(Some("qwen4-35b-a3b"), Some("local-llm.endpoint.internal"))
            .unwrap();
        assert_eq!(files.len(), 1);
        let (path, mode, content) = &files[0];
        assert_eq!(path, "/home/agent/.config/opencode/opencode.json");
        assert_eq!(*mode, 0o600);
        let v: Value = serde_json::from_str(content).unwrap();
        let p = &v["provider"]["local"];
        assert_eq!(
            p["options"]["baseURL"],
            "https://local-llm.endpoint.internal/v1"
        );
        assert!(p["models"]["qwen4-35b-a3b"].is_object());
        assert_eq!(v["model"], "local/qwen4-35b-a3b");
        assert!(v["agent"]["build"]["steps"].as_u64().unwrap() > 0);
        // A placeholder key: barre sets the real one.
        assert!(
            p["options"]["apiKey"]
                .as_str()
                .unwrap()
                .contains("placeholder")
        );
        assert!(!content.contains("{model}") && !content.contains("{endpoint}"));
    }
}
