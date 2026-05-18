//! CCTP V2 test helpers: depositForBurn ix builder, MessageTransmitter override
//! blob, attestation signer. PDA seeds cribbed from Circle's V2 source and
//! cross-checked against `boltz-web-app-backup/src/utils/cctp/solana.ts`.

use anyhow::{Context, Result};
use borsh::BorshSerialize;
use solana_sdk::{
    hash::hashv,
    instruction::{AccountMeta, Instruction},
    keccak,
    pubkey::Pubkey,
};
use std::sync::LazyLock;

pub const MESSAGE_TRANSMITTER_V2_ID: Pubkey =
    solana_sdk::pubkey!("CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC");
pub const TOKEN_MESSENGER_MINTER_V2_ID: Pubkey =
    solana_sdk::pubkey!("CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe");
pub const SPL_TOKEN_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const ASSOCIATED_TOKEN_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
pub const USDC_MAINNET: Pubkey =
    solana_sdk::pubkey!("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
pub const SYSTEM_PROGRAM_ID: Pubkey = solana_sdk::pubkey!("11111111111111111111111111111111");

pub const SOLANA_DOMAIN: u32 = 5;

fn anchor_disc(name: &str) -> [u8; 8] {
    let h = hashv(&[name.as_bytes()]).to_bytes();
    let mut d = [0u8; 8];
    d.copy_from_slice(&h[..8]);
    d
}

static DEPOSIT_FOR_BURN_DISC: LazyLock<[u8; 8]> =
    LazyLock::new(|| anchor_disc("global:deposit_for_burn"));

static MESSAGE_TRANSMITTER_DISC: LazyLock<[u8; 8]> =
    LazyLock::new(|| anchor_disc("account:MessageTransmitter"));

#[derive(BorshSerialize)]
struct DepositForBurnArgs {
    amount: u64,
    destination_domain: u32,
    mint_recipient: [u8; 32],
    destination_caller: [u8; 32],
    max_fee: u64,
    min_finality_threshold: u32,
}

pub struct DepositForBurnInputs<'a> {
    pub owner: &'a Pubkey,
    pub event_rent_payer: &'a Pubkey,
    pub message_sent_event_data: &'a Pubkey,
    pub burn_token_mint: &'a Pubkey,
    pub amount: u64,
    pub destination_domain: u32,
    pub mint_recipient: [u8; 32],
    pub destination_caller: [u8; 32],
    pub max_fee: u64,
    pub min_finality_threshold: u32,
}

pub fn deposit_for_burn_ix(input: &DepositForBurnInputs<'_>) -> Result<Instruction> {
    let derive =
        |seeds: &[&[u8]]| Pubkey::find_program_address(seeds, &TOKEN_MESSENGER_MINTER_V2_ID).0;

    let sender_authority = derive(&[b"sender_authority"]);
    let denylist_account = derive(&[b"denylist_account", input.owner.as_ref()]);
    let token_messenger = derive(&[b"token_messenger"]);
    let domain_str = input.destination_domain.to_string();
    let remote_token_messenger = derive(&[b"remote_token_messenger", domain_str.as_bytes()]);
    let token_minter = derive(&[b"token_minter"]);
    let local_token = derive(&[b"local_token", input.burn_token_mint.as_ref()]);
    let event_authority = derive(&[b"__event_authority"]);
    let message_transmitter =
        Pubkey::find_program_address(&[b"message_transmitter"], &MESSAGE_TRANSMITTER_V2_ID).0;
    let burn_token_account = associated_token_address(input.owner, input.burn_token_mint);

    let args = DepositForBurnArgs {
        amount: input.amount,
        destination_domain: input.destination_domain,
        mint_recipient: input.mint_recipient,
        destination_caller: input.destination_caller,
        max_fee: input.max_fee,
        min_finality_threshold: input.min_finality_threshold,
    };
    let mut data = Vec::with_capacity(8 + 88);
    data.extend_from_slice(DEPOSIT_FOR_BURN_DISC.as_ref());
    args.serialize(&mut data).context("serialize args")?;

    Ok(Instruction {
        program_id: TOKEN_MESSENGER_MINTER_V2_ID,
        accounts: vec![
            AccountMeta::new_readonly(*input.owner, true),
            AccountMeta::new(*input.event_rent_payer, true),
            AccountMeta::new_readonly(sender_authority, false),
            AccountMeta::new(burn_token_account, false),
            AccountMeta::new_readonly(denylist_account, false),
            AccountMeta::new(message_transmitter, false),
            AccountMeta::new_readonly(token_messenger, false),
            AccountMeta::new_readonly(remote_token_messenger, false),
            AccountMeta::new_readonly(token_minter, false),
            AccountMeta::new(local_token, false),
            AccountMeta::new(*input.burn_token_mint, false),
            AccountMeta::new(*input.message_sent_event_data, true),
            AccountMeta::new_readonly(MESSAGE_TRANSMITTER_V2_ID, false),
            AccountMeta::new_readonly(TOKEN_MESSENGER_MINTER_V2_ID, false),
            AccountMeta::new_readonly(SPL_TOKEN_PROGRAM_ID, false),
            AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
            AccountMeta::new_readonly(event_authority, false),
            AccountMeta::new_readonly(TOKEN_MESSENGER_MINTER_V2_ID, false),
        ],
        data,
    })
}

