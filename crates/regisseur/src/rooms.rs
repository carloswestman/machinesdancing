//! Ticket rooms (docs/design/rooms.md): the instance's templates, their
//! checks, and who is in a ticket's room. regisseur decides membership; mime
//! holds the rooms and enforces the rights. The calls are in `serve`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::instance::{BUILTIN, Instance, RESERVED_ROLES};

/// The `who` words that aren't a role's name.
pub const WORDS: &[&str] = &["agent", "human", "proposer", "follower"];

/// A room template, `[[mime.rooms]]`: for the tickets of some roles, who is in
/// each ticket's room.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Template {
    #[serde(rename = "for")]
    pub roles: Vec<String>,
    #[serde(default)]
    pub members: Vec<Member>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub who: String,
    #[serde(default)]
    pub post: Vec<String>,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub wake: Vec<String>,
}

/// What a member may do, as mime holds it: `read` is true whenever `post` isn't empty.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Rights {
    #[serde(default)]
    pub post: BTreeSet<String>,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub wake: BTreeSet<String>,
}

impl Rights {
    fn of(m: &Member) -> Rights {
        let mut r = Rights {
            post: m.post.iter().cloned().collect(),
            read: m.read,
            wake: m.wake.iter().cloned().collect(),
        };
        r.normalize();
        r
    }

    pub fn normalize(&mut self) {
        self.read |= !self.post.is_empty();
    }

    pub fn merge(&mut self, o: Rights) {
        self.post.extend(o.post);
        self.read |= o.read;
        self.wake.extend(o.wake);
        self.normalize();
    }

    /// The arguments of `mime room join NAME MEMBER`.
    pub fn join_args(&self) -> Vec<String> {
        let mut a = vec![];
        if !self.post.is_empty() {
            a.extend(["--post".into(), join(&self.post)]);
        }
        if self.read {
            a.push("--read".into());
        }
        if !self.wake.is_empty() {
            a.extend(["--wake".into(), join(&self.wake)]);
        }
        a
    }
}

fn join(s: &BTreeSet<String>) -> String {
    s.iter().cloned().collect::<Vec<_>>().join(",")
}

impl Instance {
    /// The room templates, as loaded.
    pub fn room_templates(&self) -> &[Template] {
        self.mime.as_ref().map_or(&[], |m| &m.rooms)
    }

    /// The template for the tickets of `role`.
    pub fn room_template(&self, role: &str) -> Option<&Template> {
        self.room_templates()
            .iter()
            .find(|t| t.roles.iter().any(|r| r == role))
    }
}

/// Everything wrong with the templates, each with its reason.
pub fn problems(inst: &Instance) -> Vec<String> {
    let mut out = vec![];
    let Some(mime) = &inst.mime else {
        return out;
    };
    let known = |t: &str| BUILTIN.iter().any(|(b, _)| *b == t) || mime.types.contains_key(t);
    let mut claimed: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, t) in mime.rooms.iter().enumerate() {
        let n = i + 1;
        if t.roles.is_empty() {
            out.push(format!("room template {n}: `for` names no role"));
        }
        for r in &t.roles {
            if !inst.roles.contains_key(r) {
                out.push(format!(
                    "room template {n}: `for` names {r}, which is not a role"
                ));
            } else if let Some(first) = claimed.insert(r, n)
                && first != n
            {
                out.push(format!(
                    "role {r} is in the `for` of room templates {first} and {n}: a role is in at most one"
                ));
            }
        }
        let mut seen = BTreeSet::new();
        for m in &t.members {
            let who = m.who.as_str();
            if who == "system" {
                out.push(format!(
                    "room template {n}: system can't be a member (it speaks by direct message)"
                ));
            } else if !WORDS.contains(&who)
                && !(inst.roles.contains_key(who) && !RESERVED_ROLES.contains(&who))
            {
                out.push(format!(
                    "room template {n}: who = {who} is neither a role nor one of {}",
                    WORDS.join(", ")
                ));
            } else if !seen.insert(who) {
                out.push(format!("room template {n}: {who} is a member twice"));
            }
            for (what, types) in [("post", &m.post), ("wake", &m.wake)] {
                for ty in types {
                    if !known(ty) {
                        out.push(format!(
                            "room template {n}: {who}'s {what} has {ty}, which is neither a platform type nor defined in [mime.types]"
                        ));
                    }
                }
            }
        }
    }
    out
}

