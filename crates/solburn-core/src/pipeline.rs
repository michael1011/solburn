//! State-machine `tick`: pending → deposited → attested → reclaimed. Runtime-
//! agnostic — all I/O is delegated to the `Storage`, `RpcBackend`, `HttpClient`,
//! `Wallet`, and `Clock` traits.

use crate::allocation::{
    Allocation, STATUS_ATTESTED, STATUS_DEPOSITED, STATUS_PENDING, STATUS_SUBMITTED,
};
use crate::cctp::{EVENT_ACCOUNT_WINDOW_SECONDS, parse_message_sent, reclaim_event_account_ix};
use crate::circle;
use crate::traits::{Clock, HttpClient, RpcBackend, SignatureStatus, Storage, Wallet};
use anyhow::{Context, Result, anyhow};
use solana_sdk::{
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    transaction::Transaction,
};
use solana_system_interface::instruction as system_instruction;
use std::str::FromStr;

pub async fn tick<S, R, H, W, C>(
    storage: &S,
    rpc: &R,
    http: &H,
    wallet: &W,
    clock: &C,
    circle_base: &str,
    abandon_after_secs: i64,
) -> Result<()>
where
    S: Storage,
    R: RpcBackend,
    H: HttpClient,
    W: Wallet,
    C: Clock,
{
    gc_pending(storage, abandon_after_secs).await?;
    advance_pending(storage, rpc).await?;
    advance_deposited(storage, rpc, http, circle_base).await?;
    advance_attested(storage, rpc, wallet, clock).await?;
    advance_submitted(storage, rpc, clock).await?;
    Ok(())
}

async fn gc_pending<S: Storage>(storage: &S, abandon_after_secs: i64) -> Result<()> {
    let abandoned = storage.abandon_old_pending(abandon_after_secs).await?;
    if abandoned > 0 {
        tracing::info!(count = abandoned, "abandoned stale pending allocations");
    }
    Ok(())
}

const GET_MULTIPLE_ACCOUNTS_LIMIT: usize = 100;

async fn advance_pending<S: Storage, R: RpcBackend>(storage: &S, rpc: &R) -> Result<()> {
    let rows = storage.list_by_status(STATUS_PENDING).await?;
    if rows.is_empty() {
        return Ok(());
    }

    let mut prepared: Vec<(Allocation, Pubkey)> = Vec::with_capacity(rows.len());
    for row in rows {
        match Pubkey::from_str(&row.message_sent_event_data_pubkey) {
            Ok(pk) => prepared.push((row, pk)),
            Err(e) => tracing::warn!(
                allocation_id = row.id,
                error = %e,
                "invalid message_sent_event_data_pubkey, skipping"
            ),
        }
    }

    for chunk in prepared.chunks(GET_MULTIPLE_ACCOUNTS_LIMIT) {
        let pubkeys: Vec<Pubkey> = chunk.iter().map(|(_, pk)| *pk).collect();
        let accounts = rpc.get_multiple_accounts(&pubkeys).await?;
        for ((row, pk), account) in chunk.iter().zip(accounts) {
            let Some(account) = account else {
                continue; // not yet on chain
            };
            if let Err(e) = try_pending(storage, rpc, row, *pk, account).await {
                tracing::debug!(allocation_id = row.id, error = %e, "still pending");
            }
        }
    }
    Ok(())
}

async fn try_pending<S: Storage, R: RpcBackend>(
    storage: &S,
    rpc: &R,
    row: &Allocation,
    msed: Pubkey,
    account: crate::traits::AccountData,
) -> Result<()> {
    let parsed = parse_message_sent(&account.data).context("parse on-chain MessageSent")?;

    let Some(sig) = rpc.get_first_signature_for(&msed).await? else {
        return Err(anyhow!("MessageSent exists but no signatures"));
    };

    let payout_address = rpc.get_fee_payer_for(&sig).await?;
    storage
        .mark_deposited(row.id, &sig, &payout_address)
        .await?;
    tracing::info!(
        allocation_id = row.id,
        deposit_sig = %sig,
        created_at = parsed.created_at,
        payout = %payout_address,
        "→ deposited"
    );
    Ok(())
}

async fn advance_deposited<S: Storage, R: RpcBackend, H: HttpClient>(
    storage: &S,
    rpc: &R,
    http: &H,
    circle_base: &str,
) -> Result<()> {
    let rows = storage.list_by_status(STATUS_DEPOSITED).await?;
    if rows.is_empty() {
        return Ok(());
    }
    for row in rows {
        if let Err(e) = try_deposited(storage, rpc, http, circle_base, &row).await {
            tracing::debug!(allocation_id = row.id, error = %e, "still deposited");
        }
    }
    Ok(())
}

async fn try_deposited<S: Storage, R: RpcBackend, H: HttpClient>(
    storage: &S,
    rpc: &R,
    http: &H,
    circle_base: &str,
    row: &Allocation,
) -> Result<()> {
    let Some(deposit_sig) = row.deposit_signature.as_deref() else {
        return Err(anyhow!("missing deposit_signature"));
    };
    let url = circle::url(circle_base, deposit_sig);
    let Some(body) = http.get_json(&url).await? else {
        return Ok(());
    };
    let Some(att) = circle::parse(&body)? else {
        return Ok(());
    };

    let msed = Pubkey::from_str(&row.message_sent_event_data_pubkey)?;
    let account = rpc
        .get_account(&msed)
        .await?
        .ok_or_else(|| anyhow!("MessageSent gone before attestation"))?;
    let parsed = parse_message_sent(&account.data)?;

    storage
        .mark_attested(
            row.id,
            &att.attestation,
            &att.destination_message,
            &parsed.message,
        )
        .await?;
    tracing::info!(allocation_id = row.id, "→ attested");
    Ok(())
}

