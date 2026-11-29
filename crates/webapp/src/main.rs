//! webapp: the web app's server. `webapp serve --config FILE`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use webapp::config::Config;

#[derive(Parser)]
#[command(
    name = "webapp",
    version,
    about = "The web app's server: the human's view of the agents, over the tools' viewer sockets"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serves the API and the front end on the configured address
    Serve {
        /// The configuration file: listen, allowed_hosts and the three sockets
        #[arg(long)]
        config: PathBuf,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let Command::Serve { config } = Cli::parse().command;
    match run(&config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("webapp: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(path: &std::path::Path) -> Result<(), String> {
    let config = Config::load(path)?;
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|e| format!("listening on {}: {e}", config.listen))?;
    eprintln!("webapp: listening on {}", config.listen);
    let app = Arc::new(webapp::App::new(&config));
    tokio::spawn(webapp::metrics::run(app.clone()));
    let mut term = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    tokio::select! {
        () = webapp::serve(listener, app) => {}
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    Ok(())
}
