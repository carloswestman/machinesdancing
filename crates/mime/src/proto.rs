//! What clients and the service say to each other: one JSON request per
//! connection, on one line, and one JSON response line back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most a request line from a VM may hold: a full body and its envelope.
pub const VM_LINE_LIMIT: usize = 2 * crate::BODY_LIMIT;
/// The most a request line on the control socket may hold: an attachment's
/// configuration carries its schemas.
pub const CONTROL_LINE_LIMIT: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    /// What the caller may send, to whom, and each type's schema.
    Types {
        /// On the control socket: whom to ask about (default: human).
        #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
        as_: Option<String>,
    },
    Send {
        #[serde(rename = "type")]
        type_: String,
        to: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        refs: Vec<String>,
        body: Value,
        /// On the control socket: `human` (the default) or `system`.
        #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
        as_: Option<String>,
    },
    /// The messages waiting for the caller, after `after` if given, oldest
    /// first. They stay until acknowledged.
    Inbox {
        /// On the control socket: whose (default: human).
        #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
        for_: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    /// Like `Inbox`, but waits until there is at least one.
    Wait {
        #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
        for_: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_s: Option<u64>,
    },
    /// Control only: removes the messages in an inbox up to and including
    /// `upto`.
    Ack {
        #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
        for_: Option<String>,
        upto: String,
    },
    /// Control only, with the VM's listening socket passed alongside.
    Attach { vm: String, config: Config },
    /// Control only: VM `vm` runs on another host `host`, and is reached
    /// through that host's relay. Nothing is passed alongside.
    AttachRemote {
        vm: String,
        host: String,
        config: Config,
    },
    /// Control only.
    Detach { vm: String },
    /// The one request the relay socket takes: a connection for `vm`, from
    /// `host` (the host sshd authenticated, as `mime relay-serve` knows
    /// it). After mime's `{"ok": true}`, the stream carries the VM's own
    /// request and response lines.
    Open { vm: String, host: String },
    /// Control or viewer: the attached VMs.
    Ls,
    /// Control or viewer: the record, after a message id, oldest first, at
    /// most `limit` lines.
    Log {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
    /// Control or viewer: the record after `after`, then each line as it's
    /// recorded, one per line after `{"ok": true}`, until the client goes.
    Follow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
}

/// What a VM may say, given when it's attached: its role, the message types
/// its channels use, with their JSON Schemas, and the channels to and from
/// its role.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub role: String,
    pub types: BTreeMap<String, Value>,
    pub channels: Vec<Channel>,
    /// Types the VM takes no more of, with the reason a send of one is
    /// refused (regisseur closes `note` when the agent's budget is spent).
    /// Attaching again, without it, opens them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub closed: BTreeMap<String, String>,
}

/// Lets messages of `types` go from endpoints of kind `from` to those of
/// kind `to`: a role, `human` or `system`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub from: String,
    pub to: String,
    pub types: Vec<String>,
}

/// A message as mime keeps and delivers it: the envelope mime sets (`id`,
/// `at`, `from`) around what the sender gave.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub id: String,
    pub at: String,
    pub from: String,
    pub to: String,
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(default)]
    pub refs: Vec<String>,
    pub body: Value,
}

/// A successful response carries these fields beside `"ok": true`; a failed
/// one is `{"ok": false, "error": REASON}`.
pub fn ok(fields: Value) -> Value {
    let mut v = serde_json::json!({ "ok": true });
    if let (Value::Object(m), Value::Object(f)) = (&mut v, fields) {
        m.extend(f);
    }
    v
}

pub fn error(reason: impl Into<String>) -> Value {
    serde_json::json!({ "ok": false, "error": reason.into() })
}
