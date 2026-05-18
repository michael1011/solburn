//! Cloudflare Worker entrypoints for solburn. The state-machine logic itself
//! lives in `solburn_core::pipeline`; this crate provides only the platform
//! glue (D1 storage, JSON-RPC over Fetch, secrets, scheduled trigger).

// On non-wasm hosts the crate is just a placeholder (the cdylib is only useful
// on wasm32) — silence dead-code/unused-import warnings there.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

mod env;
mod http_fetch;
mod rpc_fetch;
mod storage_d1;

#[cfg(target_arch = "wasm32")]
use crate::env::{WorkerClock, WorkerWallet};
#[cfg(target_arch = "wasm32")]
use crate::http_fetch::WorkerHttp;
#[cfg(target_arch = "wasm32")]
use crate::rpc_fetch::WorkerRpc;
#[cfg(target_arch = "wasm32")]
use crate::storage_d1::D1Storage;
#[cfg(target_arch = "wasm32")]
use solana_sdk::{signature::Keypair, signer::Signer};
#[cfg(target_arch = "wasm32")]
use solburn_core::{Storage as _, pipeline};
#[cfg(target_arch = "wasm32")]
use std::sync::Once;
#[cfg(target_arch = "wasm32")]
use worker::{Env, Method, Request, Response, ScheduleContext, ScheduledEvent, console_log, event};

#[cfg(target_arch = "wasm32")]
static INIT_TRACING: Once = Once::new();

#[cfg(target_arch = "wasm32")]
fn init_tracing() {
    use tracing_subscriber::{filter::LevelFilter, fmt, prelude::*};
    use tracing_web::MakeWebConsoleWriter;

    INIT_TRACING.call_once(|| {
        let fmt_layer = fmt::layer()
            .with_ansi(false)
            .without_time()
            .with_writer(MakeWebConsoleWriter::new());
        tracing_subscriber::registry()
            .with(LevelFilter::DEBUG)
            .with(fmt_layer)
            .init();
    });
}

#[cfg(target_arch = "wasm32")]
fn with_cors(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    let _ = h.set("Access-Control-Allow-Origin", "*");
    let _ = h.set("Access-Control-Allow-Methods", "GET, POST, OPTIONS");
    let _ = h.set("Access-Control-Allow-Headers", "*");
    resp
}

#[cfg(target_arch = "wasm32")]
fn cors_preflight() -> worker::Result<Response> {
    let mut resp = Response::empty()?.with_status(204);
    let h = resp.headers_mut();
    let _ = h.set("Access-Control-Allow-Origin", "*");
    let _ = h.set("Access-Control-Allow-Methods", "GET, POST, OPTIONS");
    let _ = h.set("Access-Control-Allow-Headers", "*");
    let _ = h.set("Access-Control-Max-Age", "86400");
    Ok(resp)
}

#[cfg(target_arch = "wasm32")]
#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: worker::Context) -> worker::Result<Response> {
    if req.method() == Method::Options {
        return cors_preflight();
    }
    let resp = worker::Router::new()
        .post_async("/allocate", |_req, ctx| async move {
            match allocate(&ctx.env).await {
                Ok(json) => Response::from_json(&json),
                Err(e) => Response::error(format!("{e:#}"), 500),
            }
        })
        .get("/health", |_req, _ctx| Response::ok("ok"))
        .run(req, env)
        .await?;
    Ok(with_cors(resp))
}

#[cfg(target_arch = "wasm32")]
#[event(scheduled)]
async fn scheduled(_event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    init_tracing();
    if let Err(e) = run_tick(&env).await {
        console_log!("tick failed: {e:#}");
    }
}

#[cfg(target_arch = "wasm32")]
async fn allocate(env: &Env) -> anyhow::Result<serde_json::Value> {
    let db = env
        .d1("DB")
        .map_err(|e| anyhow::anyhow!("d1 binding: {e}"))?;
    let storage = D1Storage::new(db);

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
        .await?;

    Ok(serde_json::json!({
        "allocation_id": allocation_id,
        "event_rent_payer": {
            "pubkey": event_rent_payer_pubkey,
            "secret": event_rent_payer_secret,
        },
        "message_sent_event_data": {
            "pubkey": msed_pubkey,
            "secret": msed_secret,
        },
    }))
}

#[cfg(target_arch = "wasm32")]
async fn run_tick(env: &Env) -> anyhow::Result<()> {
    let db = env
        .d1("DB")
        .map_err(|e| anyhow::anyhow!("d1 binding: {e}"))?;
    let rpc_url = env
        .secret("SOLANA_RPC_URL")
        .map_err(|e| anyhow::anyhow!("SOLANA_RPC_URL secret: {e}"))?
        .to_string();
    let circle_base = env
        .var("CIRCLE_API_BASE")
        .map_err(|e| anyhow::anyhow!("CIRCLE_API_BASE: {e}"))?
        .to_string();
    let abandon_after_secs: i64 = env
        .var("ABANDON_AFTER_SECS")
        .ok()
        .map(|v| v.to_string())
        .and_then(|s| s.parse().ok())
        .unwrap_or(3600);
    let secret = env
        .secret("HOT_WALLET_KEYPAIR")
        .map_err(|e| anyhow::anyhow!("HOT_WALLET_KEYPAIR: {e}"))?
        .to_string();

    let storage = D1Storage::new(db);
    let rpc = WorkerRpc::new(rpc_url);
    let http = WorkerHttp;
    let wallet = WorkerWallet::from_secret_json(&secret)?;
    let clock = WorkerClock;

    pipeline::tick(
        &storage,
        &rpc,
        &http,
        &wallet,
        &clock,
        &circle_base,
        abandon_after_secs,
    )
    .await
}

// Allow the crate to compile on the host target so `cargo build --workspace`
// doesn't need an explicit --target. The cdylib is only useful on wasm32.
#[cfg(not(target_arch = "wasm32"))]
fn _placeholder() {}
