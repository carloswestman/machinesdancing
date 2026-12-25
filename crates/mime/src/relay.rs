//! The mime relay: how a VM on a host without its instance's mime reaches it.
//!
//! On the VM's host, `mime relay` takes the VM's connections (on the socket
//! `mime attach --relay` binds) and carries them, as frames, over one SSH
//! link to the home host. There `mime relay-serve` (the forced command of the
//! host's key) opens a connection on the instance's relay socket for each,
//! naming its own fixed host. Frames are newline-delimited JSON:
//! `open(conn, vm)`, `data(conn, line)` and `close(conn)`, each way.
//! A connection is one VM request line and one response line, as over vsock.

use std::collections::HashMap;
use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

use crate::proto::{self, Request};
use crate::{config, fd, serve};

/// The most a frame may hold going to the home host: a request line,
/// escaped, and the frame around it.
const UP_FRAME_LIMIT: usize = 4 * proto::VM_LINE_LIMIT + 1024;
/// The most a frame coming back may hold: a response, such as an inbox.
const DOWN_FRAME_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Frame {
    Open { conn: u64, vm: String },
    Data { conn: u64, line: String },
    Close { conn: u64 },
}

/// Reads a line of at most `limit` bytes, without its newline. `None` at the
/// end of the stream; an error if the line is longer.
async fn read_line(
    r: &mut (impl AsyncBufReadExt + Unpin),
    limit: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let buf = r.fill_buf().await?;
        if buf.is_empty() {
            return if line.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => {
                line.extend_from_slice(&buf[..i]);
                r.consume(i + 1);
                return Ok(Some(line));
            }
            None => {
                let n = buf.len();
                line.extend_from_slice(buf);
                r.consume(n);
            }
        }
        if line.len() > limit {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
        }
    }
}

async fn write_frame(w: &mut (impl AsyncWrite + Unpin), f: &Frame) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(f)?;
    bytes.push(b'\n');
    w.write_all(&bytes).await?;
    w.flush().await
}

fn too_long() -> String {
    proto::error(format!(
        "bad request: request too long (the most is {} bytes)",
        proto::VM_LINE_LIMIT
    ))
    .to_string()
}

// ---- relay-serve, on the home host ----

/// The most connections open at once, over all VMs: a host may name any
/// VM id, so the per-VM cap alone doesn't bound them.
const SERVE_CONNS_TOTAL: usize = 256;

struct ServeConn {
    vm: String,
    /// Whether its one request line has come.
    sent: bool,
    /// Lines for the connection to mime.
    tx: mpsc::UnboundedSender<String>,
    task: tokio::task::AbortHandle,
}

type ServeConns = Arc<Mutex<HashMap<u64, ServeConn>>>;

/// Ends every connection when `relay_serve` does, however it ends.
struct EndAll(ServeConns);

impl Drop for EndAll {
    fn drop(&mut self) {
        for (_, c) in self.0.lock().unwrap().drain() {
            c.task.abort();
        }
    }
}

