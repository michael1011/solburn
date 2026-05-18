use crate::storage::Storage;
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde::Serialize;
use solana_sdk::{signature::Keypair, signer::Signer};
use solburn_core::Storage as _;
use std::sync::Arc;

#[derive(Serialize)]
pub struct KeypairOut {
    pub pubkey: String,
    pub secret: Vec<u8>,
}

#[derive(Serialize)]
pub struct AllocateResponse {
    pub allocation_id: i64,
    pub event_rent_payer: KeypairOut,
    pub message_sent_event_data: KeypairOut,
}

pub async fn allocate(
    State(storage): State<Arc<Storage>>,
) -> Result<Json<AllocateResponse>, (StatusCode, String)> {
    let event_rent_payer = Keypair::new();
    let message_sent_event_data = Keypair::new();

    let event_rent_payer_pubkey = event_rent_payer.pubkey().to_string();
    let event_rent_payer_secret = event_rent_payer.to_bytes().to_vec();
    let msed_pubkey = message_sent_event_data.pubkey().to_string();
    let msed_secret = message_sent_event_data.to_bytes().to_vec();

    let allocation_id = storage
        .insert(
            &event_rent_payer_pubkey,
            &event_rent_payer_secret,
            &msed_pubkey,
            &msed_secret,
        )
        .await
        .map_err(internal)?;

    tracing::info!(
        allocation_id,
        event_rent_payer = %event_rent_payer_pubkey,
        message_sent_event_data = %msed_pubkey,
        "allocated"
    );

    Ok(Json(AllocateResponse {
        allocation_id,
        event_rent_payer: KeypairOut {
            pubkey: event_rent_payer_pubkey,
            secret: event_rent_payer_secret,
        },
        message_sent_event_data: KeypairOut {
            pubkey: msed_pubkey,
            secret: msed_secret,
        },
    }))
}

pub async fn health() -> impl IntoResponse {
    (StatusCode::OK, "ok")
}

fn internal<E: std::fmt::Display>(e: E) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}
