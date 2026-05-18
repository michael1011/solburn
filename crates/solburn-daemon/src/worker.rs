use crate::http_reqwest::ReqwestClient;
use crate::rpc_solana::SolanaRpc;
use crate::storage::Storage;
use anyhow::Result;
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_sdk::signature::Keypair;
use solburn_core::{Clock, Wallet, pipeline};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct Worker {
    pub storage: Arc<Storage>,
    pub rpc: Arc<RpcClient>,
    pub hot_wallet: Arc<Keypair>,
    pub circle_base: String,
    pub poll_interval: Duration,
    pub abandon_after: Duration,
}

impl Wallet for Worker {
    fn keypair(&self) -> &Keypair {
        &self.hot_wallet
    }
}

impl Clock for Worker {
    fn now_secs(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64
    }
}

impl Worker {
    pub async fn run(self: Arc<Self>) {
        loop {
            if let Err(e) = self.tick().await {
                tracing::error!(error = %e, "worker tick failed");
            }
            tokio::time::sleep(self.poll_interval).await;
        }
    }

    pub async fn tick(&self) -> Result<()> {
        let rpc = SolanaRpc::new(self.rpc.clone());
        let http = ReqwestClient::new();
        pipeline::tick(
            self.storage.as_ref(),
            &rpc,
            &http,
            self,
            self,
            &self.circle_base,
            self.abandon_after.as_secs() as i64,
        )
        .await
    }
}