async fn advance_attested<S: Storage, R: RpcBackend, W: Wallet, C: Clock>(
    storage: &S,
    rpc: &R,
    wallet: &W,
    clock: &C,
) -> Result<()> {
    let rows = storage.list_by_status(STATUS_ATTESTED).await?;
    if rows.is_empty() {
        return Ok(());
    }
    let blockhash = rpc.get_latest_blockhash().await?;
    for row in rows {
        if let Err(e) = try_reclaim(storage, rpc, wallet, clock, blockhash, &row).await {
            tracing::warn!(allocation_id = row.id, error = %e, "reclaim failed");
        }
    }
    Ok(())
}

async fn try_reclaim<S: Storage, R: RpcBackend, W: Wallet, C: Clock>(
    storage: &S,
    rpc: &R,
    wallet: &W,
    clock: &C,
    blockhash: solana_sdk::hash::Hash,
    row: &Allocation,
) -> Result<()> {
    let msed = Pubkey::from_str(&row.message_sent_event_data_pubkey)?;
    let payout_str = row
        .payout_address
        .as_deref()
        .ok_or_else(|| anyhow!("missing payout_address"))?;
    let payout = Pubkey::from_str(payout_str)?;

    let account = rpc
        .get_account(&msed)
        .await?
        .ok_or_else(|| anyhow!("MessageSent disappeared"))?;
    let parsed = parse_message_sent(&account.data)?;

    let now_secs = clock.now_secs();
    let unlock_at = parsed
        .created_at
        .saturating_add(EVENT_ACCOUNT_WINDOW_SECONDS);
    if now_secs < unlock_at {
        tracing::debug!(
            allocation_id = row.id,
            seconds_remaining = unlock_at - now_secs,
            "reclaim window not yet open"
        );
        return Ok(());
    }

    let attestation = row
        .attestation
        .clone()
        .ok_or_else(|| anyhow!("missing attestation"))?;
    let destination_message = row
        .destination_message
        .clone()
        .ok_or_else(|| anyhow!("missing destination_message"))?;

    let x = Keypair::try_from(row.event_rent_payer_secret.as_slice())
        .map_err(|e| anyhow!("rebuild X keypair: {e}"))?;

    let reclaim_ix =
        reclaim_event_account_ix(&x.pubkey(), &msed, attestation, destination_message)?;
    let transfer_ix = system_instruction::transfer(&x.pubkey(), &payout, account.lamports);

    let hot = wallet.keypair();
    let tx = Transaction::new_signed_with_payer(
        &[reclaim_ix, transfer_ix],
        Some(&hot.pubkey()),
        &[hot, &x],
        blockhash,
    );

    let sig = rpc.send_transaction(&tx).await?;
    storage.mark_submitted(row.id, &sig.to_string()).await?;
    tracing::info!(
        allocation_id = row.id,
        reclaim_sig = %sig,
        lamports = account.lamports,
        "→ submitted"
    );
    Ok(())
}

const SUBMIT_TIMEOUT_SECS: i64 = 90; // blockhash valid window plus slack

async fn advance_submitted<S: Storage, R: RpcBackend, C: Clock>(
    storage: &S,
    rpc: &R,
    clock: &C,
) -> Result<()> {
    let rows = storage.list_by_status(STATUS_SUBMITTED).await?;
    if rows.is_empty() {
        return Ok(());
    }

    let sig_refs: Vec<&str> = rows
        .iter()
        .filter_map(|r| r.reclaim_signature.as_deref())
        .collect();
    if sig_refs.is_empty() {
        // Shouldn't happen — mark_submitted always sets the column — but guard anyway.
        return Ok(());
    }
    let statuses = rpc.get_signature_statuses(&sig_refs).await?;

    let now = clock.now_secs();
    for (row, status) in rows.iter().zip(statuses) {
        let sig = row.reclaim_signature.as_deref().unwrap_or("");
        match status {
            SignatureStatus::Confirmed => {
                storage.mark_reclaimed(row.id, sig).await?;
                tracing::info!(allocation_id = row.id, reclaim_sig = sig, "→ reclaimed");
            }
            SignatureStatus::Failed => {
                tracing::warn!(
                    allocation_id = row.id,
                    reclaim_sig = sig,
                    "reclaim tx failed on chain, reverting to attested"
                );
                storage.revert_submitted_to_attested(row.id).await?;
            }
            SignatureStatus::NotFound | SignatureStatus::Pending => {
                let age = now - row.updated_at;
                if age > SUBMIT_TIMEOUT_SECS {
                    tracing::warn!(
                        allocation_id = row.id,
                        reclaim_sig = sig,
                        age_secs = age,
                        "reclaim tx unconfirmed past timeout, reverting to attested"
                    );
                    storage.revert_submitted_to_attested(row.id).await?;
                }
            }
        }
    }
    Ok(())
}
