//! The server. On an OpenSeat Hub it needs no arguments.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use openseat_kiosk::MIN_ADMIN_TOKEN;
use tokio::net::{TcpListener, UnixListener};
use tokio::signal::unix::{SignalKind, signal};

/// Manages FreeKiosk tablets. Needs KIOSK_ADMIN_TOKEN in the environment.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// The directory of the database.
    #[arg(long, env = "OPENSEAT_DATA_DIR", default_value = "data")]
    data_dir: PathBuf,
    /// The Unix socket to listen on. A Hub sets it.
    #[arg(long, env = "OPENSEAT_SOCKET")]
    socket: Option<PathBuf>,
    /// The address to listen on when there is no socket.
    #[arg(long, env = "KIOSK_LISTEN", default_value = "127.0.0.1:8080")]
    listen: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    match run(Args::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    // From the environment only: other users can read a program's arguments.
    let token = std::env::var("KIOSK_ADMIN_TOKEN").unwrap_or_default();
    if token.len() < MIN_ADMIN_TOKEN {
        return Err(format!(
            "KIOSK_ADMIN_TOKEN must be set, with at least {MIN_ADMIN_TOKEN} characters"
        )
        .into());
    }
    std::fs::create_dir_all(&args.data_dir)?;
    let app = openseat_kiosk::start(&args.data_dir, &token).await?;
    if let Some(path) = args.socket {
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        tracing::info!(socket = %path.display(), "listening");
        axum::serve(listener, app)
            .with_graceful_shutdown(stop())
            .await?;
    } else {
        let listener = TcpListener::bind(&args.listen).await?;
        tracing::info!(address = %listener.local_addr()?, "listening");
        axum::serve(listener, app)
            .with_graceful_shutdown(stop())
            .await?;
    }
    Ok(())
}

async fn stop() {
    let mut terminate = signal(SignalKind::terminate()).expect("a signal handler can be set");
    tokio::select! {
        _ = terminate.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}
