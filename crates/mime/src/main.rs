//! mime: the bus's command. In a VM, it talks to the bus over vsock, as that
//! VM. On the host, it talks to the service over its control socket, as the
//! human (or the system), and runs the service itself (`mime serve`).

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use mime::proto::{self, Config, Request};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio_vsock::{VMADDR_CID_HOST, VsockAddr, VsockStream};

#[derive(Parser)]
#[command(
    name = "mime",
    bin_name = "mime",
    version,
    about = "The agent message bus: send and read messages over the channels your configuration declares"
)]
struct Cli {
    /// On the host: which instance's bus (`/run/mime/NAME/control.sock`). May
    /// be left out when the host has one instance
    #[arg(long, global = true, value_name = "NAME")]
    instance: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// What you may send, to whom, with each type's JSON Schema; and what you
    /// may receive
    Types {
        /// On the host: human (the default) or system
        #[arg(long = "as")]
        as_: Option<String>,
        /// Only this type: to whom it goes, and its schema
        #[arg(value_name = "TYPE")]
        type_: Option<String>,
    },
    /// Send a message of TYPE; its body is the JSON on standard input.
    /// Prints its id, or why it was refused
    Send {
        #[arg(value_name = "TYPE")]
        type_: String,
        /// human, system, a VM's id, or room:NAME
        #[arg(long)]
        to: String,
        /// What the message concerns: a URL, a commit, a path. Repeatable
        #[arg(long = "ref", value_name = "REF")]
        refs: Vec<String>,
        /// The message this answers: its id
        #[arg(long, value_name = "ID")]
        re: Option<String>,
        /// On the host: human (the default) or system
        #[arg(long = "as")]
        as_: Option<String>,
    },
    /// Print the messages waiting, one JSON line each. They stay until
    /// acknowledged (`mime ack`, on the host)
    Inbox {
        /// On the host: whose: human (the default), system or a VM's id
        #[arg(long = "for")]
        for_: Option<String>,
        /// Only the messages after this id
        #[arg(long)]
        after: Option<String>,
    },
    /// On the host: remove the messages in an inbox up to and including an id
    Ack {
        /// Whose: human (the default), system or a VM's id
        #[arg(long = "for")]
        for_: Option<String>,
        #[arg(long)]
        upto: String,
    },
    /// Like inbox, but wait until there's a message
    Wait {
        #[arg(long = "for")]
        for_: Option<String>,
        /// Only the messages after this id
        #[arg(long)]
        after: Option<String>,
        /// Give up after this many seconds, with exit code 1
        #[arg(long)]
        timeout: Option<u64>,
    },
    /// On the host, as root: listen for VM ID, as ROLE, with the message types
    /// and channels on standard input: {"types": {NAME: SCHEMA}, "channels":
    /// [{"from", "to", "types"}], "closed": {TYPE: REASON}}
    Attach {
        vm: String,
        #[arg(long = "as", value_name = "ROLE")]
        role: String,
        /// The host the VM runs on. Without it, or with this host's name, the
        /// VM is here and its socket is bound here; with another's, nothing is
        /// bound: the instance's mime is told the VM is on that host, and
        /// accepts it through that host's relay only
        #[arg(long, value_name = "HOST", conflicts_with = "relay")]
        host: Option<String>,
        /// On a host with no mime of the instance: bind the VM's socket and
        /// hand it to `mime relay` (control socket under /run/mime-relay)
        #[arg(long)]
        relay: bool,
    },
    /// On the host, as root: stop listening for VM ID. Its messages stay
    Detach {
        vm: String,
        /// Stop `mime relay` listening for it, here, instead
        #[arg(long)]
        relay: bool,
    },
    /// On the host: the attached VMs
    Ls,
    /// The rooms this VM is in, with its rights
    Rooms,
    /// On the host, as root: rooms and their members
    Room {
        #[command(subcommand)]
        command: RoomCommand,
    },
    /// On the host, as root: the record, one JSON line per message, accepted
    /// or refused
    Log {
        /// Only messages from this endpoint: human, system, a role or a VM's id
        #[arg(long)]
        from: Option<String>,
        /// Only messages to this endpoint
        #[arg(long)]
        to: Option<String>,
        /// Only the message with this id
        #[arg(long)]
        id: Option<String>,
        /// Only the last N
        #[arg(short = 'n', long)]
        last: Option<usize>,
        /// Keep printing messages as they're recorded
        #[arg(long, short = 'f')]
        follow: bool,
        /// The record's directory (default: the instance's, under /var/lib/mime)
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Run the service
    Serve {
        #[arg(long, default_value = mime::STATE_DIR)]
        state: PathBuf,
        #[arg(long, default_value = mime::RUN_DIR)]
        run: PathBuf,
        /// Also listen on the viewer socket, for this group: it reads the
        /// record and sends answers and notes as the human, and nothing else
        #[arg(long, value_name = "GROUP")]
        viewer_group: Option<String>,
        /// Also let this group use the relay socket (`relay.sock`): it can
        /// open connections for VMs attached on a host, and nothing else
        #[arg(long, value_name = "GROUP")]
        relay_group: Option<String>,
        /// This host's name, for `ls` and `attach --host` (default: its hostname)
        #[arg(long, value_name = "HOST")]
        home_host: Option<String>,
    },
    /// On a host that isn't the instance's home: carry its VMs' connections
    /// to the instance's mime, over `ssh -T` to the `mime-relay` user there
    /// (`mime relay-serve` is its forced command). Run as the mime user; `mime
    /// attach --relay` hands it each VM's socket
    Relay {
        /// The SSH destination: mime-relay@home
        #[arg(long, value_name = "DEST")]
        to: String,
        /// The relay's private key
        #[arg(long, value_name = "FILE")]
        key: Option<PathBuf>,
        /// The ssh program
        #[arg(long, default_value = "ssh")]
        ssh: String,
        /// An ssh option, as `-o` takes it: KEY=VALUE. Repeatable
        #[arg(long, value_name = "OPTION")]
        ssh_option: Vec<String>,
        /// Where the control socket goes: DIR/NAME/control.sock
        #[arg(long, default_value = mime::RELAY_RUN_DIR)]
        run: PathBuf,
    },
    /// The forced command of a remote host's key: serve that host's relay
    /// over standard input and output, for VMs attached on it
    RelayServe {
        /// The host, as the key's `authorized_keys` line fixes it
        #[arg(long, value_name = "HOST")]
        host: String,
        /// Where the instance's relay socket is: DIR/NAME/relay.sock
        #[arg(long, default_value = mime::RUN_DIR)]
        run: PathBuf,
    },
}

#[derive(Subcommand)]
enum RoomCommand {
    /// Make a room (nothing changes if it's there)
    Create { name: String },
    /// Add MEMBER (human, or ROLE:VM-ID) with these rights, replacing any it had
    Join {
        name: String,
        member: String,
        /// Types it may post (implies reading)
        #[arg(long, value_delimiter = ',', value_name = "TYPE,..")]
        post: Vec<String>,
        /// It gets the room's posts
        #[arg(long)]
        read: bool,
        /// Types that wake it
        #[arg(long, value_delimiter = ',', value_name = "TYPE,..")]
        wake: Vec<String>,
    },
    /// Remove MEMBER
    Leave { name: String, member: String },
    /// No more posts; the record keeps the room
    Close { name: String },
    /// Every room, its members and their rights, as JSON
    Ls,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("mime: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> io::Result<ExitCode> {
    let instance = cli.instance;
    let instance = instance.as_deref();
    match cli.command {
        Command::Types { as_, type_ } => {
            let mut r = call(instance, &Request::Types { as_ }).await?;
            r.as_object_mut().map(|o| o.remove("ok"));
            if let Some(t) = type_ {
                r = one_type(&r, &t).map_err(io::Error::other)?;
            }
            println!("{}", serde_json::to_string_pretty(&r)?);
        }
        Command::Send {
            type_,
            to,
            refs,
            re,
            as_,
        } => {
            let mut text = String::new();
            io::stdin()
                .take(mime::BODY_LIMIT as u64 + 1)
                .read_to_string(&mut text)?;
            let body: Value = serde_json::from_str(&text).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("the body on standard input isn't JSON: {e}"),
                )
            })?;
            let r = call(
                instance,
                &Request::Send {
                    type_,
                    to,
                    refs,
                    re,
                    body,
                    as_,
                },
            )
            .await?;
            println!("{}", r["id"].as_str().unwrap_or_default());
        }
        Command::Inbox { for_, after } => {
            print_messages(&call(instance, &Request::Inbox { for_, after }).await?)?;
        }
        Command::Ack { for_, upto } => {
            call(instance, &Request::Ack { for_, upto }).await?;
        }
        Command::Wait {
            for_,
            after,
            timeout,
        } => {
            let r = call(
                instance,
                &Request::Wait {
                    for_,
                    after,
                    timeout_s: timeout,
                },
            )
            .await?;
            if print_messages(&r)? == 0 {
                eprintln!("mime: no message within {}s", timeout.unwrap_or_default());
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Attach {
            vm,
            role,
            host,
            relay,
        } => attach(instance, &vm, role, host, relay).await?,
        Command::Detach { vm, relay } => {
            let path = if relay {
                relay_control(instance)?
            } else {
                control(instance)?
            };
            mime::client::detach(&path, &vm)?
        }
        Command::Ls => {
            let r = call(instance, &Request::Ls).await?;
            println!("{:<10}  {:<10}  HOST", "VM", "ROLE");
            let home = r["home"].as_str().unwrap_or("");
            for v in r["vms"].as_array().into_iter().flatten() {
                println!(
                    "{:<10}  {:<10}  {}",
                    v["vm"].as_str().unwrap_or(""),
                    v["role"].as_str().unwrap_or(""),
                    v["host"].as_str().unwrap_or(home)
                );
            }
        }
        Command::Rooms => {
            let mut r = call(instance, &Request::Rooms).await?;
            r.as_object_mut().map(|o| o.remove("ok"));
            println!("{}", serde_json::to_string_pretty(&r)?);
        }
        Command::Room { command } => {
            let req = match command {
                RoomCommand::Create { name } => Request::RoomCreate { name },
                RoomCommand::Join {
                    name,
                    member,
                    post,
                    read,
                    wake,
                } => Request::RoomJoin {
                    name,
                    member,
                    post,
                    read,
                    wake,
                },
                RoomCommand::Leave { name, member } => Request::RoomLeave { name, member },
                RoomCommand::Close { name } => Request::RoomClose { name },
                RoomCommand::Ls => Request::RoomLs,
            };
            control(instance)?;
            let mut r = call(instance, &req).await?;
            if r.get("rooms").is_some() {
                r.as_object_mut().map(|o| o.remove("ok"));
                println!("{}", serde_json::to_string_pretty(&r)?);
            }
        }
        Command::Log {
            from,
            to,
            id,
            last,
            follow,
            dir,
        } => {
            let dir = match dir {
                Some(d) => d,
                None => record_dir(instance)?,
            };
            log(&dir, from, to, id, last, follow).await?
        }
        Command::Serve {
            state,
            run,
            viewer_group,
            relay_group,
            home_host,
        } => {
            if instance.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "serve takes --state and --run, not --instance",
                ));
            }
            let viewer_group = viewer_group.map(|g| group_id(&g)).transpose()?;
            let relay_group = relay_group.map(|g| group_id(&g)).transpose()?;
            let paths = mime::serve::Paths {
                state,
                run,
                viewer_group,
            };
            tokio::select! {
                r = mime::serve::serve_with(paths, mime::serve::Options { relay_group, home_host }) => r?,
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        Command::Relay {
            to,
            key,
            ssh,
            ssh_option,
            run,
        } => {
            let name = mime::client::instance_name(Path::new(mime::RELAY_RUN_DIR), instance);
            // The directory may not exist yet, on a first start: the name
            // then has to be given.
            let name = match (instance, name) {
                (Some(n), _) => n.to_string(),
                (None, Ok(n)) => n,
                (None, Err(e)) => return Err(io::Error::new(io::ErrorKind::InvalidInput, e)),
            };
            let opts = mime::relay::Options {
                run: run.join(&name),
                instance: name,
                to,
                key,
                ssh,
                ssh_options: ssh_option,
                connect: None,
            };
            tokio::select! {
                r = mime::relay::relay(opts) => r?,
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        Command::RelayServe { host, run } => {
            let name = instance.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "relay-serve takes --instance NAME",
                )
            })?;
            if name.is_empty() || name.starts_with('.') || name.contains('/') {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{name:?} isn't an instance's name"),
                ));
            }
            if !mime::config::is_host(&host) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{host:?} isn't a host's name"),
                ));
            }
            let socket = run.join(name).join(mime::RELAY);
            mime::relay::relay_serve(tokio::io::stdin(), tokio::io::stdout(), socket, host).await?
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The `mime types` answer narrowed to the one type `t` the caller may send:
/// who it goes to, and its schema.
fn one_type(r: &Value, t: &str) -> Result<Value, String> {
    let sends: Vec<&Value> = r["send"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["type"] == t)
        .collect();
    if sends.is_empty() {
        let all: Vec<&str> = r["send"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["type"].as_str())
            .collect();
        return Err(format!(
            "failed: you may not send a type {t:?}: no such type, or no channel lets you send it; you may send: {}",
            if all.is_empty() {
                "nothing".into()
            } else {
                all.join(", ")
            }
        ));
    }
    Ok(serde_json::json!({ "send": sends }))
}

