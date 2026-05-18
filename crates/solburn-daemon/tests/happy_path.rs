//! End-to-end happy-path test: pending → deposited → attested → reclaimed.
//! Drives a forked-mainnet surfpool validator; overrides Circle's
//! `MessageTransmitter` PDA so we can sign attestations ourselves; submits a
//! real CCTP V2 `depositForBurn`; advances the validator clock by 5+ days;
//! verifies the reclaim tx fires and the rent lands at the deposit fee payer.

mod common;

use anyhow::Result;
use common::{cctp_v2, circle_mock, solburn_in_process, surfnet};
use serde::Deserialize;
use solana_sdk::{
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    transaction::Transaction,
};
use solana_system_interface::instruction as system_instruction;
use solburn_core::Storage as _;
use std::time::Duration;

#[derive(Deserialize)]
struct AllocResp {
    allocation_id: i64,
    event_rent_payer: KeyOut,
    message_sent_event_data: KeyOut,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct KeyOut {
    pubkey: String,
    secret: Vec<u8>,
}

#[tokio::test]
async fn happy_path() -> Result<()> {
    // 1. Forked validator + Circle mock.
    let surfnet = surfnet::Surfnet::spawn().await?;
    let circle = circle_mock::start().await?;

    // 2. Override MessageTransmitter PDA so our test attester is the only enabled one.
    let attester_secret_bytes = [0x42u8; 32];
    let attester_secret = libsecp256k1::SecretKey::parse(&attester_secret_bytes)?;
    let attester_padded = cctp_v2::eth_attester_padded(&attester_secret);
    let mt_blob =
        cctp_v2::build_message_transmitter_override(&cctp_v2::MessageTransmitterOverride {
            attester_padded_pubkey: attester_padded,
            ..Default::default()
        });
    let mt_pda = Pubkey::find_program_address(
        &[b"message_transmitter"],
        &cctp_v2::MESSAGE_TRANSMITTER_V2_ID,
    )
    .0;
    surfnet
        .set_account(
            &mt_pda,
            10_000_000,
            &cctp_v2::MESSAGE_TRANSMITTER_V2_ID,
            &mt_blob,
        )
        .await?;

    // 3. Boot solburn in-process pointed at the forked RPC and the Circle mock.
    let solburn = solburn_in_process::start(&surfnet.rpc_url, &circle.base_url).await?;
    // Fund the hot wallet so it can fee-pay the reclaim tx.
    surfnet
        .airdrop(&solburn.hot_wallet.pubkey(), 1_000_000_000)
        .await?;

    // 4. Allocate.
    let http = reqwest::Client::new();
    let alloc: AllocResp = http
        .post(format!("{}/allocate", solburn.base_url))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let x_keypair = Keypair::try_from(alloc.event_rent_payer.secret.as_slice())
        .map_err(|e| anyhow::anyhow!("rebuild X: {e}"))?;
    let y_keypair = Keypair::try_from(alloc.message_sent_event_data.secret.as_slice())
        .map_err(|e| anyhow::anyhow!("rebuild Y: {e}"))?;

    // 5. User wallet, USDC + SOL, build & submit real depositForBurn.
    let user = Keypair::new();
    surfnet.airdrop(&user.pubkey(), 1_000_000_000).await?;
    surfnet
        .set_token_account(&user.pubkey(), &cctp_v2::USDC_MAINNET, 10_000_000) // 10 USDC
        .await?;
    // Wait for airdrop / token cheats to settle one slot.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let rent = solburn
        .worker
        .rpc
        .get_minimum_balance_for_rent_exemption(428)
        .await?;
    let prefund_ix = system_instruction::transfer(&user.pubkey(), &x_keypair.pubkey(), rent);

    let mint_recipient = [0x11u8; 32]; // arbitrary bytes32 destination
    let destination_caller = [0u8; 32];
    let deposit_ix = cctp_v2::deposit_for_burn_ix(&cctp_v2::DepositForBurnInputs {
        owner: &user.pubkey(),
        event_rent_payer: &x_keypair.pubkey(),
        message_sent_event_data: &y_keypair.pubkey(),
        burn_token_mint: &cctp_v2::USDC_MAINNET,
        amount: 1_000_000,     // 1 USDC
        destination_domain: 0, // Ethereum
        mint_recipient,
        destination_caller,
        max_fee: 100,
        min_finality_threshold: 1000,
    })?;

    let blockhash = solburn.worker.rpc.get_latest_blockhash().await?;
    let tx = Transaction::new_signed_with_payer(
        &[prefund_ix, deposit_ix],
        Some(&user.pubkey()),
        &[&user, &x_keypair, &y_keypair],
        blockhash,
    );
    let deposit_sig = solburn.worker.rpc.send_and_confirm_transaction(&tx).await?;
    eprintln!("deposit signature: {deposit_sig}");

    // 6. Drive worker: pending → deposited.
    solburn.worker.tick().await?;
    let row = solburn
        .storage
        .get(alloc.allocation_id)
        .await?
        .expect("row exists");
    assert_eq!(row.status, "deposited", "status after tick #1");
    assert_eq!(
        row.payout_address.as_deref(),
        Some(user.pubkey().to_string().as_str()),
        "payout = deposit fee payer"
    );

    // 7. Backdate MessageSent.created_at via setAccount so both the worker's
    //    `SystemTime::now()` check AND the on-chain 5-day check are satisfied
    //    without having to time-travel the host's wall-clock. (The validator
    //    clock advances naturally; we just need created_at far enough in the
    //    past.) created_at lives at byte offset 8 (disc) + 32 (rent_payer) = 40,
    //    8 bytes LE.
    let msed_account = solburn.worker.rpc.get_account(&y_keypair.pubkey()).await?;
    let mut backdated_data = msed_account.data.clone();
    let backdated_secs: i64 = 1;
    backdated_data[40..48].copy_from_slice(&backdated_secs.to_le_bytes());
    surfnet
        .set_account(
            &y_keypair.pubkey(),
            msed_account.lamports,
            &cctp_v2::MESSAGE_TRANSMITTER_V2_ID,
            &backdated_data,
        )
        .await?;

    // Build a destination_message and sign it. We reuse the source-emitted
    // bytes verbatim — the verifier only checks `keccak256(blob)` against
    // our attester's signature.
    let parsed = solburn::cctp::parse_message_sent(&backdated_data)?;
    let destination_message = parsed.message.clone();
    let attestation = cctp_v2::synthetic_attestation(&attester_secret, &destination_message);
    circle
        .set_attestation(&deposit_sig.to_string(), &attestation, &destination_message)
        .await;

    // 8. Drive worker once more: deposited → attested → reclaimed in one tick.
    //    (advance_deposited and advance_attested run sequentially per tick;
    //    with both conditions already met, the row goes all the way through.)
    let user_balance_before = solburn.worker.rpc.get_balance(&user.pubkey()).await?;
    solburn.worker.tick().await?;
    let row = solburn
        .storage
        .get(alloc.allocation_id)
        .await?
        .expect("row exists");
    assert_eq!(row.status, "reclaimed", "status after tick #2");

    // 9. Rent landed at the user wallet.
    let user_balance_after = solburn.worker.rpc.get_balance(&user.pubkey()).await?;
    assert!(
        user_balance_after > user_balance_before,
        "user balance after ({user_balance_after}) should exceed before ({user_balance_before}) by rent"
    );

    Ok(())
}