/// Serves the frames on `input` and `output`, as host `host`, by opening a
/// connection on `socket` (the instance's relay socket) per `open`. Returns
/// when `input` ends, closing every connection.
pub async fn relay_serve(
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite + Unpin + Send + 'static,
    socket: PathBuf,
    host: String,
) -> io::Result<()> {
    let (out, mut out_rx) = mpsc::channel::<Frame>(256);
    let writer = tokio::spawn(async move {
        let mut output = output;
        while let Some(f) = out_rx.recv().await {
            if write_frame(&mut output, &f).await.is_err() {
                break;
            }
        }
    });
    let conns: ServeConns = Arc::default();
    let _end = EndAll(conns.clone());
    let mut input = BufReader::new(input);
    let result = loop {
        let line = match read_line(&mut input, UP_FRAME_LIMIT).await {
            Ok(Some(l)) => l,
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        };
        let frame: Frame = match serde_json::from_slice(&line) {
            Ok(f) => f,
            Err(e) => break Err(io::Error::new(io::ErrorKind::InvalidData, e)),
        };
        match frame {
            Frame::Open { conn, vm } => {
                let refuse = |why: String| {
                    let out = out.clone();
                    async move {
                        let line = proto::error(why).to_string();
                        let _ = out.send(Frame::Data { conn, line }).await;
                        let _ = out.send(Frame::Close { conn }).await;
                    }
                };
                let (full, total, dup) = {
                    let c = conns.lock().unwrap();
                    (
                        c.values().filter(|c| c.vm == vm).count() >= crate::RELAY_CONNS_PER_VM,
                        c.len() >= SERVE_CONNS_TOTAL,
                        c.contains_key(&conn),
                    )
                };
                if dup {
                    break Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("conn {conn} is already open"),
                    ));
                }
                if !config::is_vm_id(&vm) {
                    refuse(format!("bad VM id {vm:?}")).await;
                    continue;
                }
                if total {
                    refuse(format!(
                        "{SERVE_CONNS_TOTAL} connections are open; the most is {SERVE_CONNS_TOTAL}"
                    ))
                    .await;
                    continue;
                }
                if full {
                    refuse(format!(
                        "{vm} has {} connections open; the most is {}",
                        crate::RELAY_CONNS_PER_VM,
                        crate::RELAY_CONNS_PER_VM
                    ))
                    .await;
                    continue;
                }
                let (tx, rx) = mpsc::unbounded_channel();
                let task = {
                    let (conns, out, socket, host, vm) = (
                        conns.clone(),
                        out.clone(),
                        socket.clone(),
                        host.clone(),
                        vm.clone(),
                    );
                    tokio::spawn(async move {
                        serve_conn(conn, &vm, &socket, &host, rx, &out).await;
                        conns.lock().unwrap().remove(&conn);
                        let _ = out.send(Frame::Close { conn }).await;
                    })
                    .abort_handle()
                };
                conns.lock().unwrap().insert(
                    conn,
                    ServeConn {
                        vm,
                        sent: false,
                        tx,
                        task,
                    },
                );
            }
            Frame::Data { conn, line } => {
                // A connection is one request line, no longer than a VM's
                // may be: a second, or a longer one, ends it.
                let verdict = {
                    let mut c = conns.lock().unwrap();
                    match c.get_mut(&conn) {
                        None => None,
                        Some(_) if line.len() > proto::VM_LINE_LIMIT => {
                            Some((c.remove(&conn).map(|e| e.task), too_long()))
                        }
                        Some(e) if e.sent => Some((
                            c.remove(&conn).map(|e| e.task),
                            proto::error("bad request: one request per connection").to_string(),
                        )),
                        Some(e) => {
                            e.sent = true;
                            let _ = e.tx.send(line.clone());
                            None
                        }
                    }
                };
                if let Some((task, why)) = verdict {
                    if let Some(t) = task {
                        t.abort();
                    }
                    let _ = out.send(Frame::Data { conn, line: why }).await;
                    let _ = out.send(Frame::Close { conn }).await;
                }
            }
            Frame::Close { conn } => {
                if let Some(c) = conns.lock().unwrap().remove(&conn) {
                    c.task.abort();
                }
            }
        }
    };
    drop(_end);
    drop(out);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
    result
}

