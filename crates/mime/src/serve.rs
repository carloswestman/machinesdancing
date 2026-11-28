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
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

use crate::config::{self, Compiled, HUMAN, SYSTEM};
use crate::fd;
use crate::proto::{self, Config, Message, Request};
use crate::store::Store;

/// The most references a message may carry, and the longest one.
const REFS_LIMIT: usize = 16;
const REF_LIMIT: usize = 2048;

pub struct Paths {
    /// The record and the inboxes ([`crate::STATE_DIR`]).
    pub state: PathBuf,
    /// The control socket and attached VMs' configurations
    /// ([`crate::RUN_DIR`]).
    pub run: PathBuf,
}

impl Default for Paths {
    fn default() -> Self {
        Paths {
            state: crate::STATE_DIR.into(),
            run: crate::RUN_DIR.into(),
        }
    }
}

/// Runs the service until it fails.
pub async fn serve(paths: Paths) -> io::Result<()> {
    let bus = Bus::new(&paths)?;
    for (name, fd) in fd::from_systemd() {
        match bus.restore(&name, fd) {
            Ok(()) => eprintln!("mime: {name} attached again"),
            Err(e) => {
                eprintln!("mime: couldn't attach {name} again: {e}");
                let _ = fd::unstore(&name);
            }
        }
    }
    let control = paths.run.join(crate::CONTROL);
    match fs::remove_file(&control) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&control)?;
    fs::set_permissions(&control, fs::Permissions::from_mode(0o600))?;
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
    task: AbortHandle,
}

pub struct Bus {
    store: Store,
    vms_dir: PathBuf,
    vms: Mutex<HashMap<String, Attached>>,
    /// Woken when a message reaches the inbox of the endpoint they're for.
    waiters: Mutex<HashMap<String, Arc<Notify>>>,
    /// Inboxes are read and written one at a time.
    inboxes: Mutex<()>,
}

impl Bus {
    pub fn new(paths: &Paths) -> io::Result<Arc<Bus>> {
        let vms_dir = paths.run.join("vms");
        fs::create_dir_all(&vms_dir)?;
        Ok(Arc::new(Bus {
            store: Store::open(&paths.state)?,
            vms_dir,
            vms: Mutex::new(HashMap::new()),
            waiters: Mutex::new(HashMap::new()),
            inboxes: Mutex::new(()),
        }))
    }

