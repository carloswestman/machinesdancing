//! Skills (docs/design/instructions.md#how-skills-reach-the-vm): the tool
//! skill that comes with regisseur (mime) and the role's own, folders of
//! the instance repo, copied into the VM at spawn as one tar.

use std::collections::BTreeSet;
use std::path::Path;

use crate::instance::Instance;

/// The tool skill, given to every role.
pub const TOOL: (&str, &str) = ("mime", include_str!("../skills/mime/SKILL.md"));

/// Skills past this many bytes in total are warned about: they're copied at
/// every spawn.
pub const WARN_BYTES: u64 = 1_000_000;

/// What the VM runs, as the harness's user, with the tar on standard input:
/// `skills DIR NAME...`. A folder that's already there is replaced.
pub const INSTALL: &str = "dir=$1; shift; mkdir -p \"$dir\" || exit 1; \
    for n in \"$@\"; do rm -rf \"$dir/$n\"; done; tar -x -C \"$dir\"";

/// One file of a skill folder: its path from the skills directory, and its
/// content.
pub struct File {
    pub path: String,
    pub data: Vec<u8>,
    pub exec: bool,
}

/// The files of the role's skills, the tool skill first, and the names of
/// the folders.
pub fn load(inst: &Instance, role: &str) -> Result<(Vec<File>, Vec<String>), String> {
    let mut files = vec![File {
        path: format!("{}/SKILL.md", TOOL.0),
        data: TOOL.1.as_bytes().to_vec(),
        exec: false,
    }];
    let mut names = vec![TOOL.0.to_string()];
    for n in inst.roles.get(role).map(|r| &r.skills[..]).unwrap_or(&[]) {
        if !crate::is_name(n) || n == TOOL.0 {
            return Err(format!("role {role}: skill {n} isn't a usable name"));
        }
        walk(&inst.dir.join("skills").join(n), n, &mut files)?;
        names.push(n.clone());
    }
    Ok((files, names))
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<File>) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let name = format!("{rel}/{}", e.file_name().to_string_lossy());
        // Not followed: a link could leave the instance repo.
        let meta =
            std::fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.is_dir() {
            walk(&path, &name, out)?;
        } else if meta.is_file() {
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.push(File {
                path: name,
                data,
                exec: meta.permissions().mode() & 0o100 != 0,
            });
        }
    }
    Ok(())
}

