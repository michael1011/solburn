use anyhow::{Context, Result, anyhow};
use solana_sdk::signature::Keypair;
use std::path::Path;

pub fn load_keypair(path: &Path) -> Result<Keypair> {
    let bytes =
        std::fs::read(path).with_context(|| format!("read keypair file {}", path.display()))?;
    let arr: Vec<u8> =
        serde_json::from_slice(&bytes).context("keypair file must be a JSON array of bytes")?;
    if arr.len() != 64 {
        return Err(anyhow!(
            "keypair file must contain 64 bytes, got {}",
            arr.len()
        ));
    }
    Keypair::try_from(arr.as_slice()).context("keypair from bytes")
}
