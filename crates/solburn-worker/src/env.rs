use anyhow::{Context, Result, anyhow};
use solana_sdk::signature::Keypair;
use solburn_core::{Clock, Wallet};

pub struct WorkerWallet {
    keypair: Keypair,
}

impl Wallet for WorkerWallet {
    fn keypair(&self) -> &Keypair {
        &self.keypair
    }
}

impl WorkerWallet {
    pub fn from_secret_json(json: &str) -> Result<Self> {
        let bytes: Vec<u8> =
            serde_json::from_str(json).context("HOT_WALLET_KEYPAIR must be a JSON byte array")?;
        if bytes.len() != 64 {
            return Err(anyhow!(
                "hot wallet keypair must be 64 bytes, got {}",
                bytes.len()
            ));
        }
        let keypair = Keypair::try_from(bytes.as_slice())
            .map_err(|e| anyhow!("rebuild hot wallet keypair: {e}"))?;
        Ok(Self { keypair })
    }
}

pub struct WorkerClock;

impl Clock for WorkerClock {
    fn now_secs(&self) -> i64 {
        #[cfg(target_arch = "wasm32")]
        {
            (worker::Date::now().as_millis() / 1000) as i64
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64
        }
    }
}
