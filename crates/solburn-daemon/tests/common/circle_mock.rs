//! In-process axum mock of Circle's iris-api `/v2/messages/5?transactionHash=…`
//! endpoint. Returns canned `(destination_message, attestation)` pairs keyed
//! by source-tx signature.

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct CircleMock {
    state: Arc<Mutex<HashMap<String, AttestationEntry>>>,
    pub base_url: String,
    handle: Arc<tokio::task::JoinHandle<()>>,
}

#[derive(Clone)]
struct AttestationEntry {
    message_hex: String,
    attestation_hex: String,
}

#[derive(Deserialize)]
struct QueryParams {
    #[serde(rename = "transactionHash")]
    transaction_hash: Option<String>,
}

#[derive(Serialize)]
struct MessageEntry {
    message: String,
    attestation: String,
}

#[derive(Serialize)]
struct MessagesResponse {
    messages: Vec<MessageEntry>,
}

pub async fn start() -> Result<CircleMock> {
    let state: Arc<Mutex<HashMap<String, AttestationEntry>>> = Arc::new(Mutex::new(HashMap::new()));
    let app = Router::new()
        .route("/v2/messages/{domain}", get(handle_messages))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .context("circle_mock bind")?;
    let addr = listener.local_addr().context("circle_mock addr")?;
    let base_url = format!("http://{addr}");

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(CircleMock {
        state,
        base_url,
        handle: Arc::new(handle),
    })
}

impl CircleMock {
    pub async fn set_attestation(
        &self,
        source_signature: &str,
        attestation: &[u8],
        destination_message: &[u8],
    ) {
        self.state.lock().await.insert(
            source_signature.to_string(),
            AttestationEntry {
                message_hex: format!("0x{}", hex::encode(destination_message)),
                attestation_hex: format!("0x{}", hex::encode(attestation)),
            },
        );
    }
}

impl Drop for CircleMock {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn handle_messages(
    State(state): State<Arc<Mutex<HashMap<String, AttestationEntry>>>>,
    Path(_domain): Path<u32>,
    Query(q): Query<QueryParams>,
) -> Result<Json<MessagesResponse>, StatusCode> {
    let sig = q.transaction_hash.ok_or(StatusCode::BAD_REQUEST)?;
    let map = state.lock().await;
    let Some(entry) = map.get(&sig) else {
        return Err(StatusCode::NOT_FOUND);
    };
    Ok(Json(MessagesResponse {
        messages: vec![MessageEntry {
            message: entry.message_hex.clone(),
            attestation: entry.attestation_hex.clone(),
        }],
    }))
}
