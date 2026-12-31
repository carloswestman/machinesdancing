//! An attached VM's configuration, checked and with its schemas compiled,
//! and the rule every message must pass: a channel allows its type from its
//! sender's kind to its recipient's, and its body matches the type's schema.

use std::collections::BTreeMap;

use jsonschema::Validator;
use serde_json::{Value, json};

use crate::proto::Config;

pub const HUMAN: &str = "human";
pub const SYSTEM: &str = "system";

/// A role or message type name: lowercase letters, digits and `-`, starting
/// with a letter, at most 64.
pub fn is_name(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A host's name, as regisseur's configuration gives it.
pub fn is_host(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// A jete VM id: lowercase hex, as jete makes them.
pub fn is_vm_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// A message id's shape: a ULID.
pub fn is_message_id(s: &str) -> bool {
    s.len() == 26
        && s.bytes()
            .all(|c| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&c))
}

pub struct Compiled {
    pub config: Config,
    validators: BTreeMap<String, Validator>,
}

impl Compiled {
    pub fn new(config: Config) -> Result<Compiled, String> {
        let role = &config.role;
        if !is_name(role) || role == HUMAN || role == SYSTEM {
            return Err(format!(
                "bad role {role:?}: lowercase letters, digits and -, not human or system"
            ));
        }
        let mut validators = BTreeMap::new();
        for (name, schema) in &config.types {
            if !is_name(name) {
                return Err(format!(
                    "bad type name {name:?}: lowercase letters, digits and -"
                ));
            }
            let v = jsonschema::validator_for(schema)
                .map_err(|e| format!("type {name}: bad schema: {e}"))?;
            validators.insert(name.clone(), v);
        }
        for c in &config.channels {
            for end in [&c.from, &c.to] {
                if !is_name(end) {
                    return Err(format!("bad channel end {end:?}: a role, human or system"));
                }
            }
            if c.from != *role && c.to != *role {
                return Err(format!(
                    "channel from {} to {} doesn't concern role {role}",
                    c.from, c.to
                ));
            }
            for t in &c.types {
                if !validators.contains_key(t) {
                    return Err(format!("channel from {} to {}: no type {t}", c.from, c.to));
                }
            }
        }
        Ok(Compiled { config, validators })
    }

    pub fn role(&self) -> &str {
        &self.config.role
    }

    /// Whether a channel lets `type_` go from kind `from` to kind `to`.
    pub fn allows(&self, from: &str, to: &str, type_: &str) -> bool {
        self.config
            .channels
            .iter()
            .any(|c| c.from == from && c.to == to && c.types.iter().any(|t| t == type_))
    }

    /// Checks a body against its type's schema. The error says where in the
    /// body, and what's wrong, for each problem (up to a few).
    pub fn check_body(&self, type_: &str, body: &Value) -> Result<(), String> {
        let Some(v) = self.validators.get(type_) else {
            return Err(format!("no type {type_}"));
        };
        let errors: Vec<String> = v
            .iter_errors(body)
            .take(5)
            .map(|e| {
                let at = e.instance_path().to_string();
                let at = if at.is_empty() { "/".into() } else { at };
                format!("at {at}: {e}")
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            let schema = self
                .config
                .types
                .get(type_)
                .map_or_else(String::new, |s| s.to_string());
            Err(format!(
                "body doesn't match the schema of {type_}: {}; expected: {schema}",
                errors.join("; ")
            ))
        }
    }

    /// What kind `who` may send, to which kinds, with the schemas: the
    /// answer to `mime types`.
    pub fn sendable(&self, who: &str) -> Value {
        let mut out = Vec::new();
        for c in self.config.channels.iter().filter(|c| c.from == who) {
            for t in &c.types {
                out.push(json!({ "type": t, "to": c.to, "schema": self.config.types[t] }));
            }
        }
        Value::Array(out)
    }

    /// The types kind `who` may receive, and from which kinds.
    pub fn receivable(&self, who: &str) -> Value {
        let mut out = Vec::new();
        for c in self.config.channels.iter().filter(|c| c.to == who) {
            for t in &c.types {
                out.push(json!({ "type": t, "from": c.from }));
            }
        }
        Value::Array(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Channel;

    pub fn worker() -> Config {
        Config {
            role: "worker".into(),
            closed: Default::default(),
            types: BTreeMap::from([
                (
                    "question".into(),
                    json!({"type": "object", "required": ["text"],
                           "properties": {"text": {"type": "string", "minLength": 1}},
                           "additionalProperties": false}),
                ),
                (
                    "answer".into(),
                    json!({"type": "object", "required": ["text"]}),
                ),
            ]),
            channels: vec![
                Channel {
                    from: "worker".into(),
                    to: "human".into(),
                    types: vec!["question".into()],
                },
                Channel {
                    from: "human".into(),
                    to: "worker".into(),
                    types: vec!["answer".into()],
                },
            ],
        }
    }

    #[test]
    fn channels_allow_only_what_they_declare() {
        let c = Compiled::new(worker()).unwrap();
        assert!(c.allows("worker", "human", "question"));
        assert!(c.allows("human", "worker", "answer"));
        assert!(!c.allows("worker", "human", "answer"));
        assert!(!c.allows("human", "worker", "question"));
        assert!(!c.allows("worker", "system", "question"));
        assert_eq!(c.sendable("worker").as_array().unwrap().len(), 1);
        assert_eq!(c.receivable("worker")[0]["from"], "human");
    }

    #[test]
    fn bodies_are_checked_against_their_schema() {
        let c = Compiled::new(worker()).unwrap();
        assert!(
            c.check_body("question", &json!({"text": "Merge them?"}))
                .is_ok()
        );
        let e = c.check_body("question", &json!({"text": ""})).unwrap_err();
        assert!(e.contains("at /text"), "{e}");
        let e = c.check_body("question", &json!({"txt": "x"})).unwrap_err();
        assert!(e.contains("text"), "{e}");
        assert!(c.check_body("nope", &json!({})).is_err());
        // The error ends with the schema, on one line.
        let e = c
            .check_body("question", &json!({"commit": "x"}))
            .unwrap_err();
        let (_, schema) = e.split_once("; expected: ").unwrap();
        assert!(!schema.contains('\n'));
        assert_eq!(
            serde_json::from_str::<Value>(schema).unwrap(),
            c.config.types["question"]
        );
    }

    #[test]
    fn bad_configurations_are_refused() {
        let mut bad = worker();
        bad.role = "human".into();
        assert!(Compiled::new(bad).is_err());
        let mut bad = worker();
        bad.channels[0].types.push("missing".into());
        assert!(Compiled::new(bad).is_err());
        let mut bad = worker();
        bad.channels[0].from = "reviewer".into();
        bad.channels[0].to = "human".into();
        assert!(Compiled::new(bad).is_err());
        let mut bad = worker();
        bad.types.insert("broken".into(), json!({"type": 5}));
        assert!(Compiled::new(bad).is_err());
        let mut bad = worker();
        bad.types.insert("Bad Name".into(), json!({}));
        assert!(Compiled::new(bad).is_err());
    }

    #[test]
    fn names_and_ids() {
        assert!(is_name("ready-for-review"));
        assert!(!is_name("Ready"));
        assert!(!is_name("1x"));
        assert!(!is_name("../x"));
        assert!(is_vm_id("330789ce"));
        assert!(!is_vm_id("330789CE"));
        assert!(!is_vm_id("../x"));
        assert!(!is_vm_id(""));
    }
}

#[cfg(test)]
mod refusal_tests {
    use super::*;

    #[test]
    fn a_body_with_commit_is_refused_with_head_in_the_schema() {
        let mut c = tests_config();
        c.types.insert(
            "ready-for-review".into(),
            json!({"type": "object", "required": ["head"], "additionalProperties": false,
                   "properties": {"head": {"description": "the output of git rev-parse HEAD", "type": "string"}}}),
        );
        let c = Compiled::new(c).unwrap();
        let e = c
            .check_body("ready-for-review", &json!({"commit": "abc"}))
            .unwrap_err();
        let (_, schema) = e.split_once("; expected: ").unwrap();
        assert!(schema.contains("\"head\""), "{e}");
    }

    fn tests_config() -> Config {
        Config {
            role: "worker".into(),
            ..Default::default()
        }
    }
}