/// One connection to mime: opens it for `vm` as `host`, passes the request
/// lines in `rx`, and returns the response lines as data frames, until mime
/// closes it. A refusal comes back as the response.
async fn serve_conn(
    conn: u64,
    vm: &str,
    socket: &Path,
    host: &str,
    mut rx: mpsc::UnboundedReceiver<String>,
    out: &mpsc::Sender<Frame>,
) {
    let fail = |why: String| async move {
        let line = proto::error(why).to_string();
        let _ = out.send(Frame::Data { conn, line }).await;
    };
    let stream = match UnixStream::connect(socket).await {
        Ok(s) => s,
        Err(e) => return fail(format!("can't reach the bus: {e}")).await,
    };
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read);
    let open = serde_json::to_vec(&Request::Open {
        vm: vm.into(),
        host: host.into(),
    })
    .unwrap_or_default();
    if write.write_all(&open).await.is_err() || write.write_all(b"\n").await.is_err() {
        return fail("can't reach the bus".into()).await;
    }
    match read_line(&mut read, DOWN_FRAME_LIMIT).await {
        Ok(Some(ack)) => {
            let ok = serde_json::from_slice::<serde_json::Value>(&ack)
                .is_ok_and(|v| v["ok"] == json!(true));
            if !ok {
                let line = String::from_utf8_lossy(&ack).into_owned();
                let _ = out.send(Frame::Data { conn, line }).await;
                return;
            }
        }
        _ => return fail("the bus closed the connection".into()).await,
    }
    loop {
        tokio::select! {
            line = rx.recv() => match line {
                Some(line) => {
                    let mut bytes = line.into_bytes();
                    bytes.push(b'\n');
                    if write.write_all(&bytes).await.is_err() {
                        return;
                    }
                }
                // The frames' side is gone: the connection with it.
                None => return,
            },
            line = read_line(&mut read, DOWN_FRAME_LIMIT) => match line {
                Ok(Some(l)) => {
                    let line = String::from_utf8_lossy(&l).into_owned();
                    if out.send(Frame::Data { conn, line }).await.is_err() {
                        return;
                    }
                }
                _ => return,
            },
        }
    }
}

// ---- relay, on the VM's host ----

/// A link's two ends, and whatever keeps it alive (ssh's process, killed
/// when the link is dropped).
pub struct Transport {
    pub read: Box<dyn AsyncRead + Send + Unpin>,
    pub write: Box<dyn AsyncWrite + Send + Unpin>,
    pub guard: Box<dyn Send>,
}

/// Makes a link, in place of running ssh: for tests, which stand a stream in
/// for the SSH connection.
pub type Connect = Arc<
    dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<Transport>> + Send>>
        + Send
        + Sync,
>;

pub struct Options {
    /// How to make a link, if not by running `ssh`.
    pub connect: Option<Connect>,
    /// The instance's name.
    pub instance: String,
    /// The SSH destination, `mime-relay@home`.
    pub to: String,
    /// The relay's private key.
    pub key: Option<PathBuf>,
    /// The ssh program.
    pub ssh: String,
    /// Options for ssh, each as `-o` takes it.
    pub ssh_options: Vec<String>,
    /// The directory of the control socket.
    pub run: PathBuf,
}

/// The current link to the home host: the frames to send, and the open
/// connections' response channels. Dropping the connections' channels
/// drops the connections.
struct Link {
    out: mpsc::Sender<Frame>,
    conns: Mutex<HashMap<u64, mpsc::UnboundedSender<String>>>,
}

#[derive(Default)]
struct State {
    link: Mutex<Option<Arc<Link>>>,
    next: AtomicU64,
    /// Open connections, by VM.
    open: Mutex<HashMap<String, usize>>,
    /// The VMs' listeners' tasks.
    vms: Mutex<HashMap<String, tokio::task::AbortHandle>>,
}

/// Runs the relay until it fails: its control socket, the VMs' listeners
/// systemd kept, and the link.
pub async fn relay(opts: Options) -> io::Result<()> {
    let state = Arc::new(State::default());
    for (name, fd) in fd::from_systemd() {
        if !config::is_vm_id(&name) {
            let _ = fd::unstore(&name);
            continue;
        }
        match listen(&state, &name, fd) {
            Ok(()) => eprintln!("mime relay: {name} attached again"),
            Err(e) => {
                eprintln!("mime relay: couldn't attach {name} again: {e}");
                let _ = fd::unstore(&name);
            }
        }
    }
    std::fs::create_dir_all(&opts.run)?;
    let control = opts.run.join(crate::CONTROL);
    match std::fs::remove_file(&control) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&control)?;
    std::fs::set_permissions(
        &control,
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )?;
    {
        let state = state.clone();
        tokio::spawn(async move { links(&state, &opts).await });
    }
    fd::notify("READY=1", None)?;
    eprintln!("mime relay listening on {}", control.display());
    loop {
        let (stream, _) = listener.accept().await?;
        let state = state.clone();
        tokio::spawn(async move { control_connection(&state, stream).await });
    }
}

