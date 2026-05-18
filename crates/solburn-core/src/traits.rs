// Send-ness on the returned futures is left to the implementer: the daemon
// uses tokio + sqlx + reqwest (all Send), the Cloudflare Worker uses single-
// threaded JS-backed values (!Send). Both work because the orchestration is
// monomorphic via generics in `pipeline::tick`.
#![allow(async_fn_in_trait)]

use crate::allocation::Allocation;
use anyhow::Result;
use solana_sdk::{
    hash::Hash,
    pubkey::Pubkey,
    signature::{Keypair, Signature},
    transaction::Transaction,
};

pub trait Storage {
    async fn insert(
        &self,
        event_rent_payer_pubkey: &str,
        event_rent_payer_secret: &[u8],
        message_sent_event_data_pubkey: &str,
        message_sent_event_data_secret: &[u8],
    ) -> Result<i64>;

    async fn list_by_status(&self, status: &str) -> Result<Vec<Allocation>>;

    async fn mark_deposited(
        &self,
        id: i64,
        deposit_signature: &str,
        payout_address: &str,
    ) -> Result<()>;

    async fn mark_attested(
        &self,
        id: i64,
        attestation: &[u8],
        destination_message: &[u8],
        source_message: &[u8],
    ) -> Result<()>;

    async fn mark_submitted(&self, id: i64, reclaim_signature: &str) -> Result<()>;

    async fn revert_submitted_to_attested(&self, id: i64) -> Result<()>;

    async fn mark_reclaimed(&self, id: i64, reclaim_signature: &str) -> Result<()>;

    async fn abandon_old_pending(&self, older_than_secs: i64) -> Result<u64>;

    async fn get(&self, id: i64) -> Result<Option<Allocation>>;
}

#[derive(Debug, Clone)]
pub struct AccountData {
    pub lamports: u64,
    pub data: Vec<u8>,
}

/// Confirmation state of a submitted Solana transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureStatus {
    /// RPC has never seen the signature (either dropped, or not yet propagated).
    NotFound,
    /// Signature is known but commitment is below `confirmed`.
    Pending,
    /// Signature has reached `confirmed` (or `finalized`) and ran without error.
    Confirmed,
    /// Signature has reached `confirmed` (or `finalized`) but the tx errored on chain.
    Failed,
}

pub trait RpcBackend {
    /// Returns None if the account does not exist on chain.
    async fn get_account(&self, pubkey: &Pubkey) -> Result<Option<AccountData>>;

    /// Batched version of `get_account`. Returns one slot per input pubkey,
    /// in the same order; `None` where the account does not exist. Callers
    /// must chunk to ≤ 100 pubkeys per call (Solana's getMultipleAccounts cap).
    async fn get_multiple_accounts(&self, pubkeys: &[Pubkey]) -> Result<Vec<Option<AccountData>>>;

    /// Returns the most-recent confirmed signature for an address, if any.
    async fn get_first_signature_for(&self, pubkey: &Pubkey) -> Result<Option<String>>;

    /// Returns the fee-payer account (as a base58 pubkey string) of a transaction.
    async fn get_fee_payer_for(&self, signature: &str) -> Result<String>;

    async fn get_latest_blockhash(&self) -> Result<Hash>;

    async fn send_transaction(&self, tx: &Transaction) -> Result<Signature>;

    /// Returns confirmation status for each input signature, in the same order.
    /// Callers must chunk to ≤ 256 signatures per call (Solana's getSignatureStatuses cap).
    async fn get_signature_statuses(&self, signatures: &[&str]) -> Result<Vec<SignatureStatus>>;
}

pub trait HttpClient {
    /// Fetches a URL expecting JSON. Returns Ok(None) when the server replies
    /// 404; bubbles other failures up as Err.
    async fn get_json(&self, url: &str) -> Result<Option<serde_json::Value>>;
}

pub trait Clock {
    fn now_secs(&self) -> i64;
}

pub trait Wallet {
    fn keypair(&self) -> &Keypair;
}