pub fn associated_token_address(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[owner.as_ref(), SPL_TOKEN_PROGRAM_ID.as_ref(), mint.as_ref()],
        &ASSOCIATED_TOKEN_PROGRAM_ID,
    )
    .0
}

/// Derive the EVM-style 20-byte address from a secp256k1 secret key, then pack
/// it into a 32-byte buffer with 12 leading zero bytes (the format Circle
/// stores in `MessageTransmitter::enabled_attesters`).
pub fn eth_attester_padded(secret: &libsecp256k1::SecretKey) -> [u8; 32] {
    let pk = libsecp256k1::PublicKey::from_secret_key(secret);
    let serialized = pk.serialize(); // 65 bytes: 0x04 || X(32) || Y(32)
    let h = keccak::hashv(&[&serialized[1..]]).to_bytes();
    let mut out = [0u8; 32];
    out[12..].copy_from_slice(&h[12..]);
    out
}

pub struct MessageTransmitterOverride {
    pub attester_padded_pubkey: [u8; 32],
    pub local_domain: u32,
    pub version: u32,
    pub max_message_body_size: u64,
}

impl Default for MessageTransmitterOverride {
    fn default() -> Self {
        Self {
            attester_padded_pubkey: [0u8; 32],
            local_domain: SOLANA_DOMAIN,
            version: 1,
            max_message_body_size: 8192,
        }
    }
}

/// Build a 193-byte borsh blob for surfpool's `surfnet_setAccount` cheat that
/// replaces the `MessageTransmitter` PDA. Threshold=1, single attester. The
/// owner/attester_manager/pauser fields are set to non-default unique pubkeys
/// to satisfy `MessageTransmitter::validate()`.
pub fn build_message_transmitter_override(o: &MessageTransmitterOverride) -> Vec<u8> {
    let mut out = Vec::with_capacity(193);
    out.extend_from_slice(MESSAGE_TRANSMITTER_DISC.as_ref());
    out.extend_from_slice(Pubkey::new_unique().as_ref()); // owner
    out.extend_from_slice(Pubkey::new_unique().as_ref()); // pending_owner
    out.extend_from_slice(Pubkey::new_unique().as_ref()); // attester_manager
    out.extend_from_slice(Pubkey::new_unique().as_ref()); // pauser
    out.push(0u8); // paused
    out.extend_from_slice(&o.local_domain.to_le_bytes());
    out.extend_from_slice(&o.version.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // signature_threshold
    out.extend_from_slice(&1u32.to_le_bytes()); // enabled_attesters vec_len
    out.extend_from_slice(&o.attester_padded_pubkey);
    out.extend_from_slice(&o.max_message_body_size.to_le_bytes());
    debug_assert_eq!(out.len(), 193, "MessageTransmitter override layout drift");
    out
}

/// Sign a synthetic V2 attestation for `destination_message`.
/// Returns 65 bytes: r||s||v where v = recovery_id + 27.
/// Forces low-S to satisfy Circle's verifier.
pub fn synthetic_attestation(
    secret: &libsecp256k1::SecretKey,
    destination_message: &[u8],
) -> [u8; 65] {
    let digest = keccak::hashv(&[destination_message]).to_bytes();
    let msg = libsecp256k1::Message::parse(&digest);
    let (mut sig, mut rec) = libsecp256k1::sign(&msg, secret);
    if sig.s.is_high() {
        sig.s = -sig.s;
        rec = libsecp256k1::RecoveryId::parse(rec.serialize() ^ 1).unwrap();
    }
    let serialized = sig.serialize();
    let mut out = [0u8; 65];
    out[..64].copy_from_slice(&serialized);
    out[64] = rec.serialize() + 27;
    out
}