/// Listens for a VM's connections on `listener`.
fn listen(state: &Arc<State>, vm: &str, listener: std::os::fd::OwnedFd) -> io::Result<()> {
    let std = std::os::unix::net::UnixListener::from(listener);
    std.set_nonblocking(true)?;
    let listener = UnixListener::from_std(std)?;
    let (st, id) = (state.clone(), vm.to_string());
    let task = tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let (st, id) = (st.clone(), id.clone());
                    tokio::spawn(async move { vm_connection(&st, &id, stream).await });
                }
                Err(e) => {
                    eprintln!("mime relay: {id}: accept: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    })
    .abort_handle();
    if let Some(old) = state.vms.lock().unwrap().insert(vm.to_string(), task) {
        old.abort();
    }
    Ok(())
}

/// Attach and detach, as mime's control socket takes them.
async fn control_connection(state: &Arc<State>, mut stream: UnixStream) {
    let response = match fd::read_line_with_fds(&stream, proto::CONTROL_LINE_LIMIT).await {
        Ok(None) => return,
        Err(e) => proto::error(format!("bad request: {e}")),
        Ok(Some((line, fds))) => match serde_json::from_slice::<Request>(&line) {
            Err(e) => proto::error(format!("bad request: {e}")),
            Ok(Request::Attach { vm, .. }) => {
                let mut fds = fds.into_iter();
                match (fds.next(), fds.next()) {
                    (Some(l), None) if config::is_vm_id(&vm) => {
                        let kept = fd::store(&vm, l.as_fd());
                        match kept.and_then(|()| listen(state, &vm, l)) {
                            Ok(()) => {
                                eprintln!("mime relay: attached {vm}");
                                proto::ok(json!({}))
                            }
                            Err(e) => proto::error(e.to_string()),
                        }
                    }
                    _ => proto::error("attach takes a VM id and its listening socket, alone"),
                }
            }
            Ok(Request::Detach { vm }) => {
                let old = state.vms.lock().unwrap().remove(&vm);
                if config::is_vm_id(&vm) {
                    let _ = fd::unstore(&vm);
                }
                if let Some(t) = &old {
                    t.abort();
                    eprintln!("mime relay: detached {vm}");
                }
                proto::ok(json!({ "attached": old.is_some() }))
            }
            Ok(_) => proto::error("the relay takes attach and detach only"),
        },
    };
    let _ = serve::send_line(&mut stream, &response).await;
    let _ = stream.shutdown().await;
}

struct OpenGuard(Arc<State>, String);

impl Drop for OpenGuard {
    fn drop(&mut self) {
        let mut open = self.0.open.lock().unwrap();
        if let Some(n) = open.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.1);
            }
        }
    }
}

/// One VM connection: one request line over the link, one response back.
async fn vm_connection(state: &Arc<State>, vm: &str, mut stream: UnixStream) {
    // The VM is the untrusted party here: refuse early, locally, past the cap.
    let open = {
        let mut open = state.open.lock().unwrap();
        let n = open.entry(vm.to_string()).or_default();
        if *n >= crate::RELAY_CONNS_PER_VM {
            None
        } else {
            *n += 1;
            Some(OpenGuard(state.clone(), vm.to_string()))
        }
    };
    let Some(_open) = open else {
        let e = proto::error(format!(
            "{vm} has {} connections open; the most is {}",
            crate::RELAY_CONNS_PER_VM,
            crate::RELAY_CONNS_PER_VM
        ));
        let _ = serve::send_line(&mut stream, &e).await;
        return;
    };
    let link = state.link.lock().unwrap().clone();
    let Some(link) = link else {
        let e = proto::error("the relay's link to mime is down; try again");
        let _ = serve::send_line(&mut stream, &e).await;
        return;
    };
    let line = match fd::read_line_with_fds(&stream, proto::VM_LINE_LIMIT).await {
        Ok(Some((line, _))) => line,
        Ok(None) => return,
        Err(e) => {
            let _ = serve::send_line(&mut stream, &proto::error(format!("bad request: {e}"))).await;
            return;
        }
    };
    let Ok(line) = String::from_utf8(line) else {
        let _ = serve::send_line(&mut stream, &proto::error("bad request: not UTF-8")).await;
        return;
    };
    let conn = state.next.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel();
    link.conns.lock().unwrap().insert(conn, tx);
    let frames = async {
        link.out
            .send(Frame::Open {
                conn,
                vm: vm.into(),
            })
            .await
            .ok()?;
        link.out.send(Frame::Data { conn, line }).await.ok()
    };
    let sent = frames.await.is_some();
    let mut finished = false;
    if sent {
        tokio::select! {
            r = rx.recv() => if let Some(response) = r {
                let mut bytes = response.into_bytes();
                bytes.push(b'\n');
                let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, &bytes).await;
                finished = true;
            },
            _ = serve::closed(&stream) => {}
        }
    }
    link.conns.lock().unwrap().remove(&conn);
    if !finished {
        // The VM left, or the link dropped: the other end needn't go on.
        let _ = link.out.try_send(Frame::Close { conn });
    }
    let _ = stream.shutdown().await;
}