    /// Serves one request on `stream`, from `caller`.
    async fn connection(self: Arc<Self>, mut stream: UnixStream, caller: Caller) {
        let limit = match caller {
            Caller::Control => proto::CONTROL_LINE_LIMIT,
            Caller::Vm(_) => proto::VM_LINE_LIMIT,
        };
        let response = match fd::read_line_with_fds(&stream, limit).await {
            Ok(None) => return,
            Err(e) => proto::error(format!("bad request: {e}")),
            Ok(Some((line, fds))) => match serde_json::from_slice::<Request>(&line) {
                Err(e) => proto::error(format!("bad request: {e}")),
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
                Request::Inbox { for_ } | Request::Wait { for_, .. } => for_.is_some(),
                _ => {
                    return proto::error("only root on the host can do that");
                }
            };
            if speaks_for_other {
                return proto::error(ONLY_ITSELF);
            }
        }
        match req {
            Request::Types { as_ } => match self.caller(caller, as_.as_deref()) {
                Ok(me) => self.types(&me),
                Err(e) => proto::error(e),
            },
            Request::Send {
                type_,
                to,
                refs,
                body,
                as_,
            } => match self.caller(caller, as_.as_deref()) {
                Ok(me) => match self.send(&me, type_, &to, refs, body, refuse) {
                    Ok(id) => proto::ok(json!({ "id": id })),
                    Err(e) => proto::error(e),
                },
                Err(e) => proto::error(e),
            },
            Request::Inbox { for_ } => match self.reader(caller, for_.as_deref()) {
                Ok(key) => self.inbox(&key),
                Err(e) => proto::error(e),
            },
            Request::Wait { for_, timeout_s } => match self.reader(caller, for_.as_deref()) {
                Ok(key) => self.wait(&key, timeout_s, stream).await,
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
            Request::Detach { vm } => proto::ok(json!({ "attached": self.detach(&vm) })),
            Request::Ls => {
                let vms = self.vms.lock().unwrap();
                let mut list: Vec<Value> = vms
                    .iter()
                    .map(|(id, a)| json!({ "vm": id, "role": a.config.role() }))
                    .collect();
                list.sort_by(|a, b| a["vm"].as_str().cmp(&b["vm"].as_str()));
                proto::ok(json!({ "vms": list }))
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
                task,
            },
        );
        if let Some(old) = old {
            old.task.abort();
        }
        eprintln!("mime: attached {vm} as {}", config.role);
        Ok(())
    }

    /// Stops listening for `vm`. Its messages stay in the record, and in its
    /// inbox. Returns whether it was attached.
    pub fn detach(&self, vm: &str) -> bool {
        let old = self.vms.lock().unwrap().remove(vm);
        if config::is_vm_id(vm) {
            let _ = fs::remove_file(self.vms_dir.join(format!("{vm}.json")));
            let _ = fd::unstore(vm);
        }
        match old {
            Some(a) => {
                a.task.abort();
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
            (Caller::Control, None | Some(HUMAN)) => Ok(Party::named(HUMAN)),
            (Caller::Control, Some(SYSTEM)) => Ok(Party::named(SYSTEM)),
            (Caller::Control, Some(other)) => Err(format!("send as human or system, not {other}")),
        }
    }

    /// The inbox a request reads.
    fn reader(&self, caller: &Caller, for_: Option<&str>) -> Result<String, String> {
        match (caller, for_) {
            (Caller::Vm(id), _) => Ok(id.clone()),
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
            Some(c) => proto::ok(json!({
                "as": me.name, "send": c.sendable(&me.kind), "receive": c.receivable(&me.kind),
            })),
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
                proto::ok(json!({ "as": me.name, "vms": list }))
            }
        }
    }

    /// Checks a message, records it, and delivers it if it passes. Returns
    /// its id, or why it was refused. `refuse` refuses it whatever it is.
    fn send(
        &self,
        from: &Party,
        type_: String,
        to: &str,
        refs: Vec<String>,
        body: Value,
        refuse: Option<String>,
    ) -> Result<String, String> {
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
        if let Err(e) = self.store.record(&line) {
            // A message that isn't recorded isn't sent (principle 9).
            eprintln!("mime: couldn't record {}: {e}", m.id);
            return Err("the bus couldn't record the message; try again".into());
        }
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

    /// The rule: a channel in each VM's configuration involved lets the type
    /// go from the sender's kind to the recipient's, and the body matches its
    /// schema there.
    fn check(&self, from: &Party, to: &Party, m: &Message) -> Result<(), String> {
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
        if m.refs.len() > REFS_LIMIT || m.refs.iter().any(|r| r.is_empty() || r.len() > REF_LIMIT) {
            return Err(format!(
                "at most {REFS_LIMIT} refs, each non-empty and at most {REF_LIMIT} bytes"
            ));
        }
        let configs: Vec<&Arc<Compiled>> =
            [&from.config, &to.config].into_iter().flatten().collect();
        if configs.is_empty() || from.key == to.key {
            return Err(format!("no channel from {} to {}", from.kind, to.kind));
        }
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
        Ok(())
    }

    fn inbox(&self, key: &str) -> Value {
        let _guard = self.inboxes.lock().unwrap();
        match self.store.take(key) {
            Ok(messages) => proto::ok(json!({ "messages": messages })),
            Err(e) => proto::error(format!("the bus couldn't read the inbox: {e}")),
        }
    }

    /// Waits until `key`'s inbox has messages, at most `timeout_s`, or until
    /// the caller leaves.
    async fn wait(&self, key: &str, timeout_s: Option<u64>, stream: &UnixStream) -> Value {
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
            let r = self.inbox(key);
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
async fn closed(stream: &UnixStream) {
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
