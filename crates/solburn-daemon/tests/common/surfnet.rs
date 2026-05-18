//! Spawns surfpool as a subprocess and exposes typed JSON-RPC cheats.

use anyhow::{Context, Result, anyhow};
use serde_json::json;
use solana_sdk::pubkey::Pubkey;
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const MAINNET_RPC: &str = "https://api.mainnet-beta.solana.com";

pub struct Surfnet {
    child: Child,
    pub rpc_url: String,
    pub http: reqwest::Client,
}

impl Surfnet {
    pub async fn spawn() -> Result<Self> {
        let port = pick_free_port()?;
        let rpc_url = format!("http://127.0.0.1:{port}");

        let child = Command::new("surfpool")
            .args([
                "start",
                "--port",
                &port.to_string(),
                "--ws-port",
                &(port + 1).to_string(),
                "--studio-port",
                &(port + 2).to_string(),
                "--rpc-url",
                MAINNET_RPC,
                "--no-tui",
                "--no-studio",
                "--no-deploy",
                "-y",
                "--slot-time",
                "100",
                "--log-level",
                "warn",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("spawn surfpool — is it on $PATH? install: curl -sL https://run.surfpool.run/ | bash")?;

        let http = reqwest::Client::new();
        wait_for_rpc(&http, &rpc_url, Duration::from_secs(30)).await?;

        Ok(Self {
            child,
            rpc_url,
            http,
        })
    }

    pub async fn rpc<T: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<T> {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });
        let resp: serde_json::Value = self
            .http
            .post(&self.rpc_url)
            .json(&body)
            .send()
            .await
            .with_context(|| format!("rpc {method}"))?
            .error_for_status()
            .with_context(|| format!("rpc {method} status"))?
            .json()
            .await
            .with_context(|| format!("rpc {method} body"))?;
        if let Some(err) = resp.get("error") {
            return Err(anyhow!("rpc {method} error: {err}"));
        }
        let result = resp
            .get("result")
            .ok_or_else(|| anyhow!("rpc {method}: no result field"))?;
        serde_json::from_value(result.clone()).with_context(|| format!("rpc {method} decode"))
    }

    /// surfnet_setAccount cheatcode — overwrites an account's bytes.
    pub async fn set_account(
        &self,
        pubkey: &Pubkey,
        lamports: u64,
        owner: &Pubkey,
        data: &[u8],
    ) -> Result<()> {
        let _: serde_json::Value = self
            .rpc(
                "surfnet_setAccount",
                json!([
                    pubkey.to_string(),
                    {
                        "lamports": lamports,
                        "owner": owner.to_string(),
                        "data": hex::encode(data),
                        "executable": false,
                        "rentEpoch": 0,
                    }
                ]),
            )
            .await?;
        Ok(())
    }

    /// surfnet_setTokenAccount cheatcode — creates/overrides an SPL token ATA.
    pub async fn set_token_account(
        &self,
        owner: &Pubkey,
        mint: &Pubkey,
        amount: u64,
    ) -> Result<()> {
        let _: serde_json::Value = self
            .rpc(
                "surfnet_setTokenAccount",
                json!([
                    owner.to_string(),
                    mint.to_string(),
                    { "amount": amount }
                ]),
            )
            .await?;
        Ok(())
    }

    /// surfnet_timeTravel — set absolute Unix timestamp in milliseconds.
    pub async fn time_travel_to_timestamp_ms(&self, ms: u64) -> Result<()> {
        let _: serde_json::Value = self
            .rpc("surfnet_timeTravel", json!([{ "absoluteTimestamp": ms }]))
            .await?;
        Ok(())
    }

    /// requestAirdrop — fund a wallet with lamports.
    pub async fn airdrop(&self, pubkey: &Pubkey, lamports: u64) -> Result<()> {
        let _: serde_json::Value = self
            .rpc("requestAirdrop", json!([pubkey.to_string(), lamports]))
            .await?;
        Ok(())
    }
}

impl Drop for Surfnet {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn pick_free_port() -> Result<u16> {
    // Bind to 0 → OS picks. We close immediately; surfpool will re-bind.
    let listener = TcpListener::bind("127.0.0.1:0").context("bind ephemeral")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

async fn wait_for_rpc(http: &reqwest::Client, url: &str, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "getHealth", "params": []
    });
    while Instant::now() < deadline {
        if let Ok(resp) = http.post(url).json(&body).send().await
            && resp.status().is_success()
            && let Ok(v) = resp.json::<serde_json::Value>().await
            && v.get("result").is_some()
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(anyhow!(
        "surfpool RPC at {url} did not become healthy within {timeout:?}"
    ))
}
