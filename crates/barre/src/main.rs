//! barre: the egress gateway service, and the commands that manage its
//! policies. Policy commands run as root.

use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use barre::ca::{self, Ca};
use barre::credentials;
use barre::endpoints::{self, Endpoints};
use barre::policy::{self, Policy};
use barre::record;
use barre::rules::Rule;
use barre::serve::{self, Config};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "barre",
    bin_name = "barre",
    version,
    about = "Egress gateway for jete's VMs: allows each connection by name"
)]
struct Cli {
    /// Where policies are kept
    #[arg(long, global = true, default_value = policy::DIR)]
    policies: PathBuf,
    /// Where credentials are kept
    #[arg(long, global = true, default_value = credentials::DIR)]
    credentials: PathBuf,
    /// The declared endpoints
    #[arg(long, global = true, default_value = endpoints::FILE)]
    endpoints: PathBuf,
    /// Where the certificate authority is kept
    #[arg(long, global = true, default_value = ca::DIR)]
    ca: PathBuf,
    /// Where the record of barre's lines is kept
    #[arg(long, global = true, default_value = record::DIR)]
    record: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the gateway
    Serve {
        /// The port VMs' traffic is redirected to (jete run --egress-proxy)
        #[arg(long, default_value_t = 15001)]
        port: u16,
        /// Also listen here for viewers of the log: recent and follow, read
        /// only
        #[arg(long, value_name = "PATH")]
        viewer: Option<PathBuf>,
        /// The viewer socket's group
        #[arg(long, value_name = "GROUP", requires = "viewer")]
        viewer_group: Option<String>,
        /// Delete the record's daily files older than this many days
        #[arg(long, value_name = "DAYS", default_value_t = 90)]
        keep_days: u32,
    },
    /// The record of barre's lines, as JSON lines, oldest first. Needs
    /// the record's group, or root.
    Log {
        /// Only this VM's lines
        #[arg(long)]
        vm: Option<String>,
        /// Only lines since then: a time (2026-12-24T10:00:00Z) or how long
        /// ago (90s, 30m, 6h, 2d)
        #[arg(long, value_name = "WHEN")]
        since: Option<String>,
        /// Only refused connections and lookups
        #[arg(long)]
        refused: bool,
    },
    /// Let the VM behind ADDRESS reach these destinations, replacing what
    /// it had. A rule is NAME, *.NAME or ADDRESS[/PREFIX], then optionally
    /// :PORT[,PORT...]; port 443 by default. NAME@CREDENTIAL, on 443 only,
    /// has barre set that credential on its requests.
    Allow {
        /// The VM's host-side address
        address: Ipv4Addr,
        /// The VM's id, for the logs
        #[arg(long)]
        vm: String,
        #[arg(value_name = "RULE")]
        rules: Vec<Rule>,
    },
    /// Remove the policy and credentials for ADDRESS: the VM behind it
    /// reaches nothing
    Revoke { address: Ipv4Addr },
    /// Set credential NAME for a VM, from one `Header: value` line on
    /// standard input, replacing it; or remove it with --rm
    Credential {
        /// The VM's host-side address, or its id
        vm: String,
        name: String,
        #[arg(long)]
        rm: bool,
    },
    /// The forced command of the `agent-credentials` SSH user on a host
    /// that isn't the home host: sets the credential `VM NAME` that sshd
    /// reports in SSH_ORIGINAL_COMMAND, the value on standard input. Only a
    /// VM running here, and a name its policy gives a credential
    CredentialServe,
    /// The forced command of the `webapp` SSH user on a host that isn't the
    /// home host: connects to this host's viewer socket and copies standard
    /// input and output both ways. What a viewer may ask is what the socket
    /// accepts
    ViewerProxy {
        /// The viewer socket
        #[arg(
            long,
            value_name = "PATH",
            default_value = "/run/barre/viewer/viewer.sock"
        )]
        socket: PathBuf,
    },
    /// The certificate authority for names with credentials
    #[command(subcommand)]
    Ca(CaCommand),
    /// List policies
    Ls,
    /// List the declared endpoints, by name, one a line
    Endpoints,
}

