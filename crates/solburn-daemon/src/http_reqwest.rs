use anyhow::{Context, Result};
use solburn_core::HttpClient;
use std::time::Duration;

pub struct ReqwestClient {
    inner: reqwest::Client,
}

impl ReqwestClient {
    pub fn new() -> Self {
        Self {
            inner: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .expect("reqwest client"),
        }
    }
}

impl Default for ReqwestClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient for ReqwestClient {
    async fn get_json(&self, url: &str) -> Result<Option<serde_json::Value>> {
        let resp = self
            .inner
            .get(url)
            .header("accept", "application/json")
            .send()
            .await
            .context("http GET")?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            anyhow::bail!(
                "http {}: {}",
                resp.status(),
                resp.text().await.unwrap_or_default()
            );
        }
        let body: serde_json::Value = resp.json().await.context("http json")?;
        Ok(Some(body))
    }
}