/// A group's id, from /etc/group.
fn group_id(name: &str) -> io::Result<u32> {
    fs::read_to_string("/etc/group")?
        .lines()
        .find_map(|l| {
            let mut f = l.split(':');
            (f.next() == Some(name)).then(|| f.nth(1)?.parse().ok())?
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no group {name}")))
}

fn print_messages(r: &Value) -> io::Result<usize> {
    let messages = r["messages"].as_array().cloned().unwrap_or_default();
    let mut out = io::stdout().lock();
    for m in &messages {
        writeln!(out, "{}", serde_json::to_string(m)?)?;
    }
    Ok(messages.len())
}

/// Where requests go: `MIME_SOCKET` if set; on the host, to the control
/// socket of the instance (`--instance`, or the host's only one); in a VM
/// (none), over vsock.
fn socket(instance: Option<&str>) -> io::Result<Option<PathBuf>> {
    if let Some(p) = std::env::var_os("MIME_SOCKET") {
        return Ok(Some(p.into()));
    }
    mime::client::control_socket(Path::new(mime::RUN_DIR), instance)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}

/// Sends `req` and returns the response, or its error as an `Err`.
async fn call(instance: Option<&str>, req: &Request) -> io::Result<Value> {
    let response = match socket(instance)? {
        Some(path) => {
            let req = req.clone();
            tokio::task::spawn_blocking(move || mime::client::request(&path, &req, None))
                .await
                .map_err(io::Error::other)??
        }
        None => {
            let unreachable = |e: io::Error| {
                io::Error::new(
                    e.kind(),
                    format!(
                        "can't reach the bus ({e}): this VM isn't attached, or mime isn't running on the host"
                    ),
                )
            };
            let mut line = serde_json::to_vec(req)?;
            line.push(b'\n');
            let mut stream = VsockStream::connect(VsockAddr::new(VMADDR_CID_HOST, mime::PORT))
                .await
                .map_err(unreachable)?;
            AsyncWriteExt::write_all(&mut stream, &line)
                .await
                .map_err(unreachable)?;
            let mut response = String::new();
            tokio::io::BufReader::new(stream)
                .read_line(&mut response)
                .await
                .map_err(unreachable)?;
            mime::client::parse_response(&response)?
        }
    };
    if response["ok"] == Value::Bool(true) {
        Ok(response)
    } else {
        let reason = response["error"].as_str().unwrap_or("no reason given");
        let kind = if matches!(req, Request::Send { .. }) {
            "refused"
        } else {
            "failed"
        };
        Err(io::Error::other(format!("{kind}: {reason}")))
    }
}

/// The control socket, for the commands that only the host has.
fn control(instance: Option<&str>) -> io::Result<PathBuf> {
    socket(instance)?.ok_or_else(|| {
        io::Error::other("this command is for the host: it needs the host's mime, not a VM's")
    })
}

/// The instance's record: under its state directory.
fn record_dir(instance: Option<&str>) -> io::Result<PathBuf> {
    let name = mime::client::instance_name(Path::new(mime::RUN_DIR), instance)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    Ok(Path::new(mime::STATE_DIR).join(name).join("record"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Channels {
    types: std::collections::BTreeMap<String, Value>,
    channels: Vec<proto::Channel>,
    #[serde(default)]
    closed: std::collections::BTreeMap<String, String>,
}

/// The control socket of `mime relay` on this host, for the instance.
fn relay_control(instance: Option<&str>) -> io::Result<PathBuf> {
    mime::client::control_socket(Path::new(mime::RELAY_RUN_DIR), instance)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?
        .ok_or_else(|| {
            io::Error::other(format!(
                "no relay runs here ({} doesn't exist)",
                mime::RELAY_RUN_DIR
            ))
        })
}

/// Attaches VM `vm` as `role`, with the channels on standard input: here,
/// to the instance's mime; to `mime relay` with `relay`; or, with a `host`
/// that isn't this one, only as a record that it runs there.
async fn attach(
    instance: Option<&str>,
    vm: &str,
    role: String,
    host: Option<String>,
    relay: bool,
) -> io::Result<()> {
    let mut text = String::new();
    io::stdin()
        .take(proto::CONTROL_LINE_LIMIT as u64)
        .read_to_string(&mut text)?;
    let Channels {
        types,
        channels,
        closed,
    } = serde_json::from_str(&text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the channels on standard input: {e}"),
        )
    })?;
    let config = Config {
        role,
        types,
        channels,
        closed,
    };
    if let Some(host) = host {
        // The service knows which host is its own.
        if !mime::client::is_home(&control(instance)?, &host)? {
            let req = Request::AttachRemote {
                vm: vm.into(),
                host,
                config,
            };
            return mime::client::attach_remote(&control(instance)?, &req);
        }
    }
    let path = if relay {
        relay_control(instance)?
    } else {
        control(instance)?
    };
    let vm = jete::vm::Vm::load(&jete::vm::Host::default(), vm)?;
    mime::client::attach(&path, &vm, config)
}

/// Whether `endpoint`, as the record names it (`role:id`, `human`), is the
/// one `want` names: the same, its role, or its VM's id.
fn names(endpoint: &str, want: &str) -> bool {
    endpoint == want
        || endpoint
            .split_once(':')
            .is_some_and(|(role, id)| role == want || id == want)
}

async fn log(
    dir: &Path,
    from: Option<String>,
    to: Option<String>,
    id: Option<String>,
    last: Option<usize>,
    follow: bool,
) -> io::Result<()> {
    let matches = |line: &str| -> bool {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        let field = |k: &str| v[k].as_str().unwrap_or("").to_string();
        from.as_ref().is_none_or(|f| names(&field("from"), f))
            && to.as_ref().is_none_or(|t| names(&field("to"), t))
            && id.as_ref().is_none_or(|i| field("id") == *i)
    };
    let mut days: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    days.sort();
    let mut lines = Vec::new();
    for day in &days {
        for line in fs::read_to_string(day)?.lines() {
            if matches(line) {
                lines.push(line.to_string());
            }
        }
    }
    let skip = last.map_or(0, |n| lines.len().saturating_sub(n));
    let mut out = io::stdout().lock();
    for line in &lines[skip..] {
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    drop(out);
    if !follow {
        return Ok(());
    }
    // Follows the newest day's file, and the next one once it appears.
    let mut current = days.last().cloned();
    let mut pos = current
        .as_ref()
        .map_or(0, |p| fs::metadata(p).map_or(0, |m| m.len()));
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Some(p) = &current {
            let bytes = fs::read(p)?;
            if (bytes.len() as u64) > pos {
                let new = String::from_utf8_lossy(&bytes[pos as usize..]).to_string();
                // Only whole lines; the rest waits for the next look.
                let whole = new.rfind('\n').map_or(0, |i| i + 1);
                let mut out = io::stdout().lock();
                for line in new[..whole].lines().filter(|l| matches(l)) {
                    writeln!(out, "{line}")?;
                }
                out.flush()?;
                pos += whole as u64;
            }
        }
        let newest = fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .max();
        if newest.is_some() && newest > current {
            current = newest;
            pos = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_type_prints_only_that_type() {
        let r = json!({"as": "worker:1", "send": [
            {"type": "ready-for-review", "to": "system", "schema": {"x": 1}},
            {"type": "question", "to": "human", "schema": {}}],
            "receive": [{"type": "task", "from": "system"}]});
        let one = one_type(&r, "ready-for-review").unwrap();
        assert_eq!(one["send"].as_array().unwrap().len(), 1);
        assert_eq!(one["send"][0]["to"], "system");
        assert!(one.get("receive").is_none());
        let e = one_type(&r, "task").unwrap_err();
        assert!(e.contains("may not send") && e.contains("question"), "{e}");
    }
}
