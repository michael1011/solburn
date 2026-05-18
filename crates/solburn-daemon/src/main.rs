use anyhow::{Context, Result};
use axum::{
    Router,
    routing::{get, post},
};
use clap::Parser;
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_commitment_config::CommitmentConfig;
use solana_sdk::signer::Signer;
use solburn::{api, config, hotwallet, storage, worker};
use std::path::PathBuf;
use std::sync::Arc;
use tracing_subscriber::{EnvFilter, fmt};

#[derive(Parser)]
#[command(version, about = "CCTP V2 rent reclaim watcher")]
struct Cli {
    /// Path to the TOML config file
    #[arg(long, default_value = "solburn.toml")]
    config: PathBuf,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,solburn=debug")),
        )
        .init();

    let cfg = config::Config::from_file(&cli.config).context("load config")?;
    tracing::info!(
        rpc = %cfg.rpc_url,
        circle = %cfg.circle_api_base,
        db = %redact_userinfo(&cfg.database_url),
        port = cfg.http_port,
        "starting solburn"
    );

    let storage = Arc::new(
        storage::Storage::open(&cfg.database_url)
            .await
            .context("open storage")?,
    );
    let hot_wallet =
        Arc::new(hotwallet::load_keypair(&cfg.hot_wallet_path).context("load hot wallet")?);
    tracing::info!(pubkey = %hot_wallet.pubkey(), "loaded hot wallet");
    let rpc = Arc::new(RpcClient::new_with_commitment(
        cfg.rpc_url.clone(),
        CommitmentConfig::confirmed(),
    ));
    let worker = Arc::new(worker::Worker {
        storage: storage.clone(),
        rpc: rpc.clone(),
        hot_wallet: hot_wallet.clone(),
        circle_base: cfg.circle_api_base.clone(),
        poll_interval: cfg.poll_interval,
        abandon_after: cfg.abandon_after,
    });
    tokio::spawn(worker.clone().run());

    let app = Router::new()
        .route("/allocate", post(api::allocate))
        .route("/health", get(api::health))
        .with_state(storage.clone());

    let addr = std::net::SocketAddr::from(([0, 0, 0, 0], cfg.http_port));
    let listener = tokio::net::TcpListener::bind(addr).await.context("bind")?;
    tracing::info!(%addr, "listening");
    axum::serve(listener, app).await.context("serve")?;
    Ok(())
}

fn redact_userinfo(url: &str) -> String {
    let Some(after_scheme) = url.find("://").map(|i| i + 3) else {
        return url.to_string();
    };
    let rest = &url[after_scheme..];
    let Some(at) = rest.find('@') else {
        return url.to_string();
    };
    format!("{}***@{}", &url[..after_scheme], &rest[at + 1..])
}