/// The files as a tar (ustar), for `tar -x`.
pub fn tar(files: &[File]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for f in files {
        let (prefix, name) = split(&f.path)?;
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        put(
            &mut h[100..108],
            format!("{:07o}", if f.exec { 0o755 } else { 0o644 }),
        );
        put(&mut h[108..116], "0000000".into());
        put(&mut h[116..124], "0000000".into());
        put(&mut h[124..136], format!("{:011o}", f.data.len()));
        put(&mut h[136..148], "00000000000".into());
        h[148..156].fill(b' ');
        h[156] = b'0';
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
        let sum: u32 = h.iter().map(|b| *b as u32).sum();
        put(&mut h[148..155], format!("{sum:06o}\0"));
        out.extend_from_slice(&h);
        out.extend_from_slice(&f.data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.extend_from_slice(&[0; 1024]);
    Ok(out)
}

fn put(field: &mut [u8], s: String) {
    field[..s.len()].copy_from_slice(s.as_bytes());
}

/// A path as ustar's prefix and name.
fn split(path: &str) -> Result<(&str, &str), String> {
    if path.len() <= 100 {
        return Ok(("", path));
    }
    for (i, _) in path.match_indices('/') {
        if i <= 155 && path.len() - i - 1 <= 100 {
            return Ok((&path[..i], &path[i + 1..]));
        }
    }
    Err(format!("skill file path too long: {path}"))
}

/// The problems with a role's `skills` (errors), and the size warning.
pub fn check_role(inst: &Instance, role: &str) -> (Vec<String>, Vec<String>) {
    let (mut errors, mut warnings) = (vec![], vec![]);
    let Some(r) = inst.roles.get(role) else {
        return (errors, warnings);
    };
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for n in &r.skills {
        if !crate::is_name(n) {
            errors.push(format!(
                "role {role}: skill {n:?} isn't a name: lowercase letters, digits and dashes"
            ));
            continue;
        }
        if n == TOOL.0 {
            errors.push(format!(
                "role {role}: skill {n} is regisseur's, every role has it"
            ));
            continue;
        }
        if !seen.insert(n) {
            errors.push(format!("role {role}: skill {n} is named twice"));
            continue;
        }
        let dir = inst.dir.join("skills").join(n);
        let file = dir.join("SKILL.md");
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("role {role}: skill {n}: {}: {e}", file.display()));
                continue;
            }
        };
        let (name, description) = front_matter(&text);
        match (name, description) {
            (Some(name), Some(_)) if name == *n => {}
            (Some(name), Some(_)) => errors.push(format!(
                "role {role}: skill {n}: SKILL.md says name {name:?}, not the folder's"
            )),
            _ => errors.push(format!(
                "role {role}: skill {n}: SKILL.md needs a name and a description in its front matter"
            )),
        }
        let mut files = vec![];
        match walk(&dir, n, &mut files) {
            Ok(()) => total += files.iter().map(|f| f.data.len() as u64).sum::<u64>(),
            Err(e) => errors.push(format!("role {role}: skill {n}: {e}")),
        }
    }
    if total > WARN_BYTES {
        warnings.push(format!(
            "role {role}: its skills are {total} bytes in all, and are copied at every spawn"
        ));
    }
    (errors, warnings)
}

/// `name` and `description` from a SKILL.md's front matter, if non-empty.
fn front_matter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return (None, None);
    }
    let (mut name, mut description) = (None, None);
    for l in lines {
        if l.trim_end() == "---" {
            break;
        }
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let v = v.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        if v.is_empty() {
            continue;
        }
        match k {
            "name" => name = Some(v),
            "description" => description = Some(v),
            _ => {}
        }
    }
    (name, description)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tar_unpacks_and_the_install_replaces_a_folder() {
        let dir = std::env::temp_dir().join(format!("regisseur-tar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("skills/a")).unwrap();
        std::fs::write(dir.join("skills/a/stale"), "old").unwrap();
        let long = format!("a/{}/f.txt", "d".repeat(120));
        let files = [
            File {
                path: "a/SKILL.md".into(),
                data: b"hello".to_vec(),
                exec: false,
            },
            File {
                path: "a/run.sh".into(),
                data: vec![7; 600],
                exec: true,
            },
            File {
                path: long.clone(),
                data: b"x".to_vec(),
                exec: false,
            },
        ];
        let mut child = std::process::Command::new("sh")
            .args(["-c", INSTALL, "skills"])
            .arg(dir.join("skills"))
            .arg("a")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&tar(&files).unwrap())
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(
            std::fs::read(dir.join("skills/a/SKILL.md")).unwrap(),
            b"hello"
        );
        assert_eq!(
            std::fs::read(dir.join("skills/a/run.sh")).unwrap().len(),
            600
        );
        assert!(dir.join("skills").join(long).exists());
        assert!(
            !dir.join("skills/a/stale").exists(),
            "the old folder is replaced"
        );
    }

    #[test]
    fn front_matter_reads_name_and_description() {
        let t = "---\nname: x\ndescription: \"does x\"\n---\nbody";
        assert_eq!(front_matter(t), (Some("x".into()), Some("does x".into())));
        assert_eq!(front_matter("no matter"), (None, None));
        assert_eq!(front_matter("---\nname: x\n---\n").1, None);
    }

    #[test]
    fn the_tool_skill_has_no_lead_practice() {
        assert!(!TOOL.1.contains("Reviewing a pull request"));
        assert!(!TOOL.1.contains("propose-review"));
        assert_eq!(front_matter(TOOL.1).0.as_deref(), Some("mime"));
    }
}
