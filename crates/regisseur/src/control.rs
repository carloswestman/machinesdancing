//! The control socket: what regisseur is doing, for `regisseur ls` and, at
//! step 8, the web app (docs/design/regisseur.md#watching-it). mime's
//! protocol: one JSON request line per connection, one JSON response line;
//! `follow` then streams events, one line each, until the client goes.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::{broadcast, mpsc, oneshot};

/// A request for the loop, and where its answer goes.
pub type Ask = (Value, oneshot::Sender<Value>);

/// Listens on `path`, readable by regisseur's user only (and root).
pub async fn serve(
    path: &Path,
    asks: mpsc::UnboundedSender<Ask>,
    events: broadcast::Sender<Value>,
) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    loop {
        let (stream, _) = listener.accept().await?;
        let asks = asks.clone();
        let mut events = events.subscribe();
        tokio::spawn(async move {
            let (read, mut write) = stream.into_split();
            let mut line = String::new();
            let mut read = tokio::io::BufReader::new(read);
            if read.read_line(&mut line).await.is_err() {
                return;
            }
            let req: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(e) => {
                    let _ = reply(
                        &mut write,
                        &json!({"ok": false, "error": format!("not JSON: {e}")}),
                    )
                    .await;
                    return;
                }
            };
            if req["op"] == "follow" {
                if reply(&mut write, &json!({"ok": true})).await.is_err() {
                    return;
                }
                loop {
                    match events.recv().await {
                        Ok(e) => {
                            if reply(&mut write, &e).await.is_err() {
                                return;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(n)) => {
                            let _ =
                                reply(&mut write, &json!({"event": "lagged", "missed": n})).await;
                        }
                        Err(_) => return,
                    }
                }
            }
            let (tx, rx) = oneshot::channel();
            if asks.send((req, tx)).is_err() {
                return;
            }
            if let Ok(answer) = rx.await {
                let _ = reply(&mut write, &answer).await;
            }
        });
    }
}

async fn reply(w: &mut (impl AsyncWriteExt + Unpin), v: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    w.write_all(&line).await
}

fn connect(socket: &Path, req: &Value) -> io::Result<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(socket).map_err(|e| {
        let hint = match e.kind() {
            io::ErrorKind::PermissionDenied => "; it's for root and regisseur (sudo)",
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => "; is regisseur running?",
            _ => "",
        };
        io::Error::new(e.kind(), format!("{}: {e}{hint}", socket.display()))
    })?;
    let mut line = serde_json::to_vec(req)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    Ok(BufReader::new(stream))
}

/// One request, and its answer, or its error as an Err.
pub fn request(socket: &Path, req: &Value) -> io::Result<Value> {
    let mut r = connect(socket, req)?;
    let mut line = String::new();
    r.read_line(&mut line)?;
    let v: Value = serde_json::from_str(&line)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad answer: {e}")))?;
    if v["ok"] == true {
        Ok(v)
    } else {
        Err(io::Error::other(
            v["error"].as_str().unwrap_or("failed").to_string(),
        ))
    }
}

/// Prints events as they come, one JSON line each.
pub fn follow(socket: &Path) -> io::Result<()> {
    let r = connect(socket, &json!({"op": "follow"}))?;
    let mut out = io::stdout().lock();
    for (i, line) in r.lines().enumerate() {
        let line = line?;
        if i > 0 {
            writeln!(out, "{line}")?;
            out.flush()?;
        }
    }
    Ok(())
}