/// Keeps a link up: runs ssh, serves its frames until it ends, and starts it
/// again, after a pause that grows while it keeps failing.
async fn links(state: &Arc<State>, opts: &Options) {
    let mut pause = Duration::from_millis(500);
    loop {
        let started = Instant::now();
        match link(state, opts).await {
            Ok(()) => eprintln!("mime relay: the link to {} ended", opts.to),
            Err(e) => eprintln!("mime relay: the link to {}: {e}", opts.to),
        }
        if started.elapsed() > Duration::from_secs(30) {
            pause = Duration::from_millis(500);
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(Duration::from_secs(30));
    }
}

async fn link(state: &Arc<State>, opts: &Options) -> io::Result<()> {
    let Transport {
        read,
        write: mut stdin,
        guard: _guard,
    } = match &opts.connect {
        Some(connect) => connect().await?,
        None => ssh(opts)?,
    };
    let (out, mut out_rx) = mpsc::channel::<Frame>(256);
    let link = Arc::new(Link {
        out,
        conns: Mutex::new(HashMap::new()),
    });
    eprintln!("mime relay: link to {} up", opts.to);
    *state.link.lock().unwrap() = Some(link.clone());
    let writer = async {
        while let Some(f) = out_rx.recv().await {
            write_frame(&mut stdin, &f).await?;
        }
        Ok::<(), io::Error>(())
    };
    let reader = async {
        let mut stdout = BufReader::new(read);
        while let Some(line) = read_line(&mut stdout, DOWN_FRAME_LIMIT).await? {
            match serde_json::from_slice::<Frame>(&line) {
                Ok(Frame::Data { conn, line }) => {
                    let tx = link.conns.lock().unwrap().get(&conn).cloned();
                    if let Some(tx) = tx {
                        let _ = tx.send(line);
                    }
                }
                Ok(Frame::Close { conn }) => {
                    link.conns.lock().unwrap().remove(&conn);
                }
                Ok(Frame::Open { .. }) | Err(_) => {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "bad frame"));
                }
            }
        }
        Ok(())
    };
    let result = tokio::select! {
        r = writer => r,
        r = reader => r,
    };
    // Gone: its connections go with it; nothing is kept for later.
    *state.link.lock().unwrap() = None;
    link.conns.lock().unwrap().clear();
    result
}

/// `ssh -T` to the home host: its standard input and output are the link.
fn ssh(opts: &Options) -> io::Result<Transport> {
    let mut cmd = tokio::process::Command::new(&opts.ssh);
    cmd.arg("-T");
    if let Some(key) = &opts.key {
        cmd.arg("-i").arg(key).args(["-o", "IdentitiesOnly=yes"]);
    }
    for o in &opts.ssh_options {
        cmd.arg("-o").arg(o);
    }
    cmd.args(["-o", "BatchMode=yes"])
        .args([
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
        ])
        .arg(&opts.to)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn()?;
    let write = child.stdin.take().expect("piped");
    let read = child.stdout.take().expect("piped");
    Ok(Transport {
        read: Box::new(read),
        write: Box::new(write),
        guard: Box::new(child),
    })
}
