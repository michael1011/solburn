//! Boots a solburn instance in-process for tests: temp SQLite + temp hot-wallet
//! keypair file + axum router on an ephemeral port + `Worker` constructed
//! manually so tests can drive `worker.tick()` deterministically.

use anyhow::{Context, Result};
use axum::{
    Router,
    routing::{get, post},
};
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_commitment_config::CommitmentConfig;
use solana_sdk::signature::{Keypair, Signer};
use solburn::{api, hotwallet, storage, worker};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

pub struct SolburnHarness {
    pub base_url: String,
    pub storage: Arc<storage::Storage>,
    pub worker: Arc<worker::Worker>,
    pub hot_wallet: Arc<Keypair>,
    pub _tempdir: TempDir,
    pub _server: tokio::task::JoinHandle<()>,
}

pub async fn start(rpc_url: &str, circle_base: &str) -> Result<SolburnHarness> {
    let tempdir = tempfile::tempdir().context("tempdir")?;

    // Hot wallet: Solana CLI JSON keypair format = 64-byte array.
    let hot_wallet_keypair = Keypair::new();
    let hot_wallet_path = tempdir.path().join("hotwallet.json");
    write_keypair_json(&hot_wallet_path, &hot_wallet_keypair)?;

    let db_path = tempdir.path().join("solburn.db");
    let database_url = format!("sqlite:{}?mode=rwc", db_path.display());

    let storage = Arc::new(
        storage::Storage::open(&database_url)
            .await
            .context("open storage")?,
    );
    let hot_wallet = Arc::new(hotwallet::load_keypair(&hot_wallet_path).context("load wallet")?);
    let rpc = Arc::new(RpcClient::new_with_commitment(
        rpc_url.to_string(),
        CommitmentConfig::confirmed(),
    ));
    let worker = Arc::new(worker::Worker {
        storage: storage.clone(),
        rpc: rpc.clone(),
        hot_wallet: hot_wallet.clone(),
        circle_base: circle_base.to_string(),
        poll_interval: Duration::from_millis(100),
        abandon_after: Duration::from_secs(3600),
    });

    let app = Router::new()
        .route("/allocate", post(api::allocate))
        .route("/health", get(api::health))
        .with_state(storage.clone());

    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .context("bind solburn http")?;
    let addr = listener.local_addr()?;
    let base_url = format!("http://{addr}");

    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(SolburnHarness {
        base_url,
        storage,
        worker,
        hot_wallet,
        _tempdir: tempdir,
        _server: server,
    })
}

fn write_keypair_json(path: &PathBuf, kp: &Keypair) -> Result<()> {
    let bytes = kp.to_bytes();
    let json = serde_json::to_string(&bytes.to_vec()).context("encode keypair json")?;
    std::fs::write(path, json).context("write keypair json")?;
    Ok(())
}

pub fn signer_pubkey(harness: &SolburnHarness) -> solana_sdk::pubkey::Pubkey {
    harness.hot_wallet.pubkey()
}
