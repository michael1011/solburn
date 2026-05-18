use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Config {
    pub rpc_url: String,
    pub circle_api_base: String,
    pub database_url: String,
    pub http_port: u16,
    pub poll_interval: Duration,
    pub hot_wallet_path: PathBuf,
    pub abandon_after: Duration,
}

impl Config {
    pub fn from_file(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("read config file {}", path.display()))?;
        let parsed: TomlConfig = toml::from_str(&raw)
            .with_context(|| format!("parse config file {}", path.display()))?;
        Ok(parsed.flatten())
    }
}

#[derive(Deserialize)]
struct TomlConfig {
    #[serde(default)]
    server: Server,
    solana: Solana,
    #[serde(default)]
    circle: Circle,
    #[serde(default)]
    storage: Storage,
    #[serde(default)]
    worker: Worker,
}

impl TomlConfig {
    fn flatten(self) -> Config {
        Config {
            rpc_url: self.solana.rpc_url,
            circle_api_base: self.circle.api_base,
            database_url: self.storage.database_url,
            http_port: self.server.http_port,
            poll_interval: Duration::from_secs(self.worker.poll_interval_secs),
            hot_wallet_path: self.solana.hot_wallet_path,
            abandon_after: Duration::from_secs(self.worker.abandon_after_secs),
        }
    }
}

#[derive(Deserialize)]
struct Server {
    #[serde(default = "default_http_port")]
    http_port: u16,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            http_port: default_http_port(),
        }
    }
}

#[derive(Deserialize)]
struct Solana {
    #[serde(default = "default_rpc_url")]
    rpc_url: String,
    hot_wallet_path: PathBuf,
}

#[derive(Deserialize)]
struct Circle {
    #[serde(default = "default_circle_api_base")]
    api_base: String,
}

impl Default for Circle {
    fn default() -> Self {
        Self {
            api_base: default_circle_api_base(),
        }
    }
}

#[derive(Deserialize)]
struct Storage {
    #[serde(default = "default_database_url")]
    database_url: String,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            database_url: default_database_url(),
        }
    }
}

#[derive(Deserialize)]
struct Worker {
    #[serde(default = "default_poll_interval_secs")]
    poll_interval_secs: u64,
    #[serde(default = "default_abandon_after_secs")]
    abandon_after_secs: u64,
}

impl Default for Worker {
    fn default() -> Self {
        Self {
            poll_interval_secs: default_poll_interval_secs(),
            abandon_after_secs: default_abandon_after_secs(),
        }
    }
}

fn default_http_port() -> u16 {
    8080
}
fn default_rpc_url() -> String {
    "https://api.mainnet-beta.solana.com".into()
}
fn default_circle_api_base() -> String {
    "https://iris-api.circle.com".into()
}
fn default_database_url() -> String {
    "sqlite:solburn.db".into()
}
fn default_poll_interval_secs() -> u64 {
    30
}
fn default_abandon_after_secs() -> u64 {
    3600
}
