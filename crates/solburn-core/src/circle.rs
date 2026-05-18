//! Circle iris-api: pure URL builder + JSON parser. The HTTP call itself goes
//! through the platform's `HttpClient` trait so this module stays portable.

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

pub const SOLANA_DOMAIN: u32 = 5;

#[derive(Debug)]
pub struct Attestation {
    pub destination_message: Vec<u8>,
    pub attestation: Vec<u8>,
}

pub fn url(base: &str, source_tx_signature: &str) -> String {
    let base = base.trim_end_matches('/');
    format!("{base}/v2/messages/{SOLANA_DOMAIN}?transactionHash={source_tx_signature}")
}

#[derive(Deserialize)]
struct MessagesResponse {
    messages: Vec<MessageEntry>,
}

#[derive(Deserialize)]
struct MessageEntry {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    attestation: Option<String>,
}

pub fn parse(body: &Value) -> Result<Option<Attestation>> {
    let parsed: MessagesResponse =
        serde_json::from_value(body.clone()).context("iris-api response shape")?;
    let Some(entry) = parsed.messages.into_iter().next() else {
        return Ok(None);
    };
    let (Some(message), Some(attestation)) = (entry.message, entry.attestation) else {
        return Ok(None);
    };
    if message == "0x" || attestation.eq_ignore_ascii_case("PENDING") {
        return Ok(None);
    }
    Ok(Some(Attestation {
        destination_message: decode_hex(&message)?,
        attestation: decode_hex(&attestation)?,
    }))
}

fn decode_hex(s: &str) -> Result<Vec<u8>> {
    let stripped = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    hex::decode(stripped).context("hex decode")
}
