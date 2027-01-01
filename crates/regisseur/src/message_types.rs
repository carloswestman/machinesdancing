//! The reference of the platform's message types, `docs/design/message-types.md`,
//! written from the schemas in `types/` (`regisseur message-types`, run by
//! `scripts/gen-message-types`). A test fails when the file and the schemas
//! disagree, so it can't drift.

use serde_json::Value;

use crate::instance::BUILTIN;

/// Where the reference lives, from the repo root: what `check` points to.
pub const REFERENCE: &str = "docs/design/message-types.md";

/// Who reads each platform type: the code that acts on it, or the agent it is
/// for. Kept by hand, since no schema says it; a test insists every type has
/// one.
pub const READERS: &[(&str, &str)] = &[
    ("task", "the agent: it is what the agent starts with"),
    (
        "ready-for-review",
        "regisseur: it checks the pull request and the commit",
    ),
    ("not-ready", "the agent"),
    ("review", "the agent"),
    ("note", "the agent"),
    (
        "question",
        "the web app, which shows it to the human; regisseur, which waits for the answer",
    ),
    (
        "answer",
        "the agent; the web app, which shows it in the conversation",
    ),
    ("progress", "the agent (the lead); the web app"),
    ("reply", "the web app"),
    ("conflict", "the agent"),
    ("propose-ticket", "regisseur: it writes the draft"),
    (
        "nothing-to-do",
        "regisseur: it marks a scheduled ticket done, with the text as the reason",
    ),
    ("proposed", "the agent"),
    (
        "propose-review",
        "the web app, which shows the proposed review to the human",
    ),
];

const OPENING: &str = "\
# Message types

<!-- Generated from crates/regisseur/types/*.json by scripts/gen-message-types. Do not edit: a test fails when this file and the schemas disagree. -->

What an instance can send on mime ([mime.md](mime.md)): the platform's types, listed below, and the
instance's own.

- **Platform types** come with regisseur: their schemas are in `crates/regisseur/types/`, and an
  instance names them in its channels but doesn't define them (defining one is ignored, with a
  warning from `regisseur check`).
- **An instance's own types** are JSON Schema files named in `[mime.types]` of its `instance.toml`,
  for what only that instance needs.
- **A type is the platform's** when code reads it (regisseur acts on it, or the web app renders it
  specially), or when it needs its own permission. Otherwise it is the instance's.
- **Channels decide who may send any type**, to whom: `[[mime.channels]]` in `instance.toml`. A
  type no channel carries can't be sent. A channel naming a type that is neither the platform's nor
  the instance's is an error from `regisseur check`.

`ticket` (a ticket's front matter, `crates/regisseur/types/ticket.json`) is not a message, and is not here.
";

/// A field's type, short: `string`, `string[]`, `one of a, b`.
fn type_of(v: &Value) -> String {
    if let Some(e) = v.get("enum").and_then(Value::as_array) {
        let names: Vec<&str> = e.iter().filter_map(Value::as_str).collect();
        return format!("one of {}", names.join(", "));
    }
    match v.get("type").and_then(Value::as_str) {
        Some("array") => format!("{}[]", v.get("items").map_or("any".into(), type_of)),
        Some(t) => t.to_string(),
        None => "any".into(),
    }
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// The reference, as Markdown.
pub fn render() -> String {
    let mut out = String::from(OPENING);
    let mut types: Vec<(&str, Value)> = BUILTIN
        .iter()
        .map(|(n, s)| (*n, serde_json::from_str(s).expect("a platform schema")))
        .collect();
    types.sort_by_key(|(n, _)| *n);
    for (name, schema) in &types {
        let title = schema["title"].as_str().unwrap_or(name);
        out.push_str(&format!("\n## {title}\n\n"));
        out.push_str(schema["description"].as_str().unwrap_or(""));
        out.push_str("\n\n");
        let readers = READERS
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, r)| r);
        out.push_str(&format!("Read by: {readers}.\n\n"));
        let required: Vec<&str> = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut fields: Vec<(&String, &Value)> = schema["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .collect();
        fields.sort_by_key(|(f, _)| (!required.contains(&f.as_str()), f.to_string()));
        out.push_str("| Field | Type | Required | Description |\n|---|---|---|---|\n");
        for (f, v) in fields {
            out.push_str(&format!(
                "| `{f}` | {} | {} | {} |\n",
                cell(&type_of(v)),
                if required.contains(&f.as_str()) {
                    "yes"
                } else {
                    "no"
                },
                cell(v["description"].as_str().unwrap_or(""))
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reference_matches_the_schemas() {
        let file = include_str!("../../../docs/design/message-types.md");
        assert!(
            file == render(),
            "{REFERENCE} is out of date with crates/regisseur/types/: run scripts/gen-message-types"
        );
    }

    #[test]
    fn every_platform_type_has_a_reader_and_a_section() {
        let doc = render();
        for (name, _) in BUILTIN {
            assert!(READERS.iter().any(|(n, _)| n == name), "{name}: no reader");
            assert!(
                doc.contains(&format!("\n## {name}\n")),
                "{name}: no section"
            );
        }
        for (n, _) in READERS {
            assert!(
                BUILTIN.iter().any(|(b, _)| b == n),
                "{n} is not a platform type"
            );
        }
        assert!(!doc.contains("\n## ticket\n"));
    }
}
