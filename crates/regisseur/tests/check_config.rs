//! `regisseur check --config`: the configuration's hosts, as serve loads them.

use std::process::Command;

fn check(text: &str, name: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join(format!("regisseur-check-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("c.toml");
    std::fs::write(
        &path,
        format!("instance = \"https://github.com/o/i\"\ngithub_app = \"a\"\nname = \"n\"\n{text}"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_regisseur"))
        .args(["check"])
        .arg(dir.join("no-instance"))
        .arg("--config")
        .arg(&path)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn it_reports_the_hosts_and_each_refusal() {
    // The instance isn't there, so it fails after the configuration passed.
    let (_, out, _) = check("[[hosts]]\nname = \"a\"\n", "ok");
    assert!(out.contains("ok, hosts [\"a\"]"), "{out}");
    let (ok, _, err) = check("[[hosts]]\nname = \"a\"\n[[hosts]]\nname = \"b\"\n", "two");
    assert!(!ok && err.contains("more than one home host"), "{err}");
    let (ok, _, err) = check(
        "[[hosts]]\nname = \"a\"\n[[hosts]]\nname = \"b\"\nssh = \"u@b\"\n",
        "ssh",
    );
    assert!(
        !ok && err.contains("hosts with ssh need the SSH transport (pool-ssh)"),
        "{err}"
    );
    let (ok, _, err) = check(
        "[[hosts]]\nname = \"a\"\nssh = \"u@a\"\n[[hosts]]\nname = \"b\"\nssh = \"u@b\"\n",
        "none",
    );
    assert!(!ok && err.contains("no home host"), "{err}");
}
