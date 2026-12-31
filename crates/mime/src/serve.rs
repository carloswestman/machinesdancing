//! The service: listens on each attached VM's socket and on the control
//! socket, checks every message against the channels and schemas that
//! apply, records it, and keeps it in its recipient's inbox until read.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::unix::OwnedReadHalf;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, broadcast};
use tokio::task::AbortHandle;

use crate::config::{self, Compiled, HUMAN, SYSTEM};
use crate::fd;
use crate::proto::{self, Config, Message, Request};
use crate::rooms::{self, Room, Rooms};
use crate::store::Store;

/// The most references a message may carry, and the longest one.
const REFS_LIMIT: usize = 16;
const REF_LIMIT: usize = 2048;
/// The most lines `log` returns at once, and its default.
const LOG_LIMIT: usize = 10_000;
const LOG_DEFAULT: usize = 1000;

pub struct Paths {
    /// The record and the inboxes ([`crate::STATE_DIR`]).
    pub state: PathBuf,
    /// The control socket and attached VMs' configurations
    /// ([`crate::RUN_DIR`]).
    pub run: PathBuf,
    /// The group of the viewer socket, by id; without one, there's no
    /// viewer socket.
    pub viewer_group: Option<u32>,
}

impl Default for Paths {
    fn default() -> Self {
        Paths {
            state: crate::STATE_DIR.into(),
            run: crate::RUN_DIR.into(),
            viewer_group: None,
        }
    }
}

/// What `mime serve` takes beyond [`Paths`].
#[derive(Default)]
pub struct Options {
    /// The group of the relay socket, by id; without one, only mime's own
    /// user can use it.
    pub relay_group: Option<u32>,
    /// This host's name, as `ls` shows it for local VMs, and as `attach
    /// --host` finds them local. Default: the machine's hostname.
    pub home_host: Option<String>,
}

/// This machine's hostname.
pub fn hostname() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|h| h.trim().to_string())
        .unwrap_or_default()
}

struct Listeners(Vec<AbortHandle>);

impl Drop for Listeners {
    fn drop(&mut self) {
        for t in &self.0 {
            t.abort();
        }
    }
}

/// Binds `path` afresh, for its owner and `group`, read and write.
fn bind(path: &std::path::Path, mode: u32, group: Option<u32>) -> io::Result<UnixListener> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    if let Some(g) = group {
        std::os::unix::fs::chown(path, None, Some(g))?;
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(listener)
}

/// Runs the service until it fails.
pub async fn serve(paths: Paths) -> io::Result<()> {
    serve_with(paths, Options::default()).await
}

