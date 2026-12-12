//! `barre-vm stop` and `start` on the host, with the installed barre, jete
//! and barre-vm (scripts/install-barre): a VM stopped and started again
//! reaches what its rules allow, by name, and nothing else.
//!
//! Needs root, the installed tools, internet access from the host and a guest
//! image with curl. Ignored by default; run with:
//!
//!     JETE_RUN_SUDO=1 cargo test -p barre --test barre_vm -- --ignored --nocapture

use std::process::Command;

fn sh(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// The HTTP status curl gets in the VM, or "fail".
fn curl(id: &str, url: &str) -> String {
    let out = Command::new("/usr/local/bin/jete")
        .args([
            "exec",
            id,
            "--",
            "curl",
            "-sS",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            "--max-time",
            "10",
            url,
        ])
        .output()
        .unwrap();
    if out.status.success() {
        String::from_utf8(out.stdout).unwrap()
    } else {
        "fail".into()
    }
}

#[test]
#[ignore = "needs root, the installed barre-vm and internet; see the file comment"]
fn a_started_vm_reaches_what_its_rules_allow_and_nothing_else() {
    let id = sh("/usr/local/bin/barre-vm", &["run", "example.com"]);
    let result = std::panic::catch_unwind(|| {
        assert_eq!(curl(&id, "https://example.com"), "200");
        assert_eq!(curl(&id, "https://github.com"), "fail");

        sh("/usr/local/bin/barre-vm", &["stop", &id]);
        assert!(
            sh("/usr/local/bin/jete", &["ls"])
                .lines()
                .any(|l| l.contains(&id) && l.contains("stopped"))
        );
        // Policy revoked: nothing is left for the VM's address.
        sh("/usr/local/bin/barre-vm", &["start", &id, "example.com"]);
        assert!(
            sh("/usr/local/bin/jete", &["ls"])
                .lines()
                .any(|l| l.contains(&id) && l.contains("running"))
        );
        assert_eq!(curl(&id, "https://example.com"), "200", "after start");
        assert_eq!(
            curl(&id, "https://github.com"),
            "fail",
            "a name not allowed"
        );
    });
    sh("/usr/local/bin/barre-vm", &["rm", &id]);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
