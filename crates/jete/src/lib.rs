//! Core library for jete, a fast Firecracker VM manager.

/// Version of the jete crates, shared across the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod agent;
pub mod client;
pub mod daemon;
pub mod images;
pub mod net;
pub mod vm;
