//! The instance template in `templates/instance/` is kept true: it loads,
//! with its placeholders as they are, and `regisseur check` has nothing to
//! say about it. A change to the instance format that breaks it fails here.
//!
//! The files are embedded at compile time and written to a temp directory,
//! so the test runs wherever the binary runs.

use std::path::{Path, PathBuf};

use regisseur::instance::Instance;

macro_rules! files {
    ($($f:literal),* $(,)?) => {
        &[$(($f, include_str!(concat!("../../../templates/instance/", $f)))),*]
    };
}

const FILES: &[(&str, &str)] = files![
    "README.md",
    "instance.toml",
    "mime/answer.json",
    "mime/progress.json",
    "mime/question.json",
    "roles/lead.md",
    "roles/worker.md",
    "skills/writing-a-pull-request/SKILL.md",
];

#[test]
fn the_template_passes_check_with_no_warnings() {
    let dir = std::env::temp_dir().join(format!("regisseur-template-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (name, text) in FILES {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let inst = Instance::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    let warnings = inst.warnings();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(inst.roles.keys().collect::<Vec<_>>(), ["lead", "worker"]);
    assert!(warnings.is_empty(), "warnings: {warnings:#?}");
}

/// Where the sources are (a checkout), a file added to the template must be
/// added to the list above.
#[test]
fn every_template_file_is_embedded() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/instance");
    if !root.is_dir() {
        return;
    }
    let mut on_disk: Vec<String> = walk(&root)
        .iter()
        .map(|p| {
            p.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    on_disk.sort();
    let listed: Vec<String> = FILES.iter().map(|(n, _)| n.to_string()).collect();
    assert_eq!(
        on_disk, listed,
        "templates/instance/ and the test's list differ"
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}
