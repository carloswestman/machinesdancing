//! `regisseur check` says what is wrong with an instance, all of it: it prints what
//! loading the instance says (an error naming every problem, or the warnings). Called
//! as the library does, not through the binary, so it runs through the host runner.

use regisseur::instance::Instance;
use std::path::Path;

fn write(dir: &Path, role: &str, allow: &str, types: &str) {
    std::fs::create_dir_all(dir.join("mime")).unwrap();
    std::fs::write(dir.join("mime/q.json"), r#"{"type": "object"}"#).unwrap();
    std::fs::write(
        dir.join("instance.toml"),
        format!(
            r#"
name = "x"
[roles.{role}]
github_app = "a"
allow = [{allow}]
[regisseur]
work = "https://github.com/o/work"
github_app = "r"
[mime.types]
{types}
[[mime.channels]]
from = "system"
to = "{role}"
types = ["task", "not-ready"]
[[mime.channels]]
from = "{role}"
to = "system"
types = ["ready-for-review"]
"#
        ),
    )
    .unwrap();
}

/// What `regisseur check` prints for an instance: its error, or its warnings.
fn check(name: &str, role: &str, allow: &str, types: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("regisseur-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write(&dir, role, allow, types);
    let r = Instance::load(&dir);
    let out = match &r {
        Ok(inst) => inst.warnings().join("\n"),
        Err(e) => e.clone(),
    };
    let _ = std::fs::remove_dir_all(&dir);
    (r.is_ok(), out)
}

const ALL: &str =
    r#""api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api""#;

#[test]
fn check_reports_a_platform_type_a_reserved_name_and_a_missing_credential() {
    let (ok, t) = check("good", "worker", ALL, "");
    assert!(ok, "{t}");

    // A platform type an instance still defines is a warning for now.
    let (ok, t) = check("question", "worker", ALL, "question = \"mime/q.json\"");
    assert!(ok, "{t}");
    assert!(
        t.contains(
            "question is a platform type: its definition here is ignored; remove it from mime/types"
        ),
        "{t}"
    );

    let (ok, t) = check("git", "worker", r#""api.anthropic.com@claude""#, "");
    assert!(!ok);
    assert!(t.contains("worker") && t.contains("github-git"), "{t}");

    let (ok, t) = check("system", "system", ALL, "");
    assert!(!ok);
    assert!(t.contains("system") && t.contains("reserved"), "{t}");

    // All of them at once.
    let (ok, t) = check("all", "human", "", "answer = \"mime/q.json\"");
    assert!(!ok);
    for s in ["reserved", "claude", "github-git", "github-api"] {
        assert!(t.contains(s), "{s}: {t}");
    }
}

#[test]
fn a_channel_naming_an_unknown_type_points_to_the_reference() {
    let dir = std::env::temp_dir().join(format!("regisseur-check-unknown-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write(&dir, "worker", ALL, "");
    let toml = std::fs::read_to_string(dir.join("instance.toml")).unwrap();
    std::fs::write(
        dir.join("instance.toml"),
        toml.replace(
            r#"["task", "not-ready"]"#,
            r#"["task", "not-ready", "tsak"]"#,
        ),
    )
    .unwrap();
    let e = Instance::load(&dir).unwrap_err();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(e.contains("tsak"), "{e}");
    assert!(e.contains("docs/design/message-types.md"), "{e}");
}
