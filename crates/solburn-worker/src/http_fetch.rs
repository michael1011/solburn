//! Worker-side HttpClient impl using `worker::Fetch`. Used for the Circle iris
//! API (and any other GETs we add later).

use anyhow::{Result, anyhow};
use solburn_core::HttpClient;

#[cfg(target_arch = "wasm32")]
use worker::{Fetch, Request, RequestInit};

pub struct WorkerHttp;

impl HttpClient for WorkerHttp {
    #[cfg(target_arch = "wasm32")]
    async fn get_json(&self, url: &str) -> Result<Option<serde_json::Value>> {
        let req = Request::new_with_init(url, &RequestInit::new())
            .map_err(|e| anyhow!("build request: {e}"))?;
        let mut resp = Fetch::Request(req)
            .send()
            .await
            .map_err(|e| anyhow!("fetch: {e}"))?;
        let status = resp.status_code();
        if status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&status) {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("http {status}: {body}"));
        }
        let body: serde_json::Value = resp.json().await.map_err(|e| anyhow!("json: {e}"))?;
        Ok(Some(body))
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn get_json(&self, _url: &str) -> Result<Option<serde_json::Value>> {
        Err(anyhow!("WorkerHttp only available on wasm32"))
    }
}
