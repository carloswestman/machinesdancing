//! A client of the daemon's socket: what the `jete` command uses, and what
//! other tools can.

use std::io;
use std::path::Path;

use jete_protocol::{self as proto, Call, DaemonOp, Event, ExitStatus, Frame, WindowSize};
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

/// Opens a session. With no daemon, or none this user may use, the error
/// says so.
async fn connect(socket: &Path) -> io::Result<UnixStream> {
    UnixStream::connect(socket)
        .await
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => io::Error::new(
                e.kind(),
                format!(
                    "no jete daemon at {}: is it running? (systemctl status jete)",
                    socket.display()
                ),
            ),
            io::ErrorKind::PermissionDenied => io::Error::new(
                e.kind(),
                format!(
                    "not allowed to use {}: be in the jete group, or use sudo",
                    socket.display()
                ),
            ),
            _ => e,
        })
}

/// Makes a call that gets one reply, and returns it as a `T`.
pub async fn call<T: DeserializeOwned>(socket: &Path, op: DaemonOp) -> io::Result<T> {
    let mut stream = connect(socket).await?;
    proto::write_frame(&mut stream, &Frame::Call(Call::new(op))).await?;
    match proto::read_frame(&mut stream).await? {
        Some(Frame::Reply(value)) => serde_json::from_value(value)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad reply: {e}"))),
        other => Err(crate::agent::unexpected(other, "daemon")),
    }
}

/// Runs an `exec` or `shell` call: copies `stdin` to the process and its
/// output to `stdout` and `stderr`, and returns how it ended. Dropping this
/// future, or the process being killed, ends the process in the guest.
pub async fn session<I, O, E>(
    socket: &Path,
    op: DaemonOp,
    stdin: I,
    stdout: O,
    stderr: E,
    resizes: Option<mpsc::Receiver<WindowSize>>,
) -> io::Result<ExitStatus>
where
    I: AsyncRead + Unpin + Send + 'static,
    O: AsyncWrite + Unpin,
    E: AsyncWrite + Unpin,
{
    let stream = connect(socket).await?;
    crate::agent::session(
        stream,
        Frame::Call(Call::new(op)),
        stdin,
        stdout,
        stderr,
        resizes,
        "daemon",
    )
    .await
}

/// Calls `on_event` for each change, until the daemon goes or it fails.
pub async fn events(
    socket: &Path,
    mut on_event: impl FnMut(Event) -> io::Result<()>,
) -> io::Result<()> {
    let mut stream = connect(socket).await?;
    proto::write_frame(&mut stream, &Frame::Call(Call::new(DaemonOp::Events))).await?;
    loop {
        match proto::read_frame(&mut stream).await? {
            Some(Frame::Event(event)) => on_event(event)?,
            other => return Err(crate::agent::unexpected(other, "daemon")),
        }
    }
}
