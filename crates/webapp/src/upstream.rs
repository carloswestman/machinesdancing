//! A tool's viewer socket: mime's protocol, one JSON request line, then one
//! reply line, and for `follow` more lines until either side goes.

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::process::{Child, ChildStderr, ChildStdin, Command};

/// The longest reply line taken: a full page of mime's record.
const LINE_LIMIT: usize = 64 << 20;
const CONNECT: Duration = Duration::from_secs(5);
const REPLY: Duration = Duration::from_secs(30);
/// How long `ssh` tries to connect, and how long a silent link lives: a dead
/// one ends the session, so a `follow` over it ends and is asked again.
const SSH_CONNECT: u64 = 5;
const SSH_ALIVE: u64 = 5;

/// The field a line from a pool host gets, with the host's name, when the
/// pool has more than one host. Not `host`: a barre line's own `host` is the
/// name the VM asked for.
pub const HOST_FIELD: &str = "pool_host";

/// How a remote host's barre viewer is reached: `ssh -T DEST`, as the
/// `webapp` user there, whose forced command is `barre viewer-proxy`. The
/// session's standard input and output are the viewer protocol, exactly as
/// over the socket. One session per connection (a `follow` keeps its own),
/// all over one multiplexed connection per host when `control_dir` is set
/// (`ControlMaster=auto`, as regisseur does): a request then costs a channel,
/// not a handshake, and a counted window's many pages stay quick. A dead link
/// ends through `ServerAliveInterval`, and a stale control socket is replaced.
#[derive(Clone, Debug)]
pub struct Ssh {
    pub program: String,
    /// `user@host`, or `ssh://user@host:port`.
    pub dest: String,
    /// The private key, and the pinned host keys (no trust on first use).
    pub key: Option<PathBuf>,
    pub known_hosts: Option<PathBuf>,
    /// Where the multiplexed connection's socket goes: the service's run directory.
    pub control_dir: Option<PathBuf>,
}

impl Ssh {
    fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.arg("-T");
        // Nothing from the user's ssh configuration, and no shared connection.
        c.args(["-F", "/dev/null"]);
        let mut o = |s: String| {
            c.args(["-o", &s]);
        };
        o("BatchMode=yes".into());
        match &self.control_dir {
            Some(d) => {
                o("ControlMaster=auto".into());
                o(format!("ControlPath={}/ssh-%C", d.display()));
                o("ControlPersist=60".into());
            }
            None => {
                o("ControlMaster=no".into());
                o("ControlPath=none".into());
            }
        }
        o(format!("ConnectTimeout={SSH_CONNECT}"));
        o(format!("ServerAliveInterval={SSH_ALIVE}"));
        o("ServerAliveCountMax=3".into());
        if let Some(k) = &self.known_hosts {
            o(format!("UserKnownHostsFile={}", k.display()));
            o("GlobalKnownHostsFile=/dev/null".into());
            o("StrictHostKeyChecking=yes".into());
        }
        if let Some(k) = &self.key {
            o("IdentitiesOnly=yes".into());
            c.arg("-i").arg(k);
        }
        c.arg(&self.dest);
        c
    }
}

/// Whether a tool could be reached at its last try, shared by every clone
/// of its [`Upstream`].
#[derive(Debug, Default)]
pub struct Health {
    down: Mutex<Option<(i64, String)>>,
}

impl Health {
    fn up(&self) {
        *self.down.lock().unwrap() = None;
    }

    fn down(&self, error: &str) {
        let mut d = self.down.lock().unwrap();
        if d.is_none() {
            *d = Some((now_ms(), error.to_string()));
        }
    }