/// Runs the service, with its options, until it fails.
pub async fn serve_with(paths: Paths, options: Options) -> io::Result<()> {
    let bus = Bus::with_home(&paths, options.home_host.unwrap_or_else(hostname))?;
    for (name, fd) in fd::from_systemd() {
        match bus.restore(&name, fd) {
            Ok(()) => eprintln!("mime: {name} attached again"),
            Err(e) => {
                eprintln!("mime: couldn't attach {name} again: {e}");
                let _ = fd::unstore(&name);
            }
        }
    }
    bus.restore_remote();
    let control = paths.run.join(crate::CONTROL);
    let listener = bind(&control, 0o600, None)?;
    let relay = paths.run.join(crate::RELAY);
    let relays = match options.relay_group {
        Some(g) => bind(&relay, 0o660, Some(g))?,
        None => bind(&relay, 0o600, None)?,
    };
    // The relay and viewer sockets stop with the service, if it's run in a
    // task that ends (tests do).
    let mut listeners = Listeners(Vec::new());
    {
        let bus = bus.clone();
        let task = tokio::spawn(async move {
            loop {
                match relays.accept().await {
                    Ok((stream, _)) => {
                        let bus = bus.clone();
                        tokio::spawn(async move { bus.relay_connection(stream).await });
                    }
                    Err(e) => {
                        eprintln!("mime: relay socket: accept: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        listeners.0.push(task.abort_handle());
    }
    if let Some(group) = paths.viewer_group {
        let viewer = paths.run.join(crate::VIEWER);
        let viewers = bind(&viewer, 0o660, Some(group))?;
        eprintln!(
            "mime: viewer socket {}, for group {group}",
            viewer.display()
        );
        let bus = bus.clone();
        let task = tokio::spawn(async move {
            loop {
                match viewers.accept().await {
                    Ok((stream, _)) => {
                        let bus = bus.clone();
                        tokio::spawn(async move { bus.connection(stream, Caller::Viewer).await });
                    }
                    Err(e) => {
                        eprintln!("mime: viewer socket: accept: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        listeners.0.push(task.abort_handle());
    }
    fd::notify("READY=1", None)?;
    eprintln!(
        "mime {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        control.display()
    );
    loop {
        let (stream, _) = listener.accept().await?;
        let bus = bus.clone();
        tokio::spawn(async move { bus.connection(stream, Caller::Control).await });
    }
}

/// Who a connection speaks for.
#[derive(Clone)]
enum Caller {
    /// Root on the host: the human, or the system.
    Control,
    /// A VM, by its id: whatever the message says.
    Vm(String),
    /// The viewer socket: reads the record, and sends as the human, the
    /// types in [`crate::VIEWER_SENDS`], whatever the message says.
    Viewer,
}

/// What a send is, beyond the message: refused whatever it is, with the
/// reason, and the socket it came through, if not its sender's own.
struct How {
    refuse: Option<String>,
    via: Option<&'static str>,
}

/// A message's sender or recipient.
#[derive(Clone)]
struct Party {
    /// Its inbox: the VM's id, `human` or `system`.
    key: String,
    /// As messages name it: `role:id`, `human` or `system`.
    name: String,
    /// What channels name: its role, `human` or `system`.
    kind: String,
    /// A VM's configuration.
    config: Option<Arc<Compiled>>,
}

struct Attached {
    config: Arc<Compiled>,
    /// The host it runs on, if not this one.
    host: Option<String>,
    /// Its listener's task; a remote VM has none.
    task: Option<AbortHandle>,
}

/// A remote VM's attachment, as kept in `/run/mime/NAME/vms`.
#[derive(serde::Serialize, serde::Deserialize)]
struct RemoteFile {
    host: String,
    config: Config,
}

/// One of a VM's open connections through the relay socket.
struct RemoteConn {
    bus: Arc<Bus>,
    vm: String,
}

impl Drop for RemoteConn {
    fn drop(&mut self) {
        let mut conns = self.bus.remote_conns.lock().unwrap();
        if let Some(n) = conns.get_mut(&self.vm) {
            *n -= 1;
            if *n == 0 {
                conns.remove(&self.vm);
            }
        }
    }
}

pub struct Bus {
    store: Store,
    rooms: Rooms,
    vms_dir: PathBuf,
    vms: Mutex<HashMap<String, Attached>>,
    /// This host's name.
    home: String,
    /// Open connections through the relay socket, by VM.
    remote_conns: Mutex<HashMap<String, usize>>,
    /// Woken when a message reaches the inbox of the endpoint they're for.
    waiters: Mutex<HashMap<String, Arc<Notify>>>,
    /// Inboxes are read and written one at a time.
    inboxes: Mutex<()>,
    /// Each line of the record as it's written, for `follow`.
    records: broadcast::Sender<Value>,
}

impl Bus {
    pub fn new(paths: &Paths) -> io::Result<Arc<Bus>> {
        Bus::with_home(paths, hostname())
    }

    pub fn with_home(paths: &Paths, home: String) -> io::Result<Arc<Bus>> {
        let vms_dir = paths.run.join("vms");
        fs::create_dir_all(&vms_dir)?;
        let store = Store::open(&paths.state)?;
        let rooms = Rooms::open(store.rooms_dir())?;
        Ok(Arc::new(Bus {
            store,
            rooms,
            vms_dir,
            vms: Mutex::new(HashMap::new()),
            home,
            remote_conns: Mutex::new(HashMap::new()),
            waiters: Mutex::new(HashMap::new()),
            inboxes: Mutex::new(()),
            records: broadcast::channel(1024).0,
        }))
    }

    /// Serves one request on `stream`, from `caller`.
    async fn connection(self: Arc<Self>, mut stream: UnixStream, caller: Caller) {
        let limit = match caller {
            Caller::Control => proto::CONTROL_LINE_LIMIT,
            Caller::Vm(_) | Caller::Viewer => proto::VM_LINE_LIMIT,
        };
        let response = match fd::read_line_with_fds(&stream, limit).await {
            Ok(None) => return,
            Err(e) => proto::error(format!("bad request: {e}")),
            Ok(Some((line, fds))) => match serde_json::from_slice::<Request>(&line) {
                Err(e) => proto::error(format!("bad request: {e}")),
                Ok(Request::Follow { after }) if !matches!(caller, Caller::Vm(_)) => {
                    return self.follow(stream, after).await;
                }
                Ok(req) => self.request(&caller, req, fds, &stream).await,
            },
        };
        let mut bytes = serde_json::to_vec(&response).unwrap_or_default();
        bytes.push(b'\n');
        if stream.write_all(&bytes).await.is_err() {
            self.undeliverable(&caller, &response);
        }
        let _ = stream.shutdown().await;
    }

    /// Messages handed to a caller that left before getting them go back in
    /// its inbox.
    fn undeliverable(&self, caller: &Caller, response: &Value) {
        let Some(messages) = response.get("messages").and_then(Value::as_array) else {
            return;
        };
        let _guard = self.inboxes.lock().unwrap();
        for m in messages {
            if let Ok(m) = serde_json::from_value::<Message>(m.clone()) {
                let key = match caller {
                    Caller::Vm(id) => id.clone(),
                    Caller::Viewer => continue,
                    Caller::Control => match self.resolve(&m.to) {
                        Ok(p) => p.key,
                        Err(_) => continue,
                    },
                };
                if let Err(e) = self.store.deliver(&key, &m) {
                    eprintln!("mime: lost {} for {key}: {e}", m.id);
                }
            }
        }
    }

    async fn request(
        self: &Arc<Self>,
        caller: &Caller,
        req: Request,
        fds: Vec<OwnedFd>,
        stream: &UnixStream,
    ) -> Value {
        const ONLY_ITSELF: &str = "a VM speaks only for itself: no as or for";
        // A VM sending as someone else is refused like any other message,
        // and recorded.
        let mut refuse = None;
        if let Caller::Vm(_) = caller {
            let speaks_for_other = match &req {
                Request::Send { as_, .. } => {
                    refuse = as_.is_some().then(|| ONLY_ITSELF.to_string());
                    false
                }
                Request::Types { as_ } => as_.is_some(),
                Request::Rooms => false,
                Request::Inbox { for_, .. } | Request::Wait { for_, .. } => for_.is_some(),
                _ => {
                    return proto::error("only root on the host can do that");
                }
            };
            if speaks_for_other {
                return proto::error(ONLY_ITSELF);
            }
        }
        // The viewer reads, and sends the human's answers and notes; nothing else.
        if let Caller::Viewer = caller {
            match &req {
                Request::Send { type_, as_, to, .. } => {
                    if as_.as_deref().is_some_and(|a| a != HUMAN) {
                        refuse = Some("the viewer socket sends as the human only".into());
                    } else if !to.starts_with("room:")
                        && !crate::VIEWER_SENDS.contains(&type_.as_str())
                    {
                        refuse = Some(format!(
                            "the viewer socket sends {} only",
                            crate::VIEWER_SENDS.join(" and ")
                        ));
                    }
                }
                Request::Log { .. } | Request::Ls | Request::Rooms => {}
                _ => {
                    eprintln!("mime: viewer socket: refused a request it may not make");
                    return proto::error(
                        "the viewer socket may only read the record, list VMs and rooms, and send answers and notes, or posts to rooms",
                    );
                }
            }
        }
        let via = matches!(caller, Caller::Viewer).then_some("viewer");
        match req {
            Request::Types { as_ } => match self.caller(caller, as_.as_deref()) {
                Ok(me) => self.types(&me),
                Err(e) => proto::error(e),
            },
            Request::Send {
                type_,
                to,
                refs,
                re,
                body,
                as_,
            } => match self.caller(caller, as_.as_deref()) {
                Ok(me) => match self.send(&me, type_, &to, refs, re, body, How { refuse, via }) {
                    Ok(id) => proto::ok(json!({ "id": id })),
                    Err(e) => proto::error(e),
                },
                Err(e) => proto::error(e),
            },
            Request::Inbox { for_, after } => match self.reader(caller, for_.as_deref()) {
                Ok(key) => self.inbox(&key, after.as_deref()),
                Err(e) => proto::error(e),
            },
            Request::Wait {
                for_,
                after,
                timeout_s,
            } => match self.reader(caller, for_.as_deref()) {
                Ok(key) => self.wait(&key, after.as_deref(), timeout_s, stream).await,
                Err(e) => proto::error(e),
            },
            Request::Ack { for_, upto } => match self.reader(caller, for_.as_deref()) {
                Ok(key) => {
                    let _guard = self.inboxes.lock().unwrap();
                    match self.store.ack(&key, &upto) {
                        Ok(()) => proto::ok(json!({})),
                        Err(e) => proto::error(format!("the bus couldn't acknowledge: {e}")),
                    }
                }
                Err(e) => proto::error(e),
            },
            Request::Attach { vm, config } => {
                let mut fds = fds.into_iter();
                match (fds.next(), fds.next()) {
                    (Some(listener), None) => match self.attach(&vm, config, listener, true) {
                        Ok(()) => proto::ok(json!({})),
                        Err(e) => proto::error(e.to_string()),
                    },
                    _ => proto::error("attach takes the VM's listening socket, alone"),
                }
            }
            Request::AttachRemote { vm, host, config } => {
                if !fds.is_empty() {
                    proto::error("attaching a VM on another host takes no socket")
                } else {
                    match self.attach_remote(&vm, &host, config) {
                        Ok(()) => proto::ok(json!({})),
                        Err(e) => proto::error(e.to_string()),
                    }
                }
            }
            Request::Rooms if matches!(caller, Caller::Viewer) => match self.rooms.list() {
                Ok(rooms) => proto::ok(json!({ "rooms": rooms })),
                Err(e) => proto::error(e),
            },
            Request::Rooms => match self.caller(caller, None) {
                Ok(me) if me.config.is_some() => proto::ok(json!({ "rooms": self.rights_of(&me) })),
                Ok(_) => proto::error("rooms lists a VM's own; `room ls` lists them all"),
                Err(e) => proto::error(e),
            },
            Request::RoomCreate { name } => {
                self.room_op(self.rooms.create(&name, &Store::now()), json!({}))
            }
            Request::RoomJoin {
                name,
                member,
                post,
                read,
                wake,
            } => {
                let r = self
                    .check_member_role(&member)
                    .and_then(|()| self.rooms.join(&name, &member, &post, read, &wake));
                self.room_op(r, json!({}))
            }
            Request::RoomLeave { name, member } => {
                self.room_op(self.rooms.leave(&name, &member), json!({}))
            }
            Request::RoomClose { name } => self.room_op(self.rooms.close(&name), json!({})),
            Request::RoomLs => match self.rooms.list() {
                Ok(rooms) => proto::ok(json!({ "rooms": rooms })),
                Err(e) => proto::error(e),
            },
            Request::Open { .. } => proto::error("open is for the relay socket"),
            Request::Detach { vm } => proto::ok(json!({ "attached": self.detach(&vm) })),
            Request::Log { after, limit } => {
                let limit = limit.unwrap_or(LOG_DEFAULT).min(LOG_LIMIT);
                match self.store.read_after(after.as_deref(), limit) {
                    Ok(lines) => proto::ok(json!({ "lines": lines })),
                    Err(e) => proto::error(format!("the bus couldn't read the record: {e}")),
                }
            }
            Request::Follow { .. } => proto::error("only the host can follow the record"),
            Request::Ls => {
                let vms = self.vms.lock().unwrap();
                let mut list: Vec<Value> = vms
                    .iter()
                    .map(|(id, a)| {
                        let mut v = json!({ "vm": id, "role": a.config.role() });
                        // A local VM's host is `home`, below.
                        if let Some(h) = &a.host {
                            v["host"] = json!(h);
                        }
                        v
                    })
                    .collect();
                list.sort_by(|a, b| a["vm"].as_str().cmp(&b["vm"].as_str()));
                proto::ok(json!({ "vms": list, "home": self.home }))
            }
        }
    }

    /// Listens for `vm` on `listener`, with `config`, replacing what it had.
    /// With `keep`, the listener goes in systemd's store, so a restarted
    /// service has it.
    pub fn attach(
        self: &Arc<Self>,
        vm: &str,
        config: Config,
        listener: OwnedFd,
        keep: bool,
    ) -> io::Result<()> {
        let invalid = |e: String| io::Error::new(io::ErrorKind::InvalidInput, e);
        if !config::is_vm_id(vm) {
            return Err(invalid(format!("bad VM id {vm:?}")));
        }
        let compiled = Arc::new(Compiled::new(config.clone()).map_err(invalid)?);
        let path = self.vms_dir.join(format!("{vm}.json"));
        let tmp = self.vms_dir.join(format!(".{vm}.tmp"));
        fs::write(&tmp, serde_json::to_vec(&config)?)?;
        fs::rename(tmp, path)?;
        let _ = fs::remove_file(self.vms_dir.join(format!("{vm}.remote.json")));
        if keep {
            fd::store(vm, listener.as_fd())?;
        }
        let std = std::os::unix::net::UnixListener::from(listener);
        std.set_nonblocking(true)?;
        let listener = UnixListener::from_std(std)?;

        let me = self.clone();
        let id = vm.to_string();
        let task = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let me = me.clone();
                        let caller = Caller::Vm(id.clone());
                        tokio::spawn(async move { me.connection(stream, caller).await });
                    }
                    Err(e) => {
                        eprintln!("mime: {id}: accept: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        })
        .abort_handle();
        let old = self.vms.lock().unwrap().insert(
            vm.to_string(),
            Attached {
                config: compiled,
                host: None,
                task: Some(task),
            },
        );
        if let Some(task) = old.and_then(|o| o.task) {
            task.abort();
        }
        eprintln!("mime: attached {vm} as {}", config.role);
        Ok(())
    }

    /// Records that `vm` runs on `host`, with `config`, replacing what it
    /// had. It's reached through that host's relay; nothing listens for it
    /// here.
    pub fn attach_remote(&self, vm: &str, host: &str, config: Config) -> io::Result<()> {
        let invalid = |e: String| io::Error::new(io::ErrorKind::InvalidInput, e);
        if !config::is_vm_id(vm) {
            return Err(invalid(format!("bad VM id {vm:?}")));
        }
        if !config::is_host(host) {
            return Err(invalid(format!("bad host name {host:?}")));
        }
        let compiled = Arc::new(Compiled::new(config.clone()).map_err(invalid)?);
        let file = RemoteFile {
            host: host.into(),
            config,
        };
        let tmp = self.vms_dir.join(format!(".{vm}.tmp"));
        fs::write(&tmp, serde_json::to_vec(&file)?)?;
        fs::rename(tmp, self.vms_dir.join(format!("{vm}.remote.json")))?;
        // It's not here any more, if it was.
        let _ = fs::remove_file(self.vms_dir.join(format!("{vm}.json")));
        let _ = fd::unstore(vm);
        let old = self.vms.lock().unwrap().insert(
            vm.to_string(),
            Attached {
                config: compiled,
                host: Some(host.into()),
                task: None,
            },
        );
        if let Some(task) = old.and_then(|o| o.task) {
            task.abort();
        }
        eprintln!("mime: attached {vm} on {host} as {}", file.config.role);
        Ok(())
    }

    /// Attaches again, after a restart, the VMs on other hosts: their
    /// attachments are files, with nothing to listen on.
    fn restore_remote(&self) {
        for e in fs::read_dir(&self.vms_dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(vm) = name.strip_suffix(".remote.json") else {
                continue;
            };
            let r = fs::read(e.path())
                .and_then(|b| serde_json::from_slice::<RemoteFile>(&b).map_err(io::Error::from))
                .and_then(|f| self.attach_remote(vm, &f.host, f.config));
            if let Err(e) = r {
                eprintln!("mime: couldn't attach {vm} again: {e}");
            }
        }
    }

    /// Takes a connection from a relay: on `host`'s say-so, for `vm`, which
    /// must be attached on that host, and have room for another.
    fn open_remote(self: &Arc<Self>, vm: &str, host: &str) -> Result<RemoteConn, String> {
        let verdict = (|| {
            if !config::is_vm_id(vm) {
                return Err(format!("bad VM id {vm:?}"));
            }
            let vms = self.vms.lock().unwrap();
            match vms.get(vm) {
                Some(a) if a.host.as_deref() == Some(host) => {}
                Some(_) => return Err(format!("{vm} isn't attached on {host}")),
                None => return Err(format!("{vm} isn't attached")),
            }
            let mut conns = self.remote_conns.lock().unwrap();
            let n = conns.entry(vm.to_string()).or_default();
            if *n >= crate::RELAY_CONNS_PER_VM {
                return Err(format!(
                    "{vm} has {} connections open; the most is {}",
                    *n,
                    crate::RELAY_CONNS_PER_VM
                ));
            }
            *n += 1;
            Ok(())
        })();
        match verdict {
            Ok(()) => Ok(RemoteConn {
                bus: self.clone(),
                vm: vm.into(),
            }),
            Err(reason) => {
                let short = |s: &str| s.chars().take(64).collect::<String>();
                let line = json!({
                    "id": self.store.new_id(),
                    "at": Store::now(),
                    "from": format!("relay:{}", short(host)),
                    "to": "mime",
                    "type": "open",
                    "refs": [],
                    "body": { "vm": short(vm) },
                    "outcome": "refused",
                    "reason": reason,
                    "host": short(host),
                    "via": "relay",
                });
                if let Err(e) = self.store.record(&line) {
                    eprintln!("mime: couldn't record a refused open: {e}");
                }
                let _ = self.records.send(line);
                Err(reason)
            }
        }
    }

    /// A connection on the relay socket: one `open`, then, if it's allowed,
    /// the VM's own connection.
    async fn relay_connection(self: Arc<Self>, mut stream: UnixStream) {
        let response = match fd::read_line_with_fds(&stream, 1024).await {
            Ok(None) => return,
            Err(e) => proto::error(format!("bad request: {e}")),
            Ok(Some((line, _))) => match serde_json::from_slice::<Request>(&line) {
                Err(e) => proto::error(format!("bad request: {e}")),
                Ok(Request::Open { vm, host }) => match self.open_remote(&vm, &host) {
                    Ok(conn) => {
                        if send_line(&mut stream, &proto::ok(json!({}))).await.is_ok() {
                            self.clone().connection(stream, Caller::Vm(vm)).await;
                        }
                        drop(conn);
                        return;
                    }
                    Err(reason) => proto::error(reason),
                },
                Ok(_) => {
                    eprintln!("mime: relay socket: refused a request it may not make");
                    proto::error("the relay socket only opens connections")
                }
            },
        };
        let _ = send_line(&mut stream, &response).await;
        let _ = stream.shutdown().await;
    }

    /// Stops listening for `vm`. Its messages stay in the record, and in its
    /// inbox. Returns whether it was attached. Connections already open (a
    /// remote VM's, through the relay socket, too) finish: each is one
    /// request, so they end soon, and nothing new is accepted for it.
    pub fn detach(&self, vm: &str) -> bool {
        let old = self.vms.lock().unwrap().remove(vm);
        if config::is_vm_id(vm) {
            let _ = fs::remove_file(self.vms_dir.join(format!("{vm}.json")));
            let _ = fd::unstore(vm);
        }
        if config::is_vm_id(vm) {
            let _ = fs::remove_file(self.vms_dir.join(format!("{vm}.remote.json")));
        }
        match old {
            Some(a) => {
                if let Some(t) = a.task {
                    t.abort();
                }
                eprintln!("mime: detached {vm}");
                true
            }
            None => false,
        }
    }

    /// Attaches `vm` again after a restart, with the listener systemd kept
    /// and the configuration from before.
    fn restore(self: &Arc<Self>, vm: &str, listener: OwnedFd) -> io::Result<()> {
        if !config::is_vm_id(vm) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a VM id"));
        }
        let config: Config =
            serde_json::from_slice(&fs::read(self.vms_dir.join(format!("{vm}.json")))?)?;
        self.attach(vm, config, listener, false)
    }

    /// The sender a request speaks for.
    fn caller(&self, caller: &Caller, as_: Option<&str>) -> Result<Party, String> {
        match (caller, as_) {
            (Caller::Vm(id), _) => self
                .vm_party(id)
                .ok_or_else(|| format!("{id} isn't attached")),
            (Caller::Viewer, _) => Ok(Party::named(HUMAN)),
            (Caller::Control, None | Some(HUMAN)) => Ok(Party::named(HUMAN)),
            (Caller::Control, Some(SYSTEM)) => Ok(Party::named(SYSTEM)),
            (Caller::Control, Some(other)) => Err(format!("send as human or system, not {other}")),
        }
    }

    /// The inbox a request reads.
    fn reader(&self, caller: &Caller, for_: Option<&str>) -> Result<String, String> {
        match (caller, for_) {
            (Caller::Vm(id), _) => Ok(id.clone()),
            (Caller::Viewer, _) => Err("the viewer socket reads the record, not inboxes".into()),
            (Caller::Control, None) => Ok(HUMAN.into()),
            (Caller::Control, Some(who)) => {
                let who = who.rsplit(':').next().unwrap_or(who);
                if who == HUMAN || who == SYSTEM || config::is_vm_id(who) {
                    Ok(who.into())
                } else {
                    Err(format!("no endpoint {who}: human, system or a VM's id"))
                }
            }
        }
    }

    fn vm_party(&self, id: &str) -> Option<Party> {
        let vms = self.vms.lock().unwrap();
        let a = vms.get(id)?;
        Some(Party {
            key: id.into(),
            name: format!("{}:{id}", a.config.role()),
            kind: a.config.role().into(),
            config: Some(a.config.clone()),
        })
    }

    /// A recipient as a sender names it: `human`, `system`, an attached VM's
    /// id, or `role:id`.
    fn resolve(&self, to: &str) -> Result<Party, String> {
        if to == HUMAN || to == SYSTEM {
            return Ok(Party::named(to));
        }
        let (role, id) = match to.split_once(':') {
            Some((r, i)) => (Some(r), i),
            None => (None, to),
        };
        let p = self
            .vm_party(id)
            .ok_or_else(|| format!("no recipient {to}: human, system, or an attached VM's id"))?;
        match role {
            Some(r) if r != p.kind => Err(format!("{id} is a {}, not a {r}", p.kind)),
            _ => Ok(p),
        }
    }

    fn types(&self, me: &Party) -> Value {
        match &me.config {
            Some(c) => {
                let rights = self.rights_of(me);
                let mut send = c.sendable(&me.kind);
                for r in rights.iter().filter(|r| r["closed"] == json!(false)) {
                    for t in r["post"].as_array().into_iter().flatten() {
                        let schema = t.as_str().and_then(|t| c.config.types.get(t));
                        send.as_array_mut().unwrap().push(json!({
                            "type": t, "to": format!("room:{}", r["room"].as_str().unwrap_or("")),
                            "schema": schema,
                        }));
                    }
                }
                proto::ok(json!({
                    "as": me.name, "send": send, "receive": c.receivable(&me.kind),
                    "rooms": rights,
                }))
            }
            None => {
                let vms = self.vms.lock().unwrap();
                let mut list: Vec<Value> = vms
                    .iter()
                    .map(|(id, a)| {
                        json!({
                            "vm": format!("{}:{id}", a.config.role()),
                            "send": a.config.sendable(&me.kind),
                            "receive": a.config.receivable(&me.kind),
                        })
                    })
                    .collect();
                list.sort_by(|a, b| a["vm"].as_str().cmp(&b["vm"].as_str()));
                proto::ok(json!({ "as": me.name, "vms": list, "rooms": self.rights_of(me) }))
            }
        }
    }

    /// Checks a message, records it, and delivers it if it passes. Returns
    /// its id, or why it was refused.
    #[allow(clippy::too_many_arguments)]
    fn send(
        &self,
        from: &Party,
        type_: String,
        to: &str,
        refs: Vec<String>,
        re: Option<String>,
        body: Value,
        how: How,
    ) -> Result<String, String> {
        if let Some(room) = to.strip_prefix("room:") {
            return self.send_room(from, type_, room, refs, re, body, how);
        }
        let How { refuse, via } = how;
        let recipient = self.resolve(to);
        let m = Message {
            id: self.store.new_id(),
            at: Store::now(),
            from: from.name.clone(),
            to: recipient
                .as_ref()
                .map_or_else(|_| to.to_string(), |p| p.name.clone()),
            type_,
            refs,
            re,
            wake: None,
            body,
        };
        let verdict = match refuse {
            Some(reason) => Err(reason),
            None => recipient.and_then(|r| self.check(from, &r, &m).map(|()| r)),
        };
        let mut line = serde_json::to_value(&m).unwrap_or_default();
        match &verdict {
            Ok(_) => line["outcome"] = json!("accepted"),
            Err(reason) => {
                line["outcome"] = json!("refused");
                line["reason"] = json!(reason);
            }
        }
        if let Some(v) = via {
            line["via"] = json!(v);
        }
        if let Err(e) = self.store.record(&line) {
            // A message that isn't recorded isn't sent (principle 9).
            eprintln!("mime: couldn't record {}: {e}", m.id);
            return Err("the bus couldn't record the message; try again".into());
        }
        let _ = self.records.send(line);
        let recipient = verdict?;
        {
            let _guard = self.inboxes.lock().unwrap();
            self.store
                .deliver(&recipient.key, &m)
                .map_err(|e| format!("the bus couldn't deliver the message: {e}"))?;
        }
        if let Some(n) = self.waiters.lock().unwrap().get(&recipient.key) {
            n.notify_waiters();
        }
        Ok(m.id)
    }

    fn room_op(&self, r: Result<(), String>, fields: Value) -> Value {
        match r {
            Ok(()) => proto::ok(fields),
            Err(e) => proto::error(e),
        }
    }

    /// A member that's an attached VM must be of the role it's named with.
    fn check_member_role(&self, member: &str) -> Result<(), String> {
        rooms::check_member(member)?;
        if let Some((role, id)) = member.split_once(':')
            && let Some(p) = self.vm_party(id)
            && p.kind != role
        {
            return Err(format!("{id} is a {}, not a {role}", p.kind));
        }
        Ok(())
    }

    /// The rooms `me` is in, with its rights, as `types` and `rooms` show.
    fn rights_of(&self, me: &Party) -> Vec<Value> {
        let rooms = self.rooms.of(&me.name).unwrap_or_default();
        rooms
            .into_iter()
            .map(|r| {
                let m = &r.members[&me.name];
                json!({ "room": r.name, "closed": r.closed, "post": m.post, "read": m.read, "wake": m.wake })
            })
            .collect()
    }

    /// A post to room `name`: recorded once; a copy in the inbox of each
    /// member that reads, but the sender, with its own `wake`. A member that
    /// is detached gets none: its inbox has no reader, and a VM that comes
    /// back is a new one, with a new id.
    #[allow(clippy::too_many_arguments)]
    fn send_room(
        &self,
        from: &Party,
        type_: String,
        name: &str,
        refs: Vec<String>,
        re: Option<String>,
        body: Value,
        how: How,
    ) -> Result<String, String> {
        let How { refuse, via } = how;
        let m = Message {
            id: self.store.new_id(),
            at: Store::now(),
            from: from.name.clone(),
            to: format!("room:{name}"),
            type_,
            refs,
            re,
            wake: None,
            body,
        };
        let verdict = match refuse {
            Some(reason) => Err(reason),
            None => self.check_room(from, name, &m),
        };
        let mut line = serde_json::to_value(&m).unwrap_or_default();
        match &verdict {
            Ok(_) => line["outcome"] = json!("accepted"),
            Err(reason) => {
                line["outcome"] = json!("refused");
                line["reason"] = json!(reason);
            }
        }
        if let Some(v) = via {
            line["via"] = json!(v);
        }
        if let Err(e) = self.store.record(&line) {
            eprintln!("mime: couldn't record {}: {e}", m.id);
            return Err("the bus couldn't record the message; try again".into());
        }
        let _ = self.records.send(line);
        let recipients = verdict?;
        let mut failed = None;
        {
            let _guard = self.inboxes.lock().unwrap();
            for (key, wake) in &recipients {
                let copy = Message {
                    wake: Some(*wake),
                    ..m.clone()
                };
                if let Err(e) = self.store.deliver(key, &copy) {
                    eprintln!("mime: couldn't deliver {} to {key}: {e}", m.id);
                    failed = Some(e);
                }
            }
        }
        let waiters = self.waiters.lock().unwrap();
        for (key, _) in &recipients {
            if let Some(n) = waiters.get(key) {
                n.notify_waiters();
            }
        }
        match failed {
            Some(e) => Err(format!("the bus couldn't deliver the message: {e}")),
            None => Ok(m.id),
        }
    }

    /// The rule for a post: the room is open, the sender a member with the
    /// type in `post`, the body matches the type's schema. Returns who gets
    /// a copy, as inbox key and whether it wakes.
    fn check_room(
        &self,
        from: &Party,
        name: &str,
        m: &Message,
    ) -> Result<Vec<(String, bool)>, String> {
        let room: Room = self
            .rooms
            .get(name)?
            .ok_or_else(|| format!("no room {name}"))?;
        if room.closed {
            return Err(format!("room {name} is closed"));
        }
        self.check_shape(m)?;
        let mine = room
            .members
            .get(&from.name)
            .ok_or_else(|| format!("{} isn't a member of room {name}", from.name))?;
        if !mine.post.contains(&m.type_) {
            let mut reason = format!("{} may not post {} in room {name}", from.name, m.type_);
            reason += &if mine.post.is_empty() {
                "; it may post nothing there".to_string()
            } else {
                format!("; it may post: {}", mine.post.join(", "))
            };
            return Err(reason);
        }
        match &from.config {
            Some(c) => c.check_body(&m.type_, &m.body)?,
            None => {
                // The human has no schemas of its own: those of the member
                // VMs that know the type.
                let vms = self.vms.lock().unwrap();
                let known: Vec<&Arc<Compiled>> = room
                    .members
                    .keys()
                    .filter_map(|k| k.split_once(':'))
                    .filter_map(|(_, id)| vms.get(id).map(|a| &a.config))
                    .filter(|c| c.config.types.contains_key(&m.type_))
                    .collect();
                if known.is_empty() {
                    return Err(format!("no member of room {name} has a type {}", m.type_));
                }
                for c in known {
                    c.check_body(&m.type_, &m.body)?;
                }
            }
        }
        let vms = self.vms.lock().unwrap();
        // A type closed to a VM it would wake (a spent budget) isn't posted to
        // the room, as it isn't sent to the VM directly. A reader it doesn't
        // wake still gets its copy.
        for (k, r) in room.members.iter().filter(|(k, _)| **k != from.name) {
            if let Some(why) = r
                .wake
                .contains(&m.type_)
                .then(|| vms.get(rooms::member_key(k)))
                .flatten()
                .and_then(|a| a.config.config.closed.get(&m.type_))
            {
                return Err(why.clone());
            }
        }
        Ok(room
            .members
            .iter()
            .filter(|(k, r)| r.read && **k != from.name)
            .filter(|(k, _)| *k == HUMAN || vms.contains_key(rooms::member_key(k)))
            .map(|(k, r)| (rooms::member_key(k).to_string(), r.wake.contains(&m.type_)))
            .collect())
    }

    /// The rule: a channel in each VM's configuration involved lets the type
    /// go from the sender's kind to the recipient's, and the body matches its
    /// schema there.
    fn check(&self, from: &Party, to: &Party, m: &Message) -> Result<(), String> {
        self.check_shape(m)?;
        let configs: Vec<&Arc<Compiled>> =
            [&from.config, &to.config].into_iter().flatten().collect();
        if configs.is_empty() || from.key == to.key {
            return Err(format!("no channel from {} to {}", from.kind, to.kind));
        }
        self.check_channels(from, to, m, configs)
    }

    /// What every message must be, whatever carries it.
    fn check_shape(&self, m: &Message) -> Result<(), String> {
        if !config::is_name(&m.type_) {
            return Err(format!("bad type {:?}", m.type_));
        }
        let size = serde_json::to_vec(&m.body).map_or(usize::MAX, |b| b.len());
        if size > crate::BODY_LIMIT {
            return Err(format!(
                "body is {size} bytes; the most is {}",
                crate::BODY_LIMIT
            ));
        }
        if m.re.as_deref().is_some_and(|r| !config::is_message_id(r)) {
            return Err("re must be a message id".into());
        }
        if m.refs.len() > REFS_LIMIT || m.refs.iter().any(|r| r.is_empty() || r.len() > REF_LIMIT) {
            return Err(format!(
                "at most {REFS_LIMIT} refs, each non-empty and at most {REF_LIMIT} bytes"
            ));
        }
        Ok(())
    }

    fn check_channels(
        &self,
        from: &Party,
        to: &Party,
        m: &Message,
        configs: Vec<&Arc<Compiled>>,
    ) -> Result<(), String> {
        for c in &configs {
            if !c.allows(&from.kind, &to.kind, &m.type_) {
                let mut reason = format!(
                    "no channel lets {} send {} to {}",
                    from.kind, m.type_, to.kind
                );
                if let Some(mine) = &from.config {
                    let allowed: Vec<String> = mine
                        .sendable(&from.kind)
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|t| {
                            format!(
                                "{} to {}",
                                t["type"].as_str().unwrap_or(""),
                                t["to"].as_str().unwrap_or("")
                            )
                        })
                        .collect();
                    reason += &format!(
                        "; this VM may send: {} (mime types shows each schema)",
                        if allowed.is_empty() {
                            "nothing".into()
                        } else {
                            allowed.join(", ")
                        }
                    );
                }
                return Err(reason);
            }
            c.check_body(&m.type_, &m.body)?;
        }
        if let Some(why) = to
            .config
            .as_ref()
            .and_then(|c| c.config.closed.get(&m.type_))
        {
            return Err(why.clone());
        }
        Ok(())
    }

    fn inbox(&self, key: &str, after: Option<&str>) -> Value {
        let _guard = self.inboxes.lock().unwrap();
        match self.store.list(key, after) {
            Ok(messages) => proto::ok(json!({ "messages": messages })),
            Err(e) => proto::error(format!("the bus couldn't read the inbox: {e}")),
        }
    }

    /// Waits until `key`'s inbox has messages, at most `timeout_s`, or until
    /// the caller leaves.
    async fn wait(
        &self,
        key: &str,
        after: Option<&str>,
        timeout_s: Option<u64>,
        stream: &UnixStream,
    ) -> Value {
        let notify = self
            .waiters
            .lock()
            .unwrap()
            .entry(key.to_string())
            .or_default()
            .clone();
        let deadline = timeout_s.map(|s| tokio::time::Instant::now() + Duration::from_secs(s));
        loop {
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let r = self.inbox(key, after);
            if r["ok"] != json!(true) || r["messages"].as_array().is_some_and(|m| !m.is_empty()) {
                return r;
            }
            let timeout = async {
                match deadline {
                    Some(d) => tokio::time::sleep_until(d).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = &mut notified => {}
                _ = timeout => return proto::ok(json!({ "messages": [] })),
                _ = closed(stream) => return proto::error("gone"),
            }
        }
    }
}

impl Bus {
    /// Streams the record after `after`, then each line as it's written,
    /// until the client goes. A client that falls behind is caught up from
    /// the files, so it misses nothing.
    async fn follow(&self, stream: UnixStream, after: Option<String>) {
        let (read, mut write) = stream.into_split();
        let mut live = self.records.subscribe();
        let mut last = after;
        if send_line(&mut write, &proto::ok(json!({}))).await.is_err() {
            return;
        }
        loop {
            // What's in the files after the last line sent.
            loop {
                let lines = match self.store.read_after(last.as_deref(), LOG_LIMIT) {
                    Ok(l) => l,
                    Err(e) => {
                        let e = proto::error(format!("the bus couldn't read the record: {e}"));
                        let _ = send_line(&mut write, &e).await;
                        return;
                    }
                };
                let full = lines.len() == LOG_LIMIT;
                for l in lines {
                    last = l["id"].as_str().map(String::from);
                    if send_line(&mut write, &l).await.is_err() {
                        return;
                    }
                }
                if !full {
                    break;
                }
            }
            // Then what's recorded, as it is.
            loop {
                tokio::select! {
                    r = live.recv() => match r {
                        Ok(l) => {
                            let id = l["id"].as_str().map(String::from);
                            if id.is_some() && id > last {
                                last = id;
                                if send_line(&mut write, &l).await.is_err() {
                                    return;
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => break,
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    _ = closed_half(&read) => return,
                }
            }
        }
    }
}

pub(crate) async fn send_line(w: &mut (impl AsyncWriteExt + Unpin), v: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(v)?;
    bytes.push(b'\n');
    w.write_all(&bytes).await
}

/// Like [`closed`], for a stream split in two.
async fn closed_half(read: &OwnedReadHalf) {
    let mut buf = [0u8; 64];
    loop {
        if read.readable().await.is_err() {
            return;
        }
        match read.try_read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            _ => return,
        }
    }
}

impl Party {
    fn named(name: &str) -> Party {
        Party {
            key: name.into(),
            name: name.into(),
            kind: name.into(),
            config: None,
        }
    }
}

/// Resolves when the peer has closed its side, or sent more than its one
/// request.
pub(crate) async fn closed(stream: &UnixStream) {
    let mut buf = [0u8; 64];
    loop {
        if stream.readable().await.is_err() {
            return;
        }
        match stream.try_read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            _ => return,
        }
    }
}
