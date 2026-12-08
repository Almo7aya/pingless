use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use openlag_fwd::{Config, Forwarder};
use tracing::info;

#[derive(Parser)]
#[command(
    name = "openlag-fwd",
    version,
    about = "Pingless router forwarder: carries a local UDP endpoint (e.g. WireGuard) over relays"
)]
struct Cli {
    /// Config file (TOML); see fwd.example.toml.
    #[arg(short, long, default_value = "/etc/openlag/fwd.toml")]
    config: PathBuf,
    /// Check the config and exit.
    #[arg(long)]
    check: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let stderr = std::io::stderr();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        // Plain lines under procd/systemd, colours on a terminal.
        .with_ansi(stderr.is_terminal())
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    let cfg = Config::load(&cli.config)?;
    if cli.check {
        let routes: usize = cfg.engine.exits.iter().map(|e| e.routes.len()).sum();
        println!(
            "{}: ok, {} -> {} over {routes} route(s)",
            cli.config.display(),
            cfg.listen,
            cfg.target
        );
        return Ok(());
    }
    let fwd = Forwarder::bind(cfg).await?;
    tokio::select! {
        r = fwd.run() => r,
        _ = shutdown() => {
            info!("stopping");
            Ok(())
        }
    }
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
