//! jete: boot, use and remove jailed Firecracker VMs.
//!
//! `jete serve` is the daemon, run as root by `jete.service` (the jailer needs
//! it): it owns the host's VMs and listens on a Unix socket. Every other
//! command is a client of that socket, so it needs no root, only the socket's
//! group.

use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use jete::net::Cidr;
use jete::vm::{Host, Vm};
use jete::{client, daemon, images};
use jete_protocol::{
    DaemonOp, Exec, ExitStatus, PruneReply, PruneSpec, RunSpec, SOCKET, StopReply, WindowSize,
};
use rustix::termios;
use tokio::sync::mpsc;

/// jete's configuration, which the daemon reads at start.
const CONFIG: &str = "/etc/jete/jete.toml";

/// What the configuration file may say.
#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Config {
    /// The most VMs the host runs at once. None: no limit.
    max_vms: Option<usize>,
}

fn read_config(path: &Path) -> io::Result<Config> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(io::Error::new(e.kind(), format!("{}: {e}", path.display()))),
    };
    toml::from_str(&text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", path.display()),
        )
    })
}

#[derive(Parser)]
#[command(
    name = "jete",
    bin_name = "jete",
    version,
    about = "Fast Firecracker VM manager"
)]
struct Cli {
    /// The daemon's socket [default: $JETE_SOCKET, or /run/jete/jete.sock]
    #[arg(long, global = true)]
    socket: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the daemon: own the host's VMs and serve the other commands on the
    /// socket. Runs as root; `jete.service` does.
    Serve {
        /// Give the socket to this group (mode 0660)
        #[arg(long, default_value = "jete")]
        group: String,
        /// The configuration file, read at start; may be missing
        #[arg(long, default_value = CONFIG)]
        config: PathBuf,
    },
    /// Boot a VM and wait until it is ready. Prints its id.
    Run {
        /// Guest kernel [default: /var/lib/vms/images/kernels/vmlinux]
        #[arg(long)]
        kernel: Option<PathBuf>,
        /// Root filesystem image [default: /var/lib/vms/images/rootfs/ubuntu-26.04.ext4]
        #[arg(long)]
        rootfs: Option<PathBuf>,
        /// Virtual CPUs
        #[arg(long, default_value_t = 2)]
        vcpus: u8,
        /// Guest memory in MiB
        #[arg(long, default_value_t = 512)]
        mem: u32,
        /// Give the VM a network that may reach this IPv4 address or CIDR
        /// block, any port. Repeatable. Without --allow, --host-port or
        /// --egress-proxy, the VM has no network at all.
        #[arg(long, value_name = "ADDRESS")]
        allow: Vec<Cidr>,
        /// Give the VM a network that may reach this TCP or UDP port on the
        /// host side of its link. Repeatable.
        #[arg(long, value_name = "PORT")]
        host_port: Vec<u16>,
        /// The guest's DNS resolver; must be reachable through --allow or
        /// --host-port
        #[arg(long, value_name = "ADDRESS")]
        dns: Option<Ipv4Addr>,
        /// Give the VM a network whose TCP and DNS, to any destination, all
        /// go to this port on the host side of its link, and nothing else
        /// leaves it. The proxy listening there decides what goes further.
        #[arg(long, value_name = "PORT", conflicts_with_all = ["allow", "host_port", "dns"])]
        egress_proxy: Option<u16>,
        /// Print the VM's record as JSON
        #[arg(long)]
        json: bool,
    },
    /// List VMs.
    Ls {
        /// Print the records as JSON
        #[arg(long)]
        json: bool,
    },
    /// Print a VM's record as JSON.
    Inspect { id: String },
    /// Print a line for each change to a VM (started, stopped, exited,
    /// removed) until interrupted.
    Events {
        /// One JSON object per line
        #[arg(long)]
        json: bool,
    },
    /// Run a command in a VM, passing stdin, stdout, stderr and the exit code
    /// through.
    Exec {
        id: String,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Open an interactive shell in a VM.
    Shell { id: String },
    /// Shut a VM down cleanly and keep its disk, id, user and address. Start
    /// it again with `start`; `rm` removes it for good.
    Stop { id: String },
    /// Boot a stopped VM again from its disk. Prints its id.
    Start {
        id: String,
        /// Print the VM's record as JSON
        #[arg(long)]
        json: bool,
    },
    /// Stop VMs and delete them, with everything they used.
    Rm {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Manage root filesystem images.
    #[command(subcommand, alias = "image")]
    Images(ImagesCommand),
}

#[derive(Subcommand)]
enum ImagesCommand {
    /// Remove old root filesystem images and their manifests. Keeps the image
    /// the ubuntu-<version>.ext4 link points at, the newest others to roll
    /// back to, and every image a VM's record names, running or stopped.
    Prune {
        /// How many images besides the current and the VMs' to keep
        #[arg(long, default_value_t = images::DEFAULT_KEEP)]
        keep: usize,
        /// Only print what would be removed
        #[arg(long)]
        dry_run: bool,
        /// The image directory
        #[arg(long, default_value = images::DEFAULT_DIR)]
        dir: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let serving = matches!(cli.command, Command::Serve { .. });
    if serving && !rustix::process::geteuid().is_root() {
        eprintln!("jete: serve must run as root (the jailer needs it); try sudo");
        return ExitCode::from(1);
    }
    let mut runtime = if serving {
        tokio::runtime::Builder::new_multi_thread()
    } else {
        tokio::runtime::Builder::new_current_thread()
    };
    let runtime = runtime
        .enable_all()
        .build()
        .expect("cannot start the async runtime");
    let socket = cli
        .socket
        .or_else(|| std::env::var_os("JETE_SOCKET").map(PathBuf::from))
        .unwrap_or_else(|| SOCKET.into());
    match runtime.block_on(run(socket, cli.command)) {
        // Exit right away: a read of stdin may still be blocked on a thread
        // that would otherwise hold the process open.
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("jete: {e}");
            // The host is full: tell it apart from a failure.
            if e.kind() == io::ErrorKind::QuotaExceeded {
                return ExitCode::from(jete_protocol::EXIT_NO_SLOT as u8);
            }
            ExitCode::from(1)
        }
    }
}

fn json<T: serde::Serialize>(value: &T) -> io::Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(io::Error::other)?
    );
    Ok(())
}

