//! `regisseur check` says what is wrong with an instance, all of it.

use std::path::Path;
use std::process::Command;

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

fn check(name: &str, role: &str, allow: &str, types: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("regisseur-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write(&dir, role, allow, types);
    let out = Command::new(env!("CARGO_BIN_EXE_regisseur"))
        .args(["check"])
        .arg(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

const ALL: &str =
    r#""api.anthropic.com@claude", "github.com@github-git", "api.github.com@github-api""#;

#[test]
fn check_reports_a_platform_type_a_reserved_name_and_a_missing_credential() {
    let (ok, t) = check("good", "worker", ALL, "");
    assert!(ok, "{t}");

    let (ok, t) = check("question", "worker", ALL, "question = \"mime/q.json\"");
    assert!(!ok);
    assert!(
        t.contains("question is a platform type; remove it from mime/types"),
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
    for s in [
        "answer is a platform type",
        "reserved",
        "claude",
        "github-git",
        "github-api",
    ] {
        assert!(t.contains(s), "{s}: {t}");
    }
}
