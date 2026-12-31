//! mime, the agent message bus: every message between an agent and the
//! system, the human, or another agent goes through it. It delivers a message
//! only over a channel its configuration declares, checks it against its
//! type's schema, rejects it with a reason the sender can act on, and records
//! it. See docs/design/mime.md.
//!
//! Agents reach it from their VM over vsock, through a per-VM socket that
//! says which VM a connection comes from; the human and the system, on the
//! host, through a Unix socket only root can use. A viewer, such as a web
//! app, through a socket of its own that can read the record and send the
//! human's answers and notes, and nothing else.

pub mod client;
pub mod config;
pub mod fd;
pub mod proto;
pub mod relay;
pub mod rooms;
pub mod serve;
pub mod store;

/// The host port guests connect to (jete-agent has 1024).
pub const PORT: u32 = 1025;

/// Where messages are kept: the record and the inboxes.
pub const STATE_DIR: &str = "/var/lib/mime";

/// Where the service keeps what lasts until reboot: its control socket and
/// each attached VM's configuration.
pub const RUN_DIR: &str = "/run/mime";

/// The control socket, in [`RUN_DIR`].
pub const CONTROL: &str = "control.sock";

/// The viewer socket, in [`RUN_DIR`]: for the group given to `mime serve
/// --viewer-group`.
pub const VIEWER: &str = "viewer.sock";

/// The only types the viewer socket may send, and only as the human.
pub const VIEWER_SENDS: &[&str] = &["answer", "note"];

/// The most a message's body may hold, as JSON.
pub const BODY_LIMIT: usize = 64 * 1024;

/// The relay socket, in [`RUN_DIR`]: for the group given to `mime serve
/// --relay-group`. It takes one operation, opening a connection for a VM
/// attached on the host the caller names.
pub const RELAY: &str = "relay.sock";

/// Where `mime relay` keeps its control socket, per instance: NAME under
/// this, as mime's is under [`RUN_DIR`].
pub const RELAY_RUN_DIR: &str = "/run/mime-relay";

/// The most connections a VM may have open through a relay at once.
pub const RELAY_CONNS_PER_VM: usize = 16;
