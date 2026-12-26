//! `barre viewer-proxy`: the forced command of the `webapp` SSH user on a
//! host that isn't the home host. It connects to this host's barre viewer
//! socket and copies standard input and output both ways, so one SSH session
//! is one viewer connection, with the viewer protocol over it exactly as over
//! the socket (`viewer`).
//!
//! The proxy adds nothing and parses nothing: what a viewer may ask is what
//! the socket accepts, and the socket stays the one list of that. It exits
//! when the socket closes; input ending only closes the socket's write half,
//! and the replies still arrive.

use std::io;
use std::path::Path;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;

/// Copies `input` to the viewer socket at `socket` and the socket's replies to
/// `output`, until either side closes.
pub async fn proxy(
    socket: &Path,
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> io::Result<()> {
    let stream = UnixStream::connect(socket).await.map_err(|e| {
        io::Error::new(e.kind(), format!("viewer socket {}: {e}", socket.display()))
    })?;
    let (mut from_socket, mut to_socket) = stream.into_split();
    // Input ending half-closes the socket and the replies keep coming until
    // the socket closes (a client that goes ends a `follow`, since barre
    // notices the read side closing). The socket closing ends the session.
    let up = async {
        let r = tokio::io::copy(&mut input, &mut to_socket).await;
        let _ = to_socket.shutdown().await;
        r
    };
    let down = async {
        let r = tokio::io::copy(&mut from_socket, &mut output).await;
        let _ = output.flush().await;
        r
    };
    tokio::pin!(up, down);
    tokio::select! {
        r = &mut up => {
            r?;
            down.await.map(|_| ())
        }
        r = &mut down => r.map(|_| ()),
    }
}
