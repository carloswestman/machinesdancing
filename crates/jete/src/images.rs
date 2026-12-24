//! The image directory: which root filesystem images to keep and which to
//! remove.
//!
//! Every build adds `ubuntu-<version>-<stamp>.ext4` and its `.manifest` to the
//! directory and points `ubuntu-<version>.ext4` at the new one. Nothing else
//! removes them, so [`prune`] does: it keeps the images the links point at,
//! the newest few besides, and every image a VM record names.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::vm::Host;

/// How many images besides the current ones are kept to roll back to.
pub const DEFAULT_KEEP: usize = 2;
/// Where the root filesystem images are.
pub const DEFAULT_DIR: &str = "/var/lib/vms/images/rootfs";

/// Why an image stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// A link (`ubuntu-<version>.ext4`) points at it.
    Current,
    /// One of the newest images besides the current ones.
    Newest,
    /// A VM's record names it; the ids of the VMs.
    InUse(Vec<String>),
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Why::Current => write!(f, "current: a link points at it"),
            Why::Newest => write!(f, "one of the newest, to roll back to"),
            Why::InUse(ids) => write!(f, "used by VM {}", ids.join(", ")),
        }
    }
}

/// What [`plan`] decided.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Image file names with the reason each stays, newest first.
    pub keep: Vec<(String, Why)>,
    /// Image file names to remove, newest first.
    pub remove: Vec<String>,
    /// Set when nothing may be removed, and why.
    pub refused: Option<String>,
}

/// What is in the image directory.
#[derive(Debug, Default)]
pub struct Listing {
    /// Names of the regular `.ext4` files.
    pub images: Vec<String>,
    /// Links (`.ext4` symlinks): name, and the image name it points at, or
    /// None when it dangles or points outside the directory.
    pub links: Vec<(String, Option<String>)>,
}

/// The time part of `ubuntu-<version>-<stamp>.ext4`, which sorts by age.
fn stamp(name: &str) -> &str {
    name.strip_suffix(".ext4")
        .and_then(|n| n.rsplit('-').next())
        .unwrap_or("")
}

/// Decides what to keep. `in_use` maps an image's file name to the ids of the
/// VMs made from it. Pure: nothing is read or removed here.
pub fn plan(listing: &Listing, in_use: &[(String, String)], keep: usize) -> Plan {
    let mut plan = Plan::default();
    if listing.links.is_empty() {
        plan.refused = Some("no ubuntu-<version>.ext4 link in the image directory, so there is no current image to keep; nothing removed".into());
        return plan;
    }
    if let Some((name, _)) = listing.links.iter().find(|(_, t)| t.is_none()) {
        plan.refused = Some(format!(
            "{name} is dangling or points outside the image directory, so which image is current is unknown; nothing removed"
        ));
        return plan;
    }
    let current: BTreeSet<&str> = listing
        .links
        .iter()
        .filter_map(|(_, t)| t.as_deref())
        .collect();

    let mut images: Vec<&String> = listing.images.iter().collect();
    // Newest first; the name breaks ties so the order is stable.
    images.sort_by(|a, b| (stamp(b), b).cmp(&(stamp(a), a)));

    let mut newest = 0;
    for name in images {
        let users: Vec<String> = in_use
            .iter()
            .filter(|(image, _)| image == name)
            .map(|(_, id)| id.clone())
            .collect();
        let why = if current.contains(name.as_str()) {
            Some(Why::Current)
        } else if !users.is_empty() {
            Some(Why::InUse(users))
        } else if newest < keep {
            newest += 1;
            Some(Why::Newest)
        } else {
            None
        };
        match why {
            Some(why) => plan.keep.push((name.clone(), why)),
            None => plan.remove.push(name.clone()),
        }
    }
    plan
}

/// Reads the image directory. A missing directory is an error.
pub fn list_dir(dir: &Path) -> io::Result<Listing> {
    let canonical = fs::canonicalize(dir)?;
    let mut listing = Listing::default();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name.ends_with(".ext4") {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            // Only a link that resolves to a file in this directory counts.
            let target = fs::canonicalize(entry.path())
                .ok()
                .filter(|t| t.parent() == Some(canonical.as_path()))
                .and_then(|t| t.file_name().and_then(|n| n.to_str()).map(str::to_owned));
            listing.links.push((name, target));
        } else if kind.is_file() {
            listing.images.push(name);
        }
    }
    listing.links.sort();
    listing.images.sort();
    Ok(listing)
}

