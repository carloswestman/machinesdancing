//! A tool's viewer socket: mime's protocol, one JSON request line, then one
//! reply line, and for `follow` more lines until either side goes.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;

/// The longest reply line taken: a full page of mime's record.
const LINE_LIMIT: usize = 64 << 20;
const CONNECT: Duration = Duration::from_secs(5);
const REPLY: Duration = Duration::from_secs(30);
/// The field a line from a pool host gets, with the host's name, when the
/// pool has more than one host. Not `host`: a barre line's own `host` is the
/// name the VM asked for.
pub const HOST_FIELD: &str = "pool_host";

/// Whether a tool could be reached at its last try, shared by every clone
/// of its [`Upstream`].
#[derive(Debug)]
pub struct Health {
    down: tokio::sync::watch::Sender<Option<(i64, String)>>,
}

impl Default for Health {
    fn default() -> Health {
        Health {
            down: tokio::sync::watch::channel(None).0,
        }
    }
}

impl Health {
    fn up(&self) {
        self.down.send_if_modified(|d| d.take().is_some());
    }

    fn down(&self, error: &str) {
        self.down.send_if_modified(|d| {
            if d.is_none() {
                *d = Some((now_ms(), error.to_string()));
                true
            } else {
                false
            }
        });
    }

    /// When it went unreachable (ms) and why, if it is.
    pub fn unreachable(&self) -> Option<(i64, String)> {
        self.down.borrow().clone()
    }

    /// A receiver that wakes when it goes unreachable or comes back.
    pub fn watch(&self) -> tokio::sync::watch::Receiver<Option<(i64, String)>> {
        self.down.subscribe()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// A tool and where its viewer socket is.
#[derive(Clone, Debug)]
pub struct Upstream {
    pub tool: &'static str,
    path: PathBuf,
    /// Whether it is another host's, through a forwarder (its ssh is the
    /// slow part of reaching it, so a sick one is asked less often).
    remote: bool,
    /// The pool host this is barre of, to tag its lines with.
    tag: Option<String>,
    pub health: Arc<Health>,
    /// How long a reply may take.
    reply: Duration,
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

type Reader = BufReader<Box<dyn AsyncRead + Send + Unpin>>;

/// An open request: its reply was read, more lines may follow.
pub struct Lines {
    reader: Reader,
    /// The socket's write half: mime takes it closing for the client going.
    write: OwnedWriteHalf,
    tag: Option<String>,
    health: Arc<Health>,
}

impl Lines {
    pub async fn next(&mut self) -> Result<Option<Value>, Error> {
        match read_line(&mut self.reader).await {
            Ok(None) => {
                self.health.down("the connection closed");
                Ok(None)
            }
            Ok(Some(line)) => {
                self.health.up();
                let mut v: Value = serde_json::from_slice(&line)
                    .map_err(|e| Error::Protocol(format!("not JSON: {e}")))?;
                if let Some(t) = &self.tag
                    && v.get("ok").is_none()
                {
                    v[HOST_FIELD] = Value::String(t.clone());
                }
                Ok(Some(v))
            }
            Err(e) => {
                self.health.down(&e.to_string());
                Err(Error::Protocol(e.to_string()))
            }
        }
    }
}

impl Upstream {
    pub fn new(tool: &'static str, path: impl Into<PathBuf>) -> Upstream {
        Upstream {
            tool,
            path: path.into(),
            remote: false,
            tag: None,
            health: Arc::default(),
            reply: REPLY,
        }
    }

    /// The same, waiting `reply` for an answer rather than the usual.
    pub fn with_reply_timeout(mut self, reply: Duration) -> Upstream {
        self.reply = reply;
        self
    }

    /// `tool`'s viewer on another host: a socket too, the forwarder's
    /// (`barre-remote@.socket`), whose ssh runs when it is connected to.
    pub fn remote(tool: &'static str, path: impl Into<PathBuf>) -> Upstream {
        Upstream {
            remote: true,
            ..Upstream::new(tool, path)
        }
    }

    /// Whether it is another host's.
    pub fn is_remote(&self) -> bool {
        self.remote
    }

    /// The same, its lines tagged `pool_host: name`.
    pub fn tagged(mut self, name: &str) -> Upstream {
        self.tag = Some(name.to_string());
        self
    }

    /// One request and its one reply; an error unless it's `ok`.
    pub async fn call(&self, req: &Value) -> Result<Value, Error> {
        self.open(req).await.map(|opened| opened.reply)
    }

    /// Sends `req` and reads its reply, which must be `ok`. For a reply that
    /// has more lines, like `follow`: read them with [`Lines::next`].
    pub async fn open(&self, req: &Value) -> Result<Opened, Error> {
        let r = self.open_untracked(req).await;
        match &r {
            Ok(_) | Err(Error::Refused(_)) => self.health.up(),
            Err(Error::Unavailable(m) | Error::Protocol(m)) => self.health.down(m),
        }
        r
    }

    async fn connect(&self) -> Result<Lines, Error> {
        let path = &self.path;
        let stream = tokio::time::timeout(CONNECT, UnixStream::connect(path))
            .await
            .map_err(|_| Error::Unavailable(format!("{}: connecting timed out", self.tool)))?
            .map_err(|e| {
                Error::Unavailable(format!(
                    "{}'s viewer socket, {}: {e}",
                    self.tool,
                    path.display()
                ))
            })?;
        let (read, write) = stream.into_split();
        Ok(Lines {
            reader: BufReader::new(Box::new(read)),
            write,
            tag: self.tag.clone(),
            health: self.health.clone(),
        })
    }

    async fn open_untracked(&self, req: &Value) -> Result<Opened, Error> {
        let mut lines = self.connect().await?;
        let mut line = serde_json::to_vec(req).map_err(|e| Error::Protocol(e.to_string()))?;
        line.push(b'\n');
        if let Err(e) = lines.write.write_all(&line).await {
            return Err(Error::Unavailable(format!("{}: {e}", self.tool)));
        }
        let reply = tokio::time::timeout(self.reply, lines.next())
            .await
            .map_err(|_| Error::Unavailable(format!("{} didn't answer in time", self.tool)))??;
        let Some(mut reply) = reply else {
            // Over a forwarder this is its ssh failing: the reason is in its journal.
            return Err(Error::Unavailable(format!(
                "{} closed the connection",
                self.tool
            )));
        };
        if reply["ok"] == true {
            if self.tag.is_some()
                && let Some(items) = reply["lines"].as_array_mut()
            {
                for l in items {
                    l[HOST_FIELD] = Value::String(self.tag.clone().unwrap());
                }
            }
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

async fn read_line(r: &mut Reader) -> io::Result<Option<Vec<u8>>> {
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
