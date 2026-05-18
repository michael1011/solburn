use anyhow::{Result, anyhow, ensure};
use borsh::BorshSerialize;
use solana_sdk::{
    hash::hashv,
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use std::sync::LazyLock;

pub const MESSAGE_TRANSMITTER_V2_ID: Pubkey =
    solana_sdk::pubkey!("CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC");

pub const EVENT_ACCOUNT_WINDOW_SECONDS: i64 = 60 * 60 * 24 * 5;

fn anchor_discriminator(name: &str) -> [u8; 8] {
    let h = hashv(&[name.as_bytes()]).to_bytes();
    let mut d = [0u8; 8];
    d.copy_from_slice(&h[..8]);
    d
}

static RECLAIM_EVENT_ACCOUNT_DISC: LazyLock<[u8; 8]> =
    LazyLock::new(|| anchor_discriminator("global:reclaim_event_account"));

static MESSAGE_SENT_DISC: LazyLock<[u8; 8]> =
    LazyLock::new(|| anchor_discriminator("account:MessageSent"));

pub fn message_transmitter_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"message_transmitter"], &MESSAGE_TRANSMITTER_V2_ID).0
}

#[derive(BorshSerialize)]
struct ReclaimEventAccountParams {
    attestation: Vec<u8>,
    destination_message: Vec<u8>,
}

pub fn reclaim_event_account_ix(
    payee: &Pubkey,
    message_sent_event_data: &Pubkey,
    attestation: Vec<u8>,
    destination_message: Vec<u8>,
) -> Result<Instruction> {
    let params = ReclaimEventAccountParams {
        attestation,
        destination_message,
    };
    let mut data = Vec::with_capacity(8 + 64);
    data.extend_from_slice(RECLAIM_EVENT_ACCOUNT_DISC.as_ref());
    params.serialize(&mut data)?;

    Ok(Instruction {
        program_id: MESSAGE_TRANSMITTER_V2_ID,
        accounts: vec![
            AccountMeta::new(*payee, true),
            AccountMeta::new(message_transmitter_pda(), false),
            AccountMeta::new(*message_sent_event_data, false),
        ],
        data,
    })
}

#[allow(dead_code)]
pub struct ParsedMessageSent {
    pub rent_payer: Pubkey,
    pub created_at: i64,
    pub message: Vec<u8>,
}

pub fn parse_message_sent(account_data: &[u8]) -> Result<ParsedMessageSent> {
    ensure!(
        account_data.len() >= 8 + 32 + 8 + 4,
        "MessageSent account too small ({} bytes)",
        account_data.len()
    );
    ensure!(
        account_data[..8] == *MESSAGE_SENT_DISC.as_ref(),
        "MessageSent discriminator mismatch"
    );

    let mut cur = 8;
    let rent_payer = Pubkey::new_from_array(
        account_data[cur..cur + 32]
            .try_into()
            .map_err(|_| anyhow!("rent_payer slice"))?,
    );
    cur += 32;

    let created_at = i64::from_le_bytes(
        account_data[cur..cur + 8]
            .try_into()
            .map_err(|_| anyhow!("created_at slice"))?,
    );
    cur += 8;

    let message_len = u32::from_le_bytes(
        account_data[cur..cur + 4]
            .try_into()
            .map_err(|_| anyhow!("message_len slice"))?,
    ) as usize;
    cur += 4;
    ensure!(
        account_data.len() >= cur + message_len,
        "MessageSent message bytes truncated"
    );
    let message = account_data[cur..cur + message_len].to_vec();

    Ok(ParsedMessageSent {
        rent_payer,
        created_at,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reclaim_event_account_discriminator_matches_idl() {
        assert_eq!(
            *RECLAIM_EVENT_ACCOUNT_DISC,
            [94, 198, 180, 159, 131, 236, 15, 174]
        );
    }

    #[test]
    fn message_sent_discriminator_matches_idl() {
        assert_eq!(*MESSAGE_SENT_DISC, [131, 100, 133, 56, 166, 225, 151, 60]);
    }

    #[test]
    fn ix_data_starts_with_discriminator_and_two_vec_lengths() {
        let ix = reclaim_event_account_ix(
            &Pubkey::new_unique(),
            &Pubkey::new_unique(),
            vec![0xAA; 65],
            vec![0xBB; 376],
        )
        .unwrap();
        assert_eq!(ix.data[..8], *RECLAIM_EVENT_ACCOUNT_DISC);
        let attestation_len = u32::from_le_bytes(ix.data[8..12].try_into().unwrap());
        assert_eq!(attestation_len, 65);
        let attestation_end = 12 + 65;
        let dst_len = u32::from_le_bytes(
            ix.data[attestation_end..attestation_end + 4]
                .try_into()
                .unwrap(),
        );
        assert_eq!(dst_len, 376);
    }

    #[test]
    fn parse_round_trip() {
        let mut data = Vec::new();
        data.extend_from_slice(MESSAGE_SENT_DISC.as_ref());
        let rp = Pubkey::new_unique();
        data.extend_from_slice(rp.as_ref());
        data.extend_from_slice(&1_700_000_000i64.to_le_bytes());
        let body: Vec<u8> = (0..376u32).map(|i| (i % 251) as u8).collect();
        data.extend_from_slice(&(body.len() as u32).to_le_bytes());
        data.extend_from_slice(&body);

        let parsed = parse_message_sent(&data).unwrap();
        assert_eq!(parsed.rent_payer, rp);
        assert_eq!(parsed.created_at, 1_700_000_000);
        assert_eq!(parsed.message, body);
    }
}
