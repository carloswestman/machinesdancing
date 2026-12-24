//! jete: boot, use and remove jailed Firecracker VMs.
//!
//! Runs as root (the jailer needs it). Every command works directly on the
//! host's state in /var/lib/vms; there is no daemon yet.

use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use jete::agent::{self, AGENT_PORT};
use jete::images;
use jete::net::{Cidr, NetSpec};
use jete::vm::{self, Host, Spec, Vm};
use jete_protocol::{Exec, ExitStatus, WindowSize};
use rustix::termios;
use tokio::sync::mpsc;

#[derive(Parser)]
#[command(
    name = "jete",
    bin_name = "jete",
    version,
    about = "Fast Firecracker VM manager"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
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
        #[arg(long, default_value = "/var/lib/vms/images/rootfs")]
        dir: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if !rustix::process::geteuid().is_root() {
        eprintln!("jete: must run as root (the jailer needs it); try sudo");
        return ExitCode::from(1);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("cannot start the async runtime");
    match runtime.block_on(run(cli.command)) {
        // Exit right away: a read of stdin may still be blocked on a thread
        // that would otherwise hold the process open.
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("jete: {e}");
            ExitCode::from(1)
        }
    }
}

async fn run(command: Command) -> io::Result<i32> {
    let host = Host::default();
    match command {
        Command::Run {
            kernel,
            rootfs,
            vcpus,
            mem,
            allow,
            host_port,
            dns,
            egress_proxy,
            json,
        } => {
            let network = if allow.is_empty() && host_port.is_empty() && egress_proxy.is_none() {
                if dns.is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "--dns needs a network: add --allow or --host-port",
                    ));
                }
                None
            } else {
                Some(NetSpec {
                    allow,
                    host_ports: host_port,
                    dns,
                    egress_proxy,
                })
            };
            let defaults = Spec::default();
            let spec = Spec {
                kernel: kernel.unwrap_or(defaults.kernel),
                rootfs: rootfs.unwrap_or(defaults.rootfs),
                vcpus,
                mem_mib: mem,
                network,
            };
            let vm = Vm::start(&host, &spec).await?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&vm).map_err(io::Error::other)?
                );
            } else {
                println!("{}", vm.id);
                eprintln!("ready in {} ms", vm.ready_ms.unwrap_or_default());
            }
            Ok(0)
        }
        Command::Ls { json } => {
            let mut vms = vm::list(&host)?;
            // The record says what jete last did; the process says what is.
            for vm in &mut vms {
                vm.state = vm.state();
            }
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&vms).map_err(io::Error::other)?
                );
                return Ok(0);
            }
            println!(
                "{:<10} {:<8} {:>5} {:>8} {:>9}  ADDRESS",
                "ID", "STATE", "VCPUS", "MEM MiB", "READY ms"
            );
            for vm in vms {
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
        Command::Stop { id } => {
            let mut vm = Vm::load(&host, &id)?;
            let out = vm.stop().await?;
            for warning in &out.warnings {
                eprintln!("jete: {id}: {warning}");
            }
            if out.already_stopped {
                eprintln!("jete: VM {id} is already stopped");
            } else if out.clean {
                eprintln!("shut down cleanly in {} ms", out.took.as_millis());
            } else {
                eprintln!(
                    "killed after {} ms (no clean shutdown)",
                    out.took.as_millis()
                );
            }
            println!("{id}");
            Ok(0)
        }
        Command::Start { id, json } => {
            let mut vm = Vm::load(&host, &id)?;
            vm.restart(&host).await?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&vm).map_err(io::Error::other)?
                );
            } else {
                println!("{}", vm.id);
                eprintln!("ready in {} ms", vm.ready_ms.unwrap_or_default());
            }
            Ok(0)
        }
        Command::Exec { id, command } => {
            let vm = running(&host, &id)?;
            let stream = agent::connect(&vm.vsock, AGENT_PORT).await?;
            let exec = Exec {
                argv: command,
                env: Vec::new(),
                cwd: None,
                tty: None,
            };
            let status = agent::exec(
                stream,
                exec,
                tokio::io::stdin(),
                tokio::io::stdout(),
                tokio::io::stderr(),
                None,
            )
            .await?;
            Ok(exit_code(status))
        }
        Command::Shell { id } => {
            let vm = running(&host, &id)?;
            shell(&vm).await
        }
        Command::Images(ImagesCommand::Prune { keep, dry_run, dir }) => {
            prune(&host, &dir, keep, dry_run)
        }
        Command::Rm { ids } => {
            let mut failed = false;
            for id in ids {
                match Vm::load(&host, &id).and_then(|vm| vm.remove()) {
                    Ok(()) => println!("{id}"),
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

fn prune(host: &Host, dir: &std::path::Path, keep: usize, dry_run: bool) -> io::Result<i32> {
    let listing = images::list_dir(dir)?;
    let used = images::in_use(host, dir)?;
    let plan = images::plan(&listing, &used, keep);
    if let Some(why) = &plan.refused {
        return Err(io::Error::other(why.clone()));
    }
    for (name, why) in &plan.keep {
        println!("keep    {name}  ({why})");
    }
    for name in &plan.remove {
        let verb = if dry_run { "would remove" } else { "remove" };
        println!("{verb} {name}  (and {})", images::manifest_name(name));
    }
    if dry_run {
        println!(
            "dry run: {} kept, {} would be removed",
            plan.keep.len(),
            plan.remove.len()
        );
        return Ok(0);
    }
    let freed = images::remove(dir, &plan)?;
    println!(
        "{} kept, {} removed, {:.1} GiB freed",
        plan.keep.len(),
        plan.remove.len(),
        freed as f64 / (1u64 << 30) as f64
    );
    Ok(0)
}

fn running(host: &Host, id: &str) -> io::Result<Vm> {
    let vm = Vm::load(host, id)?;
    if !vm.is_running() {
        return Err(io::Error::other(format!("VM {id} is not running")));
    }
    Ok(vm)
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

async fn shell(vm: &Vm) -> io::Result<i32> {
    let stdin = std::io::stdin();
    if !termios::isatty(&stdin) {
        return Err(io::Error::other(
            "shell needs a terminal; use exec for scripts",
        ));
    }
    let size = window_size()?;
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into());
    let exec = Exec {
        argv: vec!["/bin/bash".into(), "--login".into()],
        env: vec![("TERM".into(), term)],
        cwd: None,
        tty: Some(size),
    };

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

    let stream = agent::connect(&vm.vsock, AGENT_PORT).await?;
    let raw = RawMode::enter()?;
    let status = agent::exec(
        stream,
        exec,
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