async fn serve(socket: &Path, group: &str, config: &Path) -> io::Result<i32> {
    let config = read_config(config)?;
    let daemon = daemon::Daemon::with_limit(Host::default(), config.max_vms)?;
    let listener = daemon::bind(socket, Some(group))?;
    match config.max_vms {
        Some(max) => eprintln!("jete: serving on {} (max_vms {max})", socket.display()),
        None => eprintln!("jete: serving on {}", socket.display()),
    }
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let result = tokio::select! {
        result = daemon.serve(listener) => result.map(|()| 0),
        _ = term.recv() => Ok(0),
        _ = tokio::signal::ctrl_c() => Ok(0),
    };
    // The VMs keep running; what ends is the sessions in progress.
    let _ = std::fs::remove_file(socket);
    result
}

async fn run(socket: PathBuf, command: Command) -> io::Result<i32> {
    let socket = socket.as_path();
    match command {
        Command::Serve { group, config } => serve(socket, &group, &config).await,
        Command::Run {
            kernel,
            rootfs,
            vcpus,
            mem,
            allow,
            host_port,
            dns,
            egress_proxy,
            json: as_json,
        } => {
            let spec = RunSpec {
                kernel: kernel.map(|p| p.to_string_lossy().into_owned()),
                rootfs: rootfs.map(|p| p.to_string_lossy().into_owned()),
                vcpus,
                mem_mib: mem,
                allow: allow.iter().map(Cidr::to_string).collect(),
                host_ports: host_port,
                dns: dns.map(|d| d.to_string()),
                egress_proxy,
            };
            let vm: Vm = client::call(socket, DaemonOp::Run(spec)).await?;
            if as_json {
                json(&vm)?;
            } else {
                println!("{}", vm.id);
                eprintln!("ready in {} ms", vm.ready_ms.unwrap_or_default());
            }
            Ok(0)
        }
        Command::Ls { json: as_json } => {
            let listing: daemon::Listing = client::call(socket, DaemonOp::Ls).await?;
            if as_json {
                json(&listing)?;
                return Ok(0);
            }
            println!(
                "{:<10} {:<8} {:>5} {:>8} {:>9}  ADDRESS",
                "ID", "STATE", "VCPUS", "MEM MiB", "READY ms"
            );
            for vm in listing.vms {
                let state = vm.state.as_str();
                let ready = vm.ready_ms.map_or("-".into(), |ms| ms.to_string());
                let address = vm
                    .network
                    .as_ref()
                    .map_or("-".into(), |net| net.guest.to_string());
                println!(
                    "{:<10} {:<8} {:>5} {:>8} {:>9}  {}",
                    vm.id, state, vm.vcpus, vm.mem_mib, ready, address
                );
            }
            Ok(0)
        }
        Command::Inspect { id } => {
            let vm: Vm = client::call(socket, DaemonOp::Inspect { id }).await?;
            json(&vm)?;
            Ok(0)
        }
        Command::Events { json: as_json } => {
            client::events(socket, |event| {
                let line = if as_json {
                    serde_json::to_string(&event).map_err(io::Error::other)?
                } else {
                    format!("{} {}", event.id, event.event.as_str())
                };
                let mut out = io::stdout().lock();
                writeln!(out, "{line}")?;
                out.flush()
            })
            .await?;
            Ok(0)
        }
        Command::Stop { id } => {
            let out: StopReply = client::call(socket, DaemonOp::Stop { id: id.clone() }).await?;
            for warning in &out.warnings {
                eprintln!("jete: {id}: {warning}");
            }
            if out.already_stopped {
                eprintln!("jete: VM {id} is already stopped");
            } else if out.clean {
                eprintln!("shut down cleanly in {} ms", out.took_ms);
            } else {
                eprintln!("killed after {} ms (no clean shutdown)", out.took_ms);
            }
            println!("{id}");
            Ok(0)
        }
        Command::Start { id, json: as_json } => {
            let vm: Vm = client::call(socket, DaemonOp::Start { id }).await?;
            if as_json {
                json(&vm)?;
            } else {
                println!("{}", vm.id);
                eprintln!("ready in {} ms", vm.ready_ms.unwrap_or_default());
            }
            Ok(0)
        }
        Command::Exec { id, command } => {
            let exec = Exec {
                argv: command,
                env: Vec::new(),
                cwd: None,
                tty: None,
            };
            let status = client::session(
                socket,
                DaemonOp::Exec { id, exec },
                tokio::io::stdin(),
                tokio::io::stdout(),
                tokio::io::stderr(),
                None,
            )
            .await?;
            Ok(exit_code(status))
        }
        Command::Shell { id } => shell(socket, id).await,
        Command::Images(ImagesCommand::Prune { keep, dry_run, dir }) => {
            let spec = PruneSpec {
                keep,
                dry_run,
                dir: Some(dir.to_string_lossy().into_owned()),
            };
            let reply: PruneReply = client::call(socket, DaemonOp::ImagesPrune(spec)).await?;
            for line in reply.lines {
                println!("{line}");
            }
            Ok(0)
        }
        Command::Rm { ids } => {
            let mut failed = false;
            for id in ids {
                match client::call::<String>(socket, DaemonOp::Rm { id: id.clone() }).await {
                    Ok(_) => println!("{id}"),
                    Err(e) => {
                        eprintln!("jete: {id}: {e}");
                        failed = true;
                    }
                }
            }
            Ok(i32::from(failed))
        }
    }
}