/// What the members of a template named by one of `who` may do, together.
pub fn rights_of(t: &Template, who: &[&str]) -> Rights {
    let mut r = Rights::default();
    for m in t.members.iter().filter(|m| who.contains(&m.who.as_str())) {
        r.merge(Rights::of(m));
    }
    r
}

/// Whether any template has a `follower` member: whether following has an effect.
pub fn has_follower(inst: &Instance) -> bool {
    inst.room_templates()
        .iter()
        .any(|t| t.members.iter().any(|m| m.who == "follower"))
}

/// `regisseur check`'s warning for a ticket of `role` with followers: its
/// template has no `follower` member, so they have no effect.
pub fn follower_warning(
    inst: &Instance,
    role: &str,
    ticket: &str,
    followers: &[String],
) -> Option<String> {
    if followers.is_empty()
        || inst
            .room_template(role)
            .is_some_and(|t| t.members.iter().any(|m| m.who == "follower"))
    {
        return None;
    }
    Some(format!(
        "{ticket} has followers ({}), but the room template for {role} has no `follower` member: they have no effect there",
        followers.join(", ")
    ))
}

/// The facts of a ticket's room that aren't in the template.
#[derive(Default)]
pub struct Facts {
    /// The members that are the ticket's agents (`role:vm`).
    pub agents: Vec<String>,
    /// The proposer, if it is an agent that is active and alive.
    pub proposer: Option<String>,
    /// The followers: the running agents of the ticket's follower lead tickets.
    pub followers: Vec<String>,
    /// For each role the template names: its active agents.
    pub roles: BTreeMap<String, Vec<String>>,
}

/// Who is in the room, with which rights. An endpoint named twice has both.
pub fn members(t: &Template, f: &Facts) -> BTreeMap<String, Rights> {
    let mut out: BTreeMap<String, Rights> = BTreeMap::new();
    for m in &t.members {
        let who: Vec<String> = match m.who.as_str() {
            "agent" => f.agents.clone(),
            "human" => vec!["human".into()],
            "proposer" => f.proposer.iter().cloned().collect(),
            "follower" => f.followers.clone(),
            role => f.roles.get(role).cloned().unwrap_or_default(),
        };
        for w in who {
            out.entry(w).or_default().merge(Rights::of(m));
        }
    }
    out
}

/// A room as `mime room ls` says it.
pub struct Listed {
    pub closed: bool,
    pub members: BTreeMap<String, Rights>,
}

/// `mime room ls`'s output: the rooms by name.
pub fn parse_ls(text: &str) -> Result<BTreeMap<String, Listed>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("mime room ls: {e}"))?;
    let mut out = BTreeMap::new();
    for r in v["rooms"].as_array().ok_or("mime room ls: no rooms")? {
        let name = r["name"]
            .as_str()
            .ok_or("mime room ls: a room has no name")?;
        let mut members = BTreeMap::new();
        for (m, rights) in r["members"].as_object().into_iter().flatten() {
            let mut rights: Rights = serde_json::from_value(rights.clone())
                .map_err(|e| format!("mime room ls: {name}: {m}: {e}"))?;
            rights.normalize();
            members.insert(m.clone(), rights);
        }
        out.insert(
            name.to_string(),
            Listed {
                closed: r["closed"].as_bool().unwrap_or(false),
                members,
            },
        );
    }
    Ok(out)
}
