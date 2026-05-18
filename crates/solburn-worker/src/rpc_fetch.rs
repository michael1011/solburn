//! Solana RPC over `worker::Fetch` JSON-RPC. Implements just the five methods
//! the pipeline needs.

use anyhow::{Context, Result, anyhow};
use base64::Engine;
use solana_sdk::{hash::Hash, pubkey::Pubkey, signature::Signature, transaction::Transaction};
use solburn_core::{AccountData, RpcBackend, SignatureStatus};
use std::str::FromStr;

#[cfg(target_arch = "wasm32")]
use worker::{Fetch, Headers, Method, Request, RequestInit};

pub struct WorkerRpc {
    url: String,
}

impl WorkerRpc {
    pub fn new(url: String) -> Self {
        Self { url }
    }

    #[cfg(target_arch = "wasm32")]
    async fn call(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        })
        .to_string();

        let headers = Headers::new();
        headers
            .set("content-type", "application/json")
            .map_err(|e| anyhow!("set header: {e}"))?;

        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(wasm_bindgen::JsValue::from_str(&body)));

        let req = Request::new_with_init(&self.url, &init)
            .map_err(|e| anyhow!("build rpc request: {e}"))?;
        let mut resp = Fetch::Request(req)
            .send()
            .await
            .map_err(|e| anyhow!("rpc fetch: {e}"))?;

        let status = resp.status_code();
        if !(200..300).contains(&status) {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("rpc http {status}: {body}"));
        }

        let body: serde_json::Value = resp.json().await.map_err(|e| anyhow!("rpc json: {e}"))?;
        if let Some(err) = body.get("error") {
            return Err(anyhow!("rpc error: {err}"));
        }
        body.get("result")
            .cloned()
            .ok_or_else(|| anyhow!("rpc response missing result"))
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn call(&self, _method: &str, _params: serde_json::Value) -> Result<serde_json::Value> {
        Err(anyhow!("WorkerRpc only available on wasm32"))
    }
}

impl RpcBackend for WorkerRpc {
    async fn get_account(&self, pubkey: &Pubkey) -> Result<Option<AccountData>> {
        let result = self
            .call(
                "getAccountInfo",
                serde_json::json!([
                    pubkey.to_string(),
                    { "encoding": "base64", "commitment": "confirmed" }
                ]),
            )
            .await?;
        let value = result
            .get("value")
            .ok_or_else(|| anyhow!("getAccountInfo missing value"))?;
        if value.is_null() {
            return Ok(None);
        }
        let lamports = value
            .get("lamports")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| anyhow!("missing lamports"))?;
        let data_field = value
            .get("data")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("missing data array"))?;
        let encoded = data_field
            .first()
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing data[0]"))?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .context("base64 decode account data")?;
        Ok(Some(AccountData { lamports, data }))
    }

    async fn get_multiple_accounts(&self, pubkeys: &[Pubkey]) -> Result<Vec<Option<AccountData>>> {
        if pubkeys.is_empty() {
            return Ok(Vec::new());
        }
        let addrs: Vec<String> = pubkeys.iter().map(|p| p.to_string()).collect();
        let result = self
            .call(
                "getMultipleAccounts",
                serde_json::json!([
                    addrs,
                    { "encoding": "base64", "commitment": "confirmed" }
                ]),
            )
            .await?;
        let values = result
            .get("value")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("getMultipleAccounts missing value array"))?;
        let mut out = Vec::with_capacity(values.len());
        for value in values {
            if value.is_null() {
                out.push(None);
                continue;
            }
            let lamports = value
                .get("lamports")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("missing lamports"))?;
            let data_field = value
                .get("data")
                .and_then(|v| v.as_array())
                .ok_or_else(|| anyhow!("missing data array"))?;
            let encoded = data_field
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("missing data[0]"))?;
            let data = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .context("base64 decode account data")?;
            out.push(Some(AccountData { lamports, data }));
        }
        Ok(out)
    }

    async fn get_first_signature_for(&self, pubkey: &Pubkey) -> Result<Option<String>> {
        let result = self
            .call(
                "getSignaturesForAddress",
                serde_json::json!([
                    pubkey.to_string(),
                    { "limit": 1, "commitment": "confirmed" }
                ]),
            )
            .await?;
        let arr = result
            .as_array()
            .ok_or_else(|| anyhow!("getSignaturesForAddress not an array"))?;
        Ok(arr
            .first()
            .and_then(|v| v.get("signature"))
            .and_then(|v| v.as_str())
            .map(String::from))
    }

    async fn get_fee_payer_for(&self, signature: &str) -> Result<String> {
        let result = self
            .call(
                "getTransaction",
                serde_json::json!([
                    signature,
                    {
                        "encoding": "json",
                        "commitment": "confirmed",
                        "maxSupportedTransactionVersion": 0
                    }
                ]),
            )
            .await?;
        let key = result
            .get("transaction")
            .and_then(|v| v.get("message"))
            .and_then(|v| v.get("accountKeys"))
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| {
                // raw encoding -> string, parsed encoding -> { pubkey: string }
                if let Some(s) = v.as_str() {
                    Some(s.to_string())
                } else {
                    v.get("pubkey").and_then(|v| v.as_str()).map(String::from)
                }
            })
            .ok_or_else(|| anyhow!("tx has no account keys"))?;
        Pubkey::from_str(&key).context("fee payer not a valid pubkey")?;
        Ok(key)
    }

    async fn get_latest_blockhash(&self) -> Result<Hash> {
        let result = self
            .call(
                "getLatestBlockhash",
                serde_json::json!([{ "commitment": "confirmed" }]),
            )
            .await?;
        let blockhash_str = result
            .get("value")
            .and_then(|v| v.get("blockhash"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing blockhash"))?;
        Hash::from_str(blockhash_str).context("parse blockhash")
    }

    async fn send_transaction(&self, tx: &Transaction) -> Result<Signature> {
        let bytes = bincode::serialize(tx).context("serialize tx")?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let result = self
            .call(
                "sendTransaction",
                serde_json::json!([
                    encoded,
                    {
                        "encoding": "base64",
                        "skipPreflight": false,
                        "preflightCommitment": "confirmed",
                    }
                ]),
            )
            .await?;
        let sig_str = result
            .as_str()
            .ok_or_else(|| anyhow!("sendTransaction did not return a string"))?;
        Signature::from_str(sig_str).context("parse signature")
    }

    async fn get_signature_statuses(&self, signatures: &[&str]) -> Result<Vec<SignatureStatus>> {
        if signatures.is_empty() {
            return Ok(Vec::new());
        }
        let sigs: Vec<&str> = signatures.to_vec();
        let result = self
            .call(
                "getSignatureStatuses",
                serde_json::json!([
                    sigs,
                    { "searchTransactionHistory": true }
                ]),
            )
            .await?;
        let values = result
            .get("value")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("getSignatureStatuses missing value array"))?;
        let mut out = Vec::with_capacity(values.len());
        for value in values {
            if value.is_null() {
                out.push(SignatureStatus::NotFound);
                continue;
            }
            let err = value.get("err");
            if err.is_some() && !err.unwrap().is_null() {
                out.push(SignatureStatus::Failed);
                continue;
            }
            let conf = value
                .get("confirmationStatus")
                .and_then(|v| v.as_str())
                .unwrap_or("processed");
            out.push(match conf {
                "confirmed" | "finalized" => SignatureStatus::Confirmed,
                _ => SignatureStatus::Pending,
            });
        }
        Ok(out)
    }
}