/// The process's exit code, or 128 plus the signal that killed it, as
/// shells report it.
fn exit_code(status: ExitStatus) -> i32 {
    match (status.code, status.signal) {
        (Some(code), _) => code,
        (None, Some(signal)) => 128 + signal,
        (None, None) => 1,
    }
}

async fn shell(socket: &Path, id: String) -> io::Result<i32> {
    let stdin = std::io::stdin();
    if !termios::isatty(&stdin) {
        return Err(io::Error::other(
            "shell needs a terminal; use exec for scripts",
        ));
    }
    let size = window_size()?;
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into());
    let op = DaemonOp::Shell { id, term, size };

    let (resize_tx, resize_rx) = mpsc::channel(4);
    let mut winch = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?;
    tokio::spawn(async move {
        while winch.recv().await.is_some() {
            if let Ok(size) = window_size()
                && resize_tx.send(size).await.is_err()
            {
                break;
            }
        }
    });

    let raw = RawMode::enter()?;
    let status = client::session(
        socket,
        op,
        tokio::io::stdin(),
        tokio::io::stdout(),
        tokio::io::sink(),
        Some(resize_rx),
    )
    .await;
    drop(raw);
    Ok(exit_code(status?))
}

fn window_size() -> io::Result<WindowSize> {
    let size = termios::tcgetwinsize(std::io::stdout())?;
    // Some terminals (script(1), serial lines) report 0x0; programs then
    // misbehave, so fall back to the classic size.
    if size.ws_row == 0 || size.ws_col == 0 {
        return Ok(WindowSize { rows: 24, cols: 80 });
    }
    Ok(WindowSize {
        rows: size.ws_row,
        cols: size.ws_col,
    })
}

/// The local terminal in raw mode, so every key goes to the guest's
/// terminal unchanged. Restored on drop.
struct RawMode(termios::Termios);

impl RawMode {
    fn enter() -> io::Result<RawMode> {
        let stdin = std::io::stdin();
        let original = termios::tcgetattr(&stdin)?;
        let mut raw = original.clone();
        raw.make_raw();
        termios::tcsetattr(&stdin, termios::OptionalActions::Now, &raw)?;
        Ok(RawMode(original))
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = termios::tcsetattr(std::io::stdin(), termios::OptionalActions::Now, &self.0);
        let _ = std::io::stdout().flush();
    }
}