#[derive(Deserialize)]
struct Named {
    rootfs: PathBuf,
}

/// The image each VM record names: (image file name, VM id) for the images in
/// `dir`. Fails if a state directory's record cannot be read, since that VM's
/// image would go unprotected.
pub fn in_use(host: &Host, dir: &Path) -> io::Result<Vec<(String, String)>> {
    let canonical = fs::canonicalize(dir)?;
    let entries = match fs::read_dir(&host.state_root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut used = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path().join("vm.json");
        let record: Named = fs::read(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
            .and_then(|data| {
                serde_json::from_slice(&data)
                    .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))
            })?;
        // The record holds the resolved path; resolve again in case the
        // directory was reached through a link, and fall back to the path as
        // written when the image is already gone.
        let resolved = fs::canonicalize(&record.rootfs).unwrap_or(record.rootfs);
        if resolved.parent() == Some(canonical.as_path())
            && let Some(name) = resolved.file_name().and_then(|n| n.to_str())
        {
            used.push((name.to_owned(), id));
        }
    }
    used.sort();
    Ok(used)
}

/// The manifest that goes with an image.
fn manifest(name: &str) -> String {
    format!("{}.manifest", name.strip_suffix(".ext4").unwrap_or(name))
}

/// Removes the planned images and their manifests. Returns the bytes freed
/// (the images' allocated size).
pub fn remove(dir: &Path, plan: &Plan) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    let mut freed = 0;
    for name in &plan.remove {
        let image = dir.join(name);
        freed += fs::metadata(&image).map_or(0, |m| m.blocks() * 512);
        fs::remove_file(&image)?;
        match fs::remove_file(dir.join(manifest(name))) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(freed)
}

/// Prunes `dir` (or only plans to, with `dry_run`) and returns what jete
/// prints: a line for each image kept or removed, and a total.
pub fn prune(host: &Host, dir: &Path, keep: usize, dry_run: bool) -> io::Result<Vec<String>> {
    let listing = list_dir(dir)?;
    let used = in_use(host, dir)?;
    let plan = plan(&listing, &used, keep);
    if let Some(why) = &plan.refused {
        return Err(io::Error::other(why.clone()));
    }
    let mut lines = Vec::new();
    for (name, why) in &plan.keep {
        lines.push(format!("keep    {name}  ({why})"));
    }
    for name in &plan.remove {
        let verb = if dry_run { "would remove" } else { "remove" };
        lines.push(format!("{verb} {name}  (and {})", manifest_name(name)));
    }
    if dry_run {
        lines.push(format!(
            "dry run: {} kept, {} would be removed",
            plan.keep.len(),
            plan.remove.len()
        ));
        return Ok(lines);
    }
    let freed = remove(dir, &plan)?;
    lines.push(format!(
        "{} kept, {} removed, {:.1} GiB freed",
        plan.keep.len(),
        plan.remove.len(),
        freed as f64 / (1u64 << 30) as f64
    ));
    Ok(lines)
}

