//! A tool's viewer socket: mime's protocol, one JSON request line, then one
//! reply line, and for `follow` more lines until either side goes.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

/// The longest reply line taken: a full page of mime's record.
const LINE_LIMIT: usize = 64 << 20;
const CONNECT: Duration = Duration::from_secs(5);
const REPLY: Duration = Duration::from_secs(30);

/// A tool and where its viewer socket is.
#[derive(Clone, Debug)]
pub struct Upstream {
    pub tool: &'static str,
    pub path: PathBuf,
}

#[derive(Debug)]
pub enum Error {
    /// The socket isn't there, or nothing answers on it.
    Unavailable(String),
    /// The tool answered `{"ok": false}`.
    Refused(String),
    /// The tool said something that isn't the protocol.
    Protocol(String),
}

/// An open request: its reply was read, more lines may follow. Holds the
/// connection's write half open: mime takes its closing for the client going.
pub struct Lines {
    reader: BufReader<OwnedReadHalf>,
    _write: OwnedWriteHalf,
}

impl Lines {
    pub async fn next(&mut self) -> Result<Option<Value>, Error> {
        match read_line(&mut self.reader).await {
            Ok(None) => Ok(None),
            Ok(Some(line)) => serde_json::from_slice(&line)
                .map(Some)
                .map_err(|e| Error::Protocol(format!("not JSON: {e}"))),
            Err(e) => Err(Error::Protocol(e.to_string())),
        }
    }
}

impl Upstream {
    pub fn new(tool: &'static str, path: impl Into<PathBuf>) -> Upstream {
        Upstream {
            tool,
            path: path.into(),
        }
    }

    /// One request and its one reply; an error unless it's `ok`.
    pub async fn call(&self, req: &Value) -> Result<Value, Error> {
        self.open(req).await.map(|opened| opened.reply)
    }

    /// Sends `req` and reads its reply, which must be `ok`. For a reply that
    /// has more lines, like `follow`: read them with [`Lines::next`].
    pub async fn open(&self, req: &Value) -> Result<Opened, Error> {
        let stream = tokio::time::timeout(CONNECT, UnixStream::connect(&self.path))
            .await
            .map_err(|_| Error::Unavailable(format!("{}: connecting timed out", self.tool)))?
            .map_err(|e| {
                Error::Unavailable(format!(
                    "{}'s viewer socket, {}: {e}",
                    self.tool,
                    self.path.display()
                ))
            })?;
        let (read, mut write) = stream.into_split();
        let mut line = serde_json::to_vec(req).map_err(|e| Error::Protocol(e.to_string()))?;
        line.push(b'\n');
        write
            .write_all(&line)
            .await
            .map_err(|e| Error::Unavailable(format!("{}: {e}", self.tool)))?;
        let mut lines = Lines {
            reader: BufReader::new(read),
            _write: write,
        };
        let reply = tokio::time::timeout(REPLY, lines.next())
            .await
            .map_err(|_| Error::Unavailable(format!("{} didn't answer in time", self.tool)))??
            .ok_or_else(|| Error::Unavailable(format!("{} closed the connection", self.tool)))?;
        if reply["ok"] == true {
            Ok(Opened { reply, lines })
        } else {
            Err(Error::Refused(
                reply["error"].as_str().unwrap_or("it failed").to_string(),
            ))
        }
    }
}

pub struct Opened {
    pub reply: Value,
    pub lines: Lines,
}

async fn read_line(r: &mut BufReader<OwnedReadHalf>) -> io::Result<Option<Vec<u8>>> {
    let mut out = Vec::new();
    loop {
        let buf = r.fill_buf().await?;
        if buf.is_empty() {
            return Ok((!out.is_empty()).then_some(out));
        }
        match buf.iter().position(|b| *b == b'\n') {
            Some(i) => {
                out.extend_from_slice(&buf[..i]);
                r.consume(i + 1);
                return Ok(Some(out));
            }
            None => {
                let n = buf.len();
                out.extend_from_slice(buf);
                r.consume(n);
            }
        }
        if out.len() > LINE_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a line is too long",
            ));
        }
    }
}