#[derive(Subcommand)]
enum CaCommand {
    /// Make it, unless there is one
    Init,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("barre: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A group's id, from /etc/group.
fn group_id(name: &str) -> io::Result<u32> {
    std::fs::read_to_string("/etc/group")?
        .lines()
        .find_map(|l| {
            let mut f = l.split(':');
            (f.next() == Some(name)).then(|| f.nth(1)?.parse().ok())?
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no group {name}")))
}

async fn run(cli: Cli) -> io::Result<()> {
    let dir = cli.policies;
    let creds = cli.credentials;
    match cli.command {
        Command::Serve {
            port,
            viewer,
            viewer_group,
            keep_days,
        } => {
            let ca = match Ca::load(&cli.ca) {
                Ok(ca) => Some(Arc::new(ca)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(io::Error::other(format!("{}: {e}", cli.ca.display()))),
            };
            let mut config = Config {
                policies: dir,
                credentials: creds,
                endpoints: cli.endpoints,
                ca,
                ..Config::new(port)
            };
            let rec = record::Record::open(&cli.record);
            prune_record(&rec, keep_days);
            {
                let rec = rec.clone();
                tokio::spawn(async move {
                    let mut day = tokio::time::interval(std::time::Duration::from_secs(86_400));
                    day.tick().await;
                    loop {
                        day.tick().await;
                        prune_record(&rec, keep_days);
                    }
                });
            }
            let v = barre::viewer::Viewer::new(rec.clone());
            config.log = v.log(config.log);
            if let Some(path) = viewer {
                let group = viewer_group.map(|g| group_id(&g)).transpose()?;
                let v = v.clone();
                tokio::spawn(async move {
                    if let Err(e) = barre::viewer::serve(v, &path, group).await {
                        eprintln!("barre: viewer socket {}: {e}", path.display());
                        std::process::exit(1);
                    }
                });
            }
            let r = tokio::select! {
                r = serve::serve(config) => r,
                _ = tokio::signal::ctrl_c() => Ok(()),
            };
            rec.flush();
            r
        }
        Command::Log { vm, since, refused } => {
            let after = since
                .map(|s| parse_since(&s, record::now_ms()).map(record::id_at))
                .transpose()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            let mut out = io::stdout().lock();
            let mut after = after;
            // In pages, so a long record isn't held at once.
            loop {
                let page = record::read_after(
                    &cli.record,
                    after.as_deref(),
                    vm.as_deref(),
                    refused,
                    10_000,
                )
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", cli.record.display())))?;
                for l in &page {
                    use std::io::Write;
                    writeln!(out, "{l}")?;
                }
                match page.last() {
                    Some(l) if page.len() == 10_000 => after = l["id"].as_str().map(String::from),
                    _ => return Ok(()),
                }
            }
        }
        Command::Allow { address, vm, rules } => {
            Endpoints::load(&cli.endpoints)
                .and_then(|e| e.check_rules(&rules))
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            let policy = Policy::new(address, &vm, rules)?;
            policy::write(&dir, address, &policy)?;
            prune(&dir, &creds)
        }
        Command::Revoke { address } => {
            policy::remove(&dir, address)?;
            credentials::remove_all(&creds, address)?;
            prune(&dir, &creds)
        }
        Command::Credential { vm, name, rm } => {
            prune(&dir, &creds)?;
            let address = find(&dir, &vm)?;
            if rm {
                return credentials::remove(&creds, address, &name);
            }
            let mut line = Vec::new();
            io::stdin().take(16 * 1024 + 1).read_to_end(&mut line)?;
            credentials::write(&creds, address, &name, &line)
        }
        Command::CredentialServe => barre::credential_serve::serve(
            &dir,
            &creds,
            std::env::var("SSH_ORIGINAL_COMMAND").ok().as_deref(),
            io::stdin(),
        ),
        Command::ViewerProxy { socket } => {
            let r =
                barre::viewer_proxy::proxy(&socket, tokio::io::stdin(), tokio::io::stdout()).await;
            // Exit here: a read of standard input that is still waiting
            // would hold the runtime's shutdown.
            if let Err(e) = &r {
                eprintln!("barre: {e}");
            }
            std::process::exit(i32::from(r.is_err()));
        }
        Command::Ca(CaCommand::Init) => {
            if ca::init(&cli.ca)? {
                eprintln!("barre: made {}", cli.ca.join("ca.crt").display());
            }
            Ok(())
        }
        Command::Endpoints => {
            let all = Endpoints::load(&cli.endpoints)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            for name in all.names() {
                println!("{name}");
            }
            Ok(())
        }
        Command::Ls => {
            prune(&dir, &creds)?;
            println!("{:<15}  {:<8}  RULES", "ADDRESS", "VM");
            for (addr, policy) in policy::read_all(&dir)? {
                match policy {
                    Ok(p) => {
                        let rules: Vec<String> = p.rules.iter().map(Rule::to_string).collect();
                        println!("{addr:<15}  {:<8}  {}", p.vm, rules.join(" "));
                    }
                    Err(e) => println!("{addr:<15}  {:<8}  unreadable: {e}", "-"),
                }
            }
            Ok(())
        }
    }
}

/// Deletes the record's files past `keep_days`; says if it can't.
fn prune_record(rec: &record::Record, keep_days: u32) {
    match rec.prune(record::now_ms(), keep_days) {
        Ok(0) => {}
        Ok(n) => eprintln!("barre: record: deleted {n} daily files older than {keep_days} days"),
        Err(e) => eprintln!("barre: record {}: {e}", rec.dir().display()),
    }
}

/// `--since`: a time, or how long before `now_ms`, as a time in milliseconds.
fn parse_since(s: &str, now_ms: u64) -> Result<u64, String> {
    if let Some(unit) = s.chars().last().filter(|c| c.is_ascii_alphabetic())
        && let Ok(n) = s[..s.len() - 1].parse::<u64>()
    {
        let ms = match unit {
            's' => 1000,
            'm' => 60_000,
            'h' => 3_600_000,
            'd' => 86_400_000,
            _ => return Err(format!("--since {s}: units are s, m, h, d")),
        };
        return Ok(now_ms.saturating_sub(n.saturating_mul(ms)));
    }
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .map(|t| (t.unix_timestamp_nanos() / 1_000_000).max(0) as u64)
        .map_err(|_| format!("--since {s}: a time like 2026-12-24T10:00:00Z, or 30m, 6h, 2d"))
}

/// Removes stale policies, and the credentials of addresses with no policy.
fn prune(dir: &Path, creds: &Path) -> io::Result<()> {
    policy::prune(dir)?;
    let live: Vec<Ipv4Addr> = policy::read_all(dir)?
        .into_iter()
        .filter(|(_, p)| p.is_ok())
        .map(|(a, _)| a)
        .collect();
    credentials::prune(creds, &live)
}

/// The address of the VM `vm` names: an address with a policy, or the id
/// of a VM with one.
fn find(dir: &Path, vm: &str) -> io::Result<Ipv4Addr> {
    let all = policy::read_all(dir)?;
    let found = if let Ok(addr) = vm.parse::<Ipv4Addr>() {
        all.iter().find(|(a, p)| *a == addr && p.is_ok())
    } else {
        all.iter()
            .find(|(_, p)| p.as_ref().is_ok_and(|p| p.vm == vm))
    };
    found.map(|(a, _)| *a).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("no policy for {vm}: barre allow it first"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since_is_a_time_or_how_long_ago() {
        assert_eq!(parse_since("30m", 10_000_000), Ok(8_200_000));
        assert_eq!(parse_since("2d", 10), Ok(0));
        assert_eq!(parse_since("1970-01-01T00:00:02Z", 0), Ok(2000));
        assert!(parse_since("2x", 0).is_err());
        assert!(parse_since("yesterday", 0).is_err());
    }
}