/// Where the manifest of `name` is, for reports.
pub fn manifest_name(name: &str) -> String {
    manifest(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(stamp: &str) -> String {
        format!("ubuntu-26.04-{stamp}.ext4")
    }

    fn listing(stamps: &[&str], link: Option<&str>) -> Listing {
        Listing {
            images: stamps.iter().map(|s| img(s)).collect(),
            links: link
                .map(|s| vec![("ubuntu-26.04.ext4".into(), Some(img(s)))])
                .unwrap_or_default(),
        }
    }

    const A: &str = "20261001T000000Z";
    const B: &str = "20261002T000000Z";
    const C: &str = "20261003T000000Z";
    const D: &str = "20261004T000000Z";
    const E: &str = "20261005T000000Z";

    #[test]
    fn keeps_the_link_target_and_the_newest_others() {
        // The link may point at an image that is not the newest.
        let p = plan(&listing(&[A, B, C, D, E], Some(C)), &[], 2);
        assert_eq!(p.refused, None);
        assert_eq!(p.remove, vec![img(B), img(A)]);
        assert_eq!(
            p.keep,
            vec![
                (img(E), Why::Newest),
                (img(D), Why::Newest),
                (img(C), Why::Current)
            ]
        );
    }

    #[test]
    fn the_current_image_does_not_count_among_the_kept_newest() {
        let p = plan(&listing(&[A, B, C, D], Some(D)), &[], 2);
        assert_eq!(p.remove, vec![img(A)]);
    }

    #[test]
    fn keep_zero_leaves_only_the_current_and_used_ones() {
        let p = plan(&listing(&[A, B, C], Some(C)), &[], 0);
        assert_eq!(p.remove, vec![img(B), img(A)]);
    }

    #[test]
    fn an_image_a_stopped_vm_was_made_from_stays_even_if_old() {
        let used = vec![(img(A), "deadbeef".to_string())];
        let p = plan(&listing(&[A, B, C, D, E], Some(E)), &used, 1);
        assert_eq!(p.remove, vec![img(C), img(B)]);
        assert!(
            p.keep
                .contains(&(img(A), Why::InUse(vec!["deadbeef".into()])))
        );
        // A used image among the newest does not use up a rollback slot.
        let used = vec![(img(D), "cafe0000".to_string())];
        let p = plan(&listing(&[A, B, C, D, E], Some(E)), &used, 1);
        assert_eq!(p.remove, vec![img(B), img(A)]);
    }

    #[test]
    fn a_missing_link_removes_nothing_and_says_why() {
        let p = plan(&listing(&[A, B, C], None), &[], 1);
        assert!(p.remove.is_empty());
        assert!(p.refused.unwrap().contains("no ubuntu-<version>.ext4 link"));
    }

    #[test]
    fn a_dangling_link_removes_nothing_and_says_why() {
        let mut l = listing(&[A, B, C], None);
        l.links.push(("ubuntu-26.04.ext4".into(), None));
        let p = plan(&l, &[], 1);
        assert!(p.remove.is_empty());
        assert!(p.refused.unwrap().contains("dangling"));
    }

    #[test]
    fn manifests_go_with_their_images_and_only_theirs() {
        let dir = tempdir("manifests");
        for s in [A, B, C] {
            fs::write(dir.join(img(s)), "x").unwrap();
            fs::write(dir.join(format!("ubuntu-26.04-{s}.manifest")), "m").unwrap();
        }
        std::os::unix::fs::symlink(img(C), dir.join("ubuntu-26.04.ext4")).unwrap();
        let l = list_dir(&dir).unwrap();
        assert_eq!(l.links, vec![("ubuntu-26.04.ext4".into(), Some(img(C)))]);
        let p = plan(&l, &[], 0);
        remove(&dir, &p).unwrap();
        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec![
                "ubuntu-26.04-20261003T000000Z.ext4",
                "ubuntu-26.04-20261003T000000Z.manifest",
                "ubuntu-26.04.ext4"
            ]
        );
    }

    #[test]
    fn a_dangling_link_on_disk_is_seen_as_dangling() {
        let dir = tempdir("dangling");
        fs::write(dir.join(img(A)), "x").unwrap();
        std::os::unix::fs::symlink(img(B), dir.join("ubuntu-26.04.ext4")).unwrap();
        let p = plan(&list_dir(&dir).unwrap(), &[], 0);
        assert!(p.refused.is_some() && p.remove.is_empty());
    }

    #[test]
    fn records_name_the_images_in_use_and_an_unreadable_one_stops_the_prune() {
        let dir = tempdir("records");
        fs::write(dir.join(img(A)), "x").unwrap();
        let host = Host {
            state_root: dir.join("state"),
            ..Host::default()
        };
        fs::create_dir_all(host.state_root.join("aaaa1111")).unwrap();
        let rootfs = fs::canonicalize(dir.join(img(A))).unwrap();
        fs::write(
            host.state_root.join("aaaa1111/vm.json"),
            format!(r#"{{"rootfs":{:?}}}"#, rootfs),
        )
        .unwrap();
        assert_eq!(
            in_use(&host, &dir).unwrap(),
            vec![(img(A), "aaaa1111".to_string())]
        );
        fs::create_dir_all(host.state_root.join("bbbb2222")).unwrap();
        fs::write(host.state_root.join("bbbb2222/vm.json"), "{").unwrap();
        assert!(in_use(&host, &dir).is_err());
    }

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jete-images-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}