    /// When it went unreachable (ms) and why, if it is.
    pub fn unreachable(&self) -> Option<(i64, String)> {
        self.down.lock().unwrap().clone()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[derive(Clone, Debug)]
enum Way {
    Socket(PathBuf),
    Ssh(Ssh),
}

/// A tool and where its viewer socket is.
#[derive(Clone, Debug)]
pub struct Upstream {
    pub tool: &'static str,
    way: Way,
    /// The pool host this is barre of, to tag its lines with.
    tag: Option<String>,
    pub health: Arc<Health>,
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

/// What a connection holds open: the socket's write half, or the `ssh`
/// session (killed when dropped). mime takes the write half closing for the
/// client going; the remote barre's proxy takes the session's standard input
/// closing the same way.
#[allow(dead_code)]
enum Hold {
    Socket(OwnedWriteHalf),
    Ssh(Box<Child>, ChildStdin),
}

/// An open request: its reply was read, more lines may follow.
pub struct Lines {
    reader: Reader,
    _hold: Hold,
    stderr: Option<ChildStderr>,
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

    /// What `ssh` said on its standard error, for the reason a session
    /// ended without a reply.
    async fn said(&mut self) -> Option<String> {
        let mut err = self.stderr.take()?;
        let mut buf = vec![0u8; 512];
        let n = tokio::time::timeout(Duration::from_secs(1), err.read(&mut buf))
            .await
            .ok()?
            .ok()?;
        let text = String::from_utf8_lossy(&buf[..n]);
        let text = text.trim();
        (!text.is_empty()).then(|| text.lines().last().unwrap_or(text).to_string())
    }
}

impl Upstream {
    pub fn new(tool: &'static str, path: impl Into<PathBuf>) -> Upstream {
        Upstream {
            tool,
            way: Way::Socket(path.into()),
            tag: None,
            health: Arc::default(),
        }
    }

    /// `tool`'s viewer on another host, through `ssh`.
    pub fn over_ssh(tool: &'static str, ssh: Ssh) -> Upstream {
        Upstream {
            tool,
            way: Way::Ssh(ssh),
            tag: None,
            health: Arc::default(),
        }
    }

    /// Whether it is another host's, over SSH.
    pub fn is_remote(&self) -> bool {
        matches!(self.way, Way::Ssh(_))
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
        let (reader, hold, stderr): (Box<dyn AsyncRead + Send + Unpin>, _, _) = match &self.way {
            Way::Socket(path) => {
                let stream = tokio::time::timeout(CONNECT, UnixStream::connect(path))
                    .await
                    .map_err(|_| {
                        Error::Unavailable(format!("{}: connecting timed out", self.tool))
                    })?
                    .map_err(|e| {
                        Error::Unavailable(format!(
                            "{}'s viewer socket, {}: {e}",
                            self.tool,
                            path.display()
                        ))
                    })?;
                let (read, write) = stream.into_split();
                (Box::new(read), Hold::Socket(write), None)
            }
            Way::Ssh(ssh) => {
                let mut child = ssh
                    .command()
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn()
                    .map_err(|e| {
                        Error::Unavailable(format!("{}: {}: {e}", self.tool, ssh.program))
                    })?;
                let (stdin, stdout, stderr) = (
                    child.stdin.take().unwrap(),
                    child.stdout.take().unwrap(),
                    child.stderr.take(),
                );
                (Box::new(stdout), Hold::Ssh(Box::new(child), stdin), stderr)
            }
        };
        Ok(Lines {
            reader: BufReader::new(reader),
            _hold: hold,
            stderr,
            tag: self.tag.clone(),
            health: self.health.clone(),
        })
    }

    async fn open_untracked(&self, req: &Value) -> Result<Opened, Error> {
        let mut lines = self.connect().await?;
        let mut line = serde_json::to_vec(req).map_err(|e| Error::Protocol(e.to_string()))?;
        line.push(b'\n');
        let sent = match &mut lines._hold {
            Hold::Socket(w) => w.write_all(&line).await,
            Hold::Ssh(_, w) => w.write_all(&line).await,
        };
        if let Err(e) = sent {
            let said = lines.said().await;
            return Err(Error::Unavailable(format!(
                "{}: {}",
                self.tool,
                said.unwrap_or_else(|| e.to_string())
            )));
        }
        let reply = tokio::time::timeout(REPLY, lines.next())
            .await
            .map_err(|_| Error::Unavailable(format!("{} didn't answer in time", self.tool)))??;
        let Some(mut reply) = reply else {
            let said = lines.said().await;
            return Err(Error::Unavailable(match said {
                Some(s) => format!("{}: {s}", self.tool),
                None => format!("{} closed the connection", self.tool),
            }));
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
