//! Adapter from solana-client::nonblocking::RpcClient → core::RpcBackend.

use anyhow::{Context, Result, anyhow};
use solana_client::nonblocking::rpc_client::RpcClient;
use solana_client::rpc_client::GetConfirmedSignaturesForAddress2Config;
use solana_client::rpc_config::RpcTransactionConfig;
use solana_commitment_config::CommitmentConfig;
use solana_sdk::{hash::Hash, pubkey::Pubkey, signature::Signature, transaction::Transaction};
use solana_transaction_status_client_types::{
    EncodedTransaction, UiMessage, UiTransactionEncoding,
};
use solburn_core::{AccountData, RpcBackend, SignatureStatus};
use std::str::FromStr;
use std::sync::Arc;

pub struct SolanaRpc {
    inner: Arc<RpcClient>,
}

impl SolanaRpc {
    pub fn new(inner: Arc<RpcClient>) -> Self {
        Self { inner }
    }
}

impl RpcBackend for SolanaRpc {
    async fn get_account(&self, pubkey: &Pubkey) -> Result<Option<AccountData>> {
        match self.inner.get_account(pubkey).await {
            Ok(acct) => Ok(Some(AccountData {
                lamports: acct.lamports,
                data: acct.data,
            })),
            Err(_) => Ok(None),
        }
    }

    async fn get_multiple_accounts(&self, pubkeys: &[Pubkey]) -> Result<Vec<Option<AccountData>>> {
        if pubkeys.is_empty() {
            return Ok(Vec::new());
        }
        let accounts = self
            .inner
            .get_multiple_accounts(pubkeys)
            .await
            .context("getMultipleAccounts")?;
        Ok(accounts
            .into_iter()
            .map(|opt| {
                opt.map(|acct| AccountData {
                    lamports: acct.lamports,
                    data: acct.data,
                })
            })
            .collect())
    }

    async fn get_first_signature_for(&self, pubkey: &Pubkey) -> Result<Option<String>> {
        let sigs = self
            .inner
            .get_signatures_for_address_with_config(
                pubkey,
                GetConfirmedSignaturesForAddress2Config {
                    limit: Some(1),
                    commitment: Some(CommitmentConfig::confirmed()),
                    ..Default::default()
                },
            )
            .await
            .context("getSignaturesForAddress")?;
        Ok(sigs.into_iter().next().map(|s| s.signature))
    }

    async fn get_fee_payer_for(&self, signature: &str) -> Result<String> {
        let sig = Signature::from_str(signature).context("parse signature")?;
        let cfg = RpcTransactionConfig {
            encoding: Some(UiTransactionEncoding::Json),
            commitment: Some(CommitmentConfig::confirmed()),
            max_supported_transaction_version: Some(0),
        };
        let confirmed = self
            .inner
            .get_transaction_with_config(&sig, cfg)
            .await
            .context("get_transaction")?;
        let key = match confirmed.transaction.transaction {
            EncodedTransaction::Json(ui_tx) => match ui_tx.message {
                UiMessage::Raw(raw) => raw.account_keys.into_iter().next(),
                UiMessage::Parsed(parsed) => {
                    parsed.account_keys.into_iter().next().map(|a| a.pubkey)
                }
            },
            _ => None,
        }
        .ok_or_else(|| anyhow!("tx has no account keys"))?;
        Pubkey::from_str(&key).context("fee payer not a valid pubkey")?;
        Ok(key)
    }

    async fn get_latest_blockhash(&self) -> Result<Hash> {
        self.inner
            .get_latest_blockhash()
            .await
            .context("get_latest_blockhash")
    }

    async fn send_transaction(&self, tx: &Transaction) -> Result<Signature> {
        self.inner
            .send_and_confirm_transaction(tx)
            .await
            .context("send_and_confirm_transaction")
    }

    async fn get_signature_statuses(&self, signatures: &[&str]) -> Result<Vec<SignatureStatus>> {
        if signatures.is_empty() {
            return Ok(Vec::new());
        }
        let sigs: Vec<Signature> = signatures
            .iter()
            .map(|s| Signature::from_str(s).context("parse signature"))
            .collect::<Result<_>>()?;
        let resp = self
            .inner
            .get_signature_statuses_with_history(&sigs)
            .await
            .context("getSignatureStatuses")?;
        Ok(resp
            .value
            .into_iter()
            .map(|opt| match opt {
                None => SignatureStatus::NotFound,
                Some(s) if s.err.is_some() => SignatureStatus::Failed,
                Some(s) => match s.confirmation_status() {
                    solana_transaction_status_client_types::TransactionConfirmationStatus::Confirmed
                    | solana_transaction_status_client_types::TransactionConfirmationStatus::Finalized => {
                        SignatureStatus::Confirmed
                    }
                    _ => SignatureStatus::Pending,
                },
            })
            .collect())
    }
}
