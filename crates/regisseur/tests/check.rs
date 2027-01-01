//! `regisseur check` says what is wrong with an instance, all of it: it prints what
//! loading the instance says (an error naming every problem, or the warnings). Called
//! as the library does, not through the binary, so it runs through the host runner.

use regisseur::instance::Instance;
use regisseur::schedule::Schedule;
use std::path::Path;

fn write(dir: &Path, role: &str, allow: &str, types: &str) {
    write_with(dir, role, allow, types, "");
}

/// `more` is more lines of the role (its harness, its model).
fn write_with(dir: &Path, role: &str, allow: &str, types: &str, more: &str) {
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
{more}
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

fn check_role(name: &str, allow: &str, more: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("regisseur-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write_with(&dir, "worker", allow, "", more);
    let r = Instance::load(&dir);
    let out = match &r {
        Ok(inst) => inst.warnings().join("\n"),
        Err(e) => e.clone(),
    };
    let _ = std::fs::remove_dir_all(&dir);
    (r.is_ok(), out)
}

const LOCAL: &str =
    r#""x.endpoint.internal@llm", "github.com@github-git", "api.github.com@github-api""#;

#[test]
fn the_opencode_harness_needs_a_model_and_an_endpoint_and_claude_code_refuses_a_model() {
    let (ok, t) = check_role(
        "oc-ok",
        LOCAL,
        "harness = \"opencode\"\nmodel = \"qwen4-35b-a3b\"",
    );
    assert!(ok, "{t}");

    let (ok, t) = check_role("oc-no-model", LOCAL, "harness = \"opencode\"");
    assert!(!ok);
    assert!(t.contains("role worker") && t.contains("set model"), "{t}");

    // No Anthropic name is needed, and no endpoint is an error.
    let (ok, t) = check_role(
        "oc-no-endpoint",
        r#""github.com@github-git", "api.github.com@github-api""#,
        "harness = \"opencode\"\nmodel = \"m\"",
    );
    assert!(!ok);
    assert!(t.contains("exactly one model endpoint"), "{t}");

    let (ok, t) = check_role(
        "oc-bad-model",
        LOCAL,
        "harness = \"opencode\"\nmodel = \"a\\\"b\"",
    );
    assert!(!ok);
    assert!(t.contains("model"), "{t}");

    // Claude Code takes no model; without one it is as before.
    let (ok, t) = check_role("cc-model", ALL, "model = \"m\"");
    assert!(!ok);
    assert!(t.contains("takes no model"), "{t}");
    let (ok, t) = check_role("cc-plain", ALL, "");
    assert!(ok, "{t}");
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

/// An instance with a worker and a lead, and `extra` (TOML) at its end.
fn with_extra(name: &str, extra: &str) -> Result<Instance, String> {
    let dir = std::env::temp_dir().join(format!("regisseur-sched-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("instance.toml"),
        format!(
            r#"
name = "x"
[roles.worker]
github_app = "a"
allow = [{ALL}]
[roles.lead]
github_app = "b"
delivers = "messages"
allow = [{ALL}]
[[repos]]
url = "https://github.com/o/r"
roles = ["worker", "lead"]
[regisseur]
work = "https://github.com/o/work"
github_app = "r"
[mime.types]
[[mime.channels]]
from = "system"
to = "worker"
types = ["task", "not-ready"]
[[mime.channels]]
from = "worker"
to = "system"
types = ["ready-for-review", "nothing-to-do"]
[[mime.channels]]
from = "system"
to = "lead"
types = ["task"]
{extra}
"#
        ),
    )
    .unwrap();
    let r = Instance::load(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn file(edit: impl Fn(&str) -> String) -> String {
    edit(
        "---\ntitle: \"Check {date}\"\nrole: worker\ncron: \"0 7 * * 1-5\"\ntz: Europe/Paris\nstate: draft\nfollowed_by: lead\n---\n\nLook.\n",
    )
}

fn problem(edit: impl Fn(&str) -> String) -> String {
    let inst = with_extra("p", "").unwrap();
    Schedule::parse("qc", &file(edit))
        .and_then(|s| inst.check_schedule(&s))
        .err()
        .unwrap_or_default()
}

#[test]
fn a_schedule_in_instance_toml_is_warned_of_and_not_used() {
    let inst = with_extra(
        "toml",
        "[[schedules]]\nname=\"qc\"\ntemplate=\"schedules/qc.md\"\ncron=\"30 6 * * *\"\nstate=\"queued\"\n",
    )
    .unwrap();
    let w = inst.warnings();
    assert!(
        w.iter()
            .any(|w| w.contains("[[schedules]]") && w.contains("work repo")),
        "{w:?}"
    );
    assert!(
        with_extra("none", "")
            .unwrap()
            .warnings()
            .iter()
            .all(|w| !w.contains("[[schedules]]"))
    );
}

#[test]
fn check_refuses_what_a_schedule_must_not_have() {
    let inst = with_extra("good", "").unwrap();
    let s = Schedule::parse("qc", &file(|f| f.to_string())).unwrap();
    inst.check_schedule(&s).unwrap();
    let refused = |edit: &dyn Fn(&str) -> String, says: &str| {
        let e = problem(edit);
        assert!(e.contains(says), "wanted {says:?} in {e:?}");
    };
    refused(&|g| g.replace("0 7 * * 1-5", "0 7 * *"), "five fields");
    refused(&|g| g.replace("0 7 * * 1-5", "99 7 * * *"), "cron");
    refused(
        &|g| g.replace("Europe/Paris", "Mars/Olympus"),
        "not an IANA time zone",
    );
    refused(&|g| g.replace("role: worker", "role: nobody"), "nobody");
    refused(
        &|g| g.replace("state: draft", "state: in-flight"),
        "queued or draft",
    );
    refused(&|g| g.replace("state: draft\n", ""), "state");
    refused(
        &|g| g.replace("followed_by: lead", "followed_by: nobody"),
        "not a role of the instance",
    );
    refused(
        &|g| g.replace("followed_by: lead", "followed_by: worker"),
        "delivers messages",
    );
    refused(&|g| g.replace("title:", "name:"), "title");
    refused(
        &|g| g.replace("state: draft", "state: draft\nwhat: 1"),
        "what",
    );
    // A name that isn't id-safe.
    assert!(Schedule::parse("QC_1", &file(|f| f.to_string())).is_err());
}

#[test]
fn a_role_color_must_be_in_the_palette() {
    for c in regisseur::instance::ROLE_PALETTE {
        let (ok, t) = check_role("color-ok", ALL, &format!("color = \"{c}\""));
        assert!(ok, "{c}: {t}");
    }
    let (ok, t) = check_role("color-bad", ALL, "color = \"amber\"");
    assert!(!ok);
    assert!(
        t.contains("color") && t.contains("amber") && t.contains("sage"),
        "{t}"
    );
}

/// The palette's names are the web app's (`web/src/style/tokens.ts`, `roles`).
#[test]
fn the_palette_is_the_web_apps() {
    // At compile time: the test binary may run on another machine than the checkout.
    let tokens = include_str!("../../../web/src/style/tokens.ts");
    let block = tokens.split("export const roles = {").nth(1).unwrap();
    let block = block.split("} as const").next().unwrap();
    let names: Vec<&str> = block
        .lines()
        .filter_map(|l| {
            l.trim()
                .split(':')
                .next()
                .filter(|n| !n.is_empty() && !n.starts_with("//"))
        })
        .collect();
    assert_eq!(names, regisseur::instance::ROLE_PALETTE);
}
