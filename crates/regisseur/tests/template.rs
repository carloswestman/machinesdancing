//! The instance template in `templates/instance/` is kept true: it loads,
//! with its placeholders as they are, and `regisseur check` has nothing to
//! say about it. A change to the instance format that breaks it fails here.

use std::path::Path;

use regisseur::instance::Instance;

fn template() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../templates/instance"
    ))
}

#[test]
fn the_template_passes_check_with_no_warnings() {
    let inst = Instance::load(template()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        inst.roles.keys().collect::<Vec<_>>(),
        ["lead", "worker"],
        "the template has a lead and a worker"
    );
    let warnings = inst.warnings();
    assert!(warnings.is_empty(), "warnings: {warnings:#?}");
}

#[test]
fn the_template_names_no_one() {
    // Placeholders and example names only.
    for entry in walk(template()) {
        let text = std::fs::read_to_string(&entry).unwrap();
        for bad in ["hemlock", "carlos", "westman"] {
            assert!(
                !text.to_lowercase().contains(bad),
                "{} mentions {bad}",
                entry.display()
            );
        }
    }
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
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
