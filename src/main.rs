use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
struct Args {
    #[arg(long, default_value = "data/sample.jsonl")]
    data: PathBuf,
    #[arg(long, default_value = "127.0.0.1:3000")]
    addr: SocketAddr,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=debug".into()),
        )
        .init();
    let index = match agentic_search::load::load(&args.data) {
        Ok(index) => index,
        Err(err) => {
            tracing::error!(%err, "cannot load data");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(articles = index.len(), data = %args.data.display(), "loaded");
    let listener = match tokio::net::TcpListener::bind(args.addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(addr = %args.addr, %err, "cannot listen");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(addr = %listener.local_addr().unwrap_or(args.addr), "listening");
    if let Err(err) = axum::serve(listener, agentic_search::app(index)).await {
        tracing::error!(%err, "server stopped");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
