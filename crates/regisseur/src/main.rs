//! regisseur: the control plane's command. `regisseur serve` is the service;
//! the rest are clients of its control socket, for root.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

#[derive(Parser)]
#[command(
    name = "regisseur",
    version,
    about = "The control plane: turns queued tickets into agents, and runs the work through its states"
)]
struct Cli {
    /// The instance whose regisseur to ask (ls, show, stop, follow):
    /// /run/regisseur/NAME/control.sock. May be left out when the host has
    /// one; REGISSEUR_SOCKET overrides it.
    #[arg(long, global = true, value_name = "NAME")]
    instance: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The tickets not finished, with their agents
    Ls {
        /// As JSON, one line
        #[arg(long)]
        json: bool,
        /// Also the N most recently finished tickets, newest first
        #[arg(long, value_name = "N")]
        finished: Option<u64>,
    },
    /// One ticket, as JSON
    Show { ticket: String },
    /// Stop a ticket's agents and cancel it, as the human
    Stop { ticket: String },
    /// Events as they happen, one JSON line each
    Follow,
    /// Check an instance's checkout and, if given, a work repo's tickets
    Check {
        /// The instance's checkout (named `dir`: `--instance` is the global
        /// option, and clap can't have both under one name)
        #[arg(value_name = "INSTANCE")]
        dir: PathBuf,
        #[arg(long)]
        work: Option<PathBuf>,
        /// Also a regisseur configuration (/etc/regisseur/NAME.toml): its
        /// hosts are checked as `serve` checks them
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Print the reference of the platform's message types, as Markdown
    /// (docs/design/message-types.md; scripts/gen-message-types writes it)
    MessageTypes,
    /// Run the service
    Serve {
        /// Its configuration: /etc/regisseur/NAME.toml
        #[arg(long)]
        config: PathBuf,
        /// Its state: /var/lib/regisseur/NAME
        #[arg(long)]
        state: PathBuf,
        /// Its sockets: /run/regisseur/NAME
        #[arg(long)]
        run: PathBuf,
        /// Also listen on the viewer socket, for this group: ls, show,
        /// follow, events and stop, nothing else
        #[arg(long, value_name = "GROUP")]
        viewer_group: Option<String>,
    },
}

/// The socket a client command asks: REGISSEUR_SOCKET, or the instance's.
fn socket(instance: Option<&str>) -> Result<PathBuf, String> {
    match std::env::var_os("REGISSEUR_SOCKET") {
        Some(s) => Ok(PathBuf::from(s)),
        None => regisseur::control_socket(Path::new(regisseur::RUN_DIR), instance),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("regisseur: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), String> {
    let instance = cli.instance;
    let ask = |req: Value| {
        let s = socket(instance.as_deref())?;
        regisseur::control::request(&s, &req).map_err(|e| e.to_string())
    };
    match cli.command {
        Command::Ls { json, finished } => {
            let mut req = json!({"op": "ls"});
            if let Some(n) = finished {
                req["finished"] = json!(n);
            }
            let r = ask(req)?;
            if json {
                println!("{}", r["tickets"]);
            } else {
                print_ls(&r["tickets"]);
            }
        }
        Command::Show { ticket } => {
            let r = ask(json!({"op": "show", "ticket": ticket}))?;
            println!("{}", serde_json::to_string_pretty(&r["ticket"]).unwrap());
        }
        Command::Stop { ticket } => {
            ask(json!({"op": "stop", "ticket": ticket}))?;
        }
        Command::Follow => {
            regisseur::control::follow(&socket(instance.as_deref())?).map_err(|e| e.to_string())?
        }
        Command::MessageTypes => print!("{}", regisseur::message_types::render()),
        Command::Check { dir, work, config } => {
            if let Some(path) = config {
                let c = regisseur::serve::Config::load(&path)?;
                let hosts: Vec<String> = c.host_list()?.into_iter().map(|h| h.name).collect();
                println!("{}: ok, hosts {hosts:?}", path.display());
            }
            let inst = regisseur::instance::Instance::load(&dir)?;
            println!(
                "{}: ok, roles {:?}",
                dir.display(),
                inst.roles.keys().collect::<Vec<_>>()
            );
            for w in inst.warnings() {
                eprintln!("warning: {w}");
            }
            // Only where the host's tool is: a laptop checking an instance
            // has no credentials directory to ask.
            if std::path::Path::new(regisseur::host::AGENT_CREDENTIALS).exists() {
                let host = regisseur::host::Host::new(&inst.name);
                for w in inst.static_warnings(&host).await {
                    eprintln!("warning: {w}");
                }
            }
            if inst.settings().post_reviews {
                println!(
                    "post_reviews: on: Post on a proposed review posts it as the App, which needs Pull requests: Read and write"
                );
            } else {
                println!("post_reviews: off: a proposed review is copied and posted by hand");
            }
            if let Some(w) = work {
                let c = regisseur::work::Checkout::new("", &w);
                let mut bad = 0;
                for (id, raw) in c.tickets() {
                    match regisseur::ticket::parse(&id, &raw) {
                        Ok(t) => match inst.assign(t.role.as_deref(), t.repo.as_deref()) {
                            Ok((role, repo)) => {
                                println!("{id}: {}, {role} on {repo}", t.state);
                                if !t.state.finished()
                                    && let Some(w) = regisseur::rooms::follower_warning(
                                        &inst,
                                        &role,
                                        &id,
                                        &t.followers,
                                    )
                                {
                                    eprintln!("warning: {w}");
                                }
                            }
                            Err(e) => {
                                bad += 1;
                                println!("{id}: {e}");
                            }
                        },
                        Err(e) => {
                            bad += 1;
                            println!("{id}: {e}");
                        }
                    }
                }
                let now = regisseur::clock::Clock::real().epoch() as i64;
                let mut broken = 0;
                for (name, raw) in c.schedules() {
                    match regisseur::schedule::Schedule::parse(&name, &raw)
                        .and_then(|s| inst.check_schedule(&s).map(|_| s))
                    {
                        Ok(s) => {
                            let next = regisseur::schedule::Timing::parse(&s.cron, &s.tz)
                                .ok()
                                .and_then(|t| t.after(now))
                                .map(regisseur::schedule::rfc3339);
                            println!(
                                "schedule {name}: {} {}, {}{}, next run {}",
                                s.cron,
                                s.tz,
                                s.state,
                                if s.paused { ", paused" } else { "" },
                                next.as_deref().unwrap_or("never")
                            );
                        }
                        Err(e) => {
                            broken += 1;
                            println!("schedule {name}: {e}");
                        }
                    }
                }
                if bad > 0 {
                    return Err(format!("{bad} tickets have problems"));
                }
                if broken > 0 {
                    return Err(format!("{broken} schedules have problems"));
                }
            }
        }
        Command::Serve {
            config,
            state,
            run,
            viewer_group,
        } => {
            let config = regisseur::serve::Config::load(&config)?;
            let viewer_group = viewer_group.map(|g| group_id(&g)).transpose()?;
            let paths = regisseur::serve::Paths {
                state,
                run,
                viewer_group,
            };
            regisseur::serve::run(config, paths).await?;
        }
    }
    Ok(())
}

/// A group's id, from /etc/group.
fn group_id(name: &str) -> Result<u32, String> {
    std::fs::read_to_string("/etc/group")
        .map_err(|e| format!("/etc/group: {e}"))?
        .lines()
        .find_map(|l| {
            let mut f = l.split(':');
            (f.next() == Some(name)).then(|| f.nth(1)?.parse().ok())?
        })
        .ok_or_else(|| format!("no group {name}"))
}

fn print_ls(tickets: &Value) {
    println!(
        "{:<28}  {:<9}  {:<8}  {:>5}  {:>9}  NOTE",
        "TICKET", "STATE", "VM", "TURNS", "TOKENS"
    );
    for t in tickets.as_array().into_iter().flatten() {
        let id = t["ticket"].as_str().unwrap_or("");
        if let Some(e) = t["error"].as_str() {
            println!(
                "{id:<28}  {:<9}  {:<8}  {:>5}  {:>9}  {e}",
                "invalid", "", "", ""
            );
            continue;
        }
        let agents = t["agents"].as_array().cloned().unwrap_or_default();
        let a = agents.first();
        let field = |k: &str| a.map(|a| a[k].to_string()).unwrap_or_default();
        let note = if let Some(at) = t["finished"].as_str() {
            let pr = t["pull_request"].as_str().unwrap_or("");
            format!("finished {at} {pr}")
        } else if a.is_some_and(|a| a["status"] == "parked") {
            let a = a.unwrap();
            format!(
                "parked since {} ({}): a message wakes it",
                a["parked_since"].as_str().unwrap_or("?"),
                a["parked_reason"].as_str().unwrap_or("?")
            )
        } else if let Some(q) = a.and_then(|a| a["waiting_for_answer"].as_str()) {
            format!("waiting for your answer to {q}")
        } else if let Some(w) = t["waiting"].as_str() {
            w.to_string()
        } else if a.is_some_and(|a| a["in_turn"] == true) {
            "working".to_string()
        } else if let Some(r) = t["reason"].as_str() {
            r.to_string()
        } else {
            t["pull_request"].as_str().unwrap_or("").to_string()
        };
        println!(
            "{id:<28}  {:<9}  {:<8}  {:>5}  {:>9}  {note}",
            t["state"].as_str().unwrap_or(""),
            a.and_then(|a| a["vm"].as_str()).unwrap_or(""),
            if a.is_none() && t["finished"].is_string() {
                t["turns"].to_string()
            } else {
                field("turns")
            },
            if a.is_none() && t["finished"].is_string() {
                t["tokens"].to_string()
            } else {
                field("tokens")
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each subcommand parses with and without the global `--instance`: a
    /// subcommand argument of the same name made clap panic on access.
    #[test]
    fn every_command_parses_beside_the_global_instance() {
        for args in [
            &["regisseur", "check", "inst"][..],
            &["regisseur", "check", "inst", "--work", "w"],
            &["regisseur", "check", "inst", "--config", "c.toml"],
            &["regisseur", "--instance", "a", "ls"],
            &["regisseur", "ls", "--instance", "a"],
            &["regisseur", "follow"],
        ] {
            let cli = Cli::try_parse_from(args).unwrap_or_else(|e| panic!("{args:?}: {e}"));
            if let Command::Check { dir, .. } = &cli.command {
                assert_eq!(dir, Path::new("inst"));
            }
        }
        <Cli as clap::CommandFactory>::command().debug_assert();
    }
}
