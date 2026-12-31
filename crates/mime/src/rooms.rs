//! Rooms and their memberships, kept as a file each, so they outlive a
//! restart and a reboot (unlike attachments). A room is a named conversation:
//! each member has rights (the types it may post, whether it reads, the types
//! that wake it), and mime checks every post against them.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::config::{HUMAN, SYSTEM, is_name, is_vm_id};

/// What a member may do in a room.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Rights {
    /// The types it may post. Posting implies reading.
    #[serde(default)]
    pub post: Vec<String>,
    /// It gets the room's posts. Always true when `post` isn't empty.
    #[serde(default)]
    pub read: bool,
    /// Of the types it reads, those that wake it.
    #[serde(default)]
    pub wake: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Room {
    pub name: String,
    pub created: String,
    /// No more posts, and no more joins; the room stays on record.
    #[serde(default)]
    pub closed: bool,
    /// By endpoint's name: `worker:<vm>`, `lead:<vm>` or `human`.
    pub members: BTreeMap<String, Rights>,
}

pub struct Rooms {
    dir: PathBuf,
    /// Rooms are read and changed one operation at a time.
    lock: Mutex<()>,
}

/// A room's name: what a type's is, and `:`, `_`, `.` inside (`ticket:fix-login`),
/// at most 64, safe as a file name.
pub fn is_room_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | ':' | '_' | '.')
        })
        && !s.contains("..")
}

/// A member's name: `human`, or `role:vm-id`.
pub fn check_member(m: &str) -> Result<(), String> {
    if m == HUMAN {
        return Ok(());
    }
    if m == SYSTEM {
        return Err("system can't be a member: it speaks by direct message".into());
    }
    match m.split_once(':') {
        Some((role, id)) if is_name(role) && role != HUMAN && role != SYSTEM && is_vm_id(id) => {
            Ok(())
        }
        _ => Err(format!(
            "bad member {m:?}: human, or ROLE:VM-ID such as worker:330789ce"
        )),
    }
}

/// The inbox key of a member: the VM's id, or `human`.
pub fn member_key(m: &str) -> &str {
    m.rsplit(':').next().unwrap_or(m)
}

fn clean(types: &[String], what: &str) -> Result<Vec<String>, String> {
    if let Some(t) = types.iter().find(|t| !is_name(t)) {
        return Err(format!("bad type {t:?} in {what}"));
    }
    let mut v = types.to_vec();
    v.sort();
    v.dedup();
    Ok(v)
}

impl Rooms {
    /// The rooms in `dir`, which must exist.
    pub fn open(dir: PathBuf) -> io::Result<Rooms> {
        Ok(Rooms {
            dir,
            lock: Mutex::new(()),
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.json"))
    }

    fn load(&self, name: &str) -> Result<Option<Room>, String> {
        match fs::read(self.path(name)) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|e| format!("room {name} is unreadable: {e}")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("the bus couldn't read room {name}: {e}")),
        }
    }

    fn save(&self, room: &Room) -> Result<(), String> {
        let err = |e: io::Error| format!("the bus couldn't keep room {}: {e}", room.name);
        let tmp = self.dir.join(format!(".{}.tmp", room.name));
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o640)
            .open(&tmp)
            .map_err(err)?;
        f.write_all(
            &serde_json::to_vec(room)
                .map_err(io::Error::from)
                .map_err(err)?,
        )
        .map_err(err)?;
        f.sync_all().map_err(err)?;
        fs::rename(&tmp, self.path(&room.name)).map_err(err)?;
        fs::File::open(&self.dir)
            .and_then(|d| d.sync_all())
            .map_err(err)
    }

    pub fn get(&self, name: &str) -> Result<Option<Room>, String> {
        let _g = self.lock.lock().unwrap();
        self.load(name)
    }

    /// Every room, by name.
    pub fn list(&self) -> Result<Vec<Room>, String> {
        let _g = self.lock.lock().unwrap();
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .map_err(|e| format!("the bus couldn't list rooms: {e}"))?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .filter_map(|n| n.strip_suffix(".json").map(String::from))
            .collect();
        names.sort();
        let mut out = Vec::new();
        for n in names {
            match self.load(&n) {
                Ok(Some(r)) => out.push(r),
                Ok(None) => {}
                Err(e) => eprintln!("mime: {e}"),
            }
        }
        Ok(out)
    }

    /// The rooms `member` is in.
    pub fn of(&self, member: &str) -> Result<Vec<Room>, String> {
        let mut rooms = self.list()?;
        rooms.retain(|r| r.members.contains_key(member));
        Ok(rooms)
    }

    /// Makes the room; nothing changes if it's there (closed or not).
    pub fn create(&self, name: &str, at: &str) -> Result<(), String> {
        if !is_room_name(name) {
            return Err(format!(
                "bad room name {name:?}: lowercase letters, digits and - : _ . (at most 64)"
            ));
        }
        let _g = self.lock.lock().unwrap();
        if self.load(name)?.is_some() {
            return Ok(());
        }
        self.save(&Room {
            name: name.into(),
            created: at.into(),
            closed: false,
            members: BTreeMap::new(),
        })
    }

    /// Gives `member` these rights, replacing what it had.
    pub fn join(
        &self,
        name: &str,
        member: &str,
        post: &[String],
        read: bool,
        wake: &[String],
    ) -> Result<(), String> {
        check_member(member)?;
        let post = clean(post, "post")?;
        let wake = clean(wake, "wake")?;
        let rights = Rights {
            read: read || !post.is_empty(),
            post,
            wake,
        };
        let _g = self.lock.lock().unwrap();
        let mut room = self.load(name)?.ok_or(format!("no room {name}"))?;
        if room.closed {
            return Err(format!("room {name} is closed"));
        }
        if room.members.get(member) == Some(&rights) {
            return Ok(());
        }
        room.members.insert(member.into(), rights);
        self.save(&room)
    }

    /// Removes `member`; a member that isn't one is no matter.
    pub fn leave(&self, name: &str, member: &str) -> Result<(), String> {
        let _g = self.lock.lock().unwrap();
        let mut room = self.load(name)?.ok_or(format!("no room {name}"))?;
        if room.members.remove(member).is_none() {
            return Ok(());
        }
        self.save(&room)
    }

    /// No more posts. A closed room stays, with its members.
    pub fn close(&self, name: &str) -> Result<(), String> {
        let _g = self.lock.lock().unwrap();
        let mut room = self.load(name)?.ok_or(format!("no room {name}"))?;
        if room.closed {
            return Ok(());
        }
        room.closed = true;
        self.save(&room)
    }
}
