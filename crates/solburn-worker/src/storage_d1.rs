//! D1 (Cloudflare's SQLite-compatible binding) implementation of the core
//! `Storage` trait. Schema matches the daemon's `migrations/sqlite/` schema —
//! applied via `wrangler d1 migrations apply`.

use anyhow::{Result, anyhow};
use solburn_core::{Allocation, Storage as StorageTrait};

#[cfg(target_arch = "wasm32")]
use {js_sys::Uint8Array, wasm_bindgen::JsValue, worker::D1Database};

#[cfg(target_arch = "wasm32")]
pub struct D1Storage {
    db: D1Database,
}

#[cfg(not(target_arch = "wasm32"))]
pub struct D1Storage;

#[cfg(target_arch = "wasm32")]
impl D1Storage {
    pub fn new(db: D1Database) -> Self {
        Self { db }
    }
}

#[cfg(target_arch = "wasm32")]
fn js_bytes(b: &[u8]) -> JsValue {
    Uint8Array::from(b).into()
}

#[cfg(target_arch = "wasm32")]
fn js_i64(n: i64) -> JsValue {
    // D1 binds numeric values as JS Number; for our timestamps and ids in the
    // i32 range this is precise. (If we ever store IDs > 2^53 this needs to
    // become a BigInt.)
    JsValue::from_f64(n as f64)
}

#[cfg(target_arch = "wasm32")]
fn now_secs() -> i64 {
    (worker::Date::now().as_millis() / 1000) as i64
}

impl StorageTrait for D1Storage {
    #[cfg(target_arch = "wasm32")]
    async fn insert(
        &self,
        event_rent_payer_pubkey: &str,
        event_rent_payer_secret: &[u8],
        message_sent_event_data_pubkey: &str,
        message_sent_event_data_secret: &[u8],
    ) -> Result<i64> {
        let now = now_secs();
        let stmt = self.db.prepare(
            "INSERT INTO allocations (
                event_rent_payer_pubkey, event_rent_payer_secret,
                message_sent_event_data_pubkey, message_sent_event_data_secret,
                status, created_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
        );
        let id: Option<i64> = stmt
            .bind(&[
                JsValue::from_str(event_rent_payer_pubkey),
                js_bytes(event_rent_payer_secret),
                JsValue::from_str(message_sent_event_data_pubkey),
                js_bytes(message_sent_event_data_secret),
                JsValue::from_str(solburn_core::STATUS_PENDING),
                js_i64(now),
                js_i64(now),
            ])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .first::<i64>(Some("id"))
            .await
            .map_err(|e| anyhow!("d1 insert: {e}"))?;
        id.ok_or_else(|| anyhow!("insert returned no row"))
    }

    #[cfg(target_arch = "wasm32")]
    async fn list_by_status(&self, status: &str) -> Result<Vec<Allocation>> {
        let stmt = self.db.prepare(
            "SELECT id, event_rent_payer_pubkey, event_rent_payer_secret,
                    message_sent_event_data_pubkey, message_sent_event_data_secret,
                    payout_address, status,
                    deposit_signature, attestation, destination_message, source_message,
                    reclaim_signature, created_at, updated_at
             FROM allocations WHERE status = ? ORDER BY id",
        );
        let result = stmt
            .bind(&[JsValue::from_str(status)])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .all()
            .await
            .map_err(|e| anyhow!("d1 query: {e}"))?;
        result
            .results::<Allocation>()
            .map_err(|e| anyhow!("d1 deserialize rows: {e}"))
    }

    #[cfg(target_arch = "wasm32")]
    async fn mark_deposited(
        &self,
        id: i64,
        deposit_signature: &str,
        payout_address: &str,
    ) -> Result<()> {
        self.db
            .prepare(
                "UPDATE allocations
                 SET status = ?, deposit_signature = ?, payout_address = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(&[
                JsValue::from_str(solburn_core::STATUS_DEPOSITED),
                JsValue::from_str(deposit_signature),
                JsValue::from_str(payout_address),
                js_i64(now_secs()),
                js_i64(id),
            ])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .run()
            .await
            .map_err(|e| anyhow!("d1 update: {e}"))?;
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    async fn mark_attested(
        &self,
        id: i64,
        attestation: &[u8],
        destination_message: &[u8],
        source_message: &[u8],
    ) -> Result<()> {
        self.db
            .prepare(
                "UPDATE allocations
                 SET status = ?, attestation = ?, destination_message = ?, source_message = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(&[
                JsValue::from_str(solburn_core::STATUS_ATTESTED),
                js_bytes(attestation),
                js_bytes(destination_message),
                js_bytes(source_message),
                js_i64(now_secs()),
                js_i64(id),
            ])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .run()
            .await
            .map_err(|e| anyhow!("d1 update: {e}"))?;
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    async fn mark_submitted(&self, id: i64, reclaim_signature: &str) -> Result<()> {
        self.db
            .prepare(
                "UPDATE allocations
                 SET status = ?, reclaim_signature = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(&[
                JsValue::from_str(solburn_core::STATUS_SUBMITTED),
                JsValue::from_str(reclaim_signature),
                js_i64(now_secs()),
                js_i64(id),
            ])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .run()
            .await
            .map_err(|e| anyhow!("d1 update: {e}"))?;
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    async fn revert_submitted_to_attested(&self, id: i64) -> Result<()> {
        self.db
            .prepare(
                "UPDATE allocations
                 SET status = ?, reclaim_signature = NULL, updated_at = ?
                 WHERE id = ?",
            )
            .bind(&[
                JsValue::from_str(solburn_core::STATUS_ATTESTED),
                js_i64(now_secs()),
                js_i64(id),
            ])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .run()
            .await
            .map_err(|e| anyhow!("d1 update: {e}"))?;
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    async fn mark_reclaimed(&self, id: i64, reclaim_signature: &str) -> Result<()> {
        self.db
            .prepare(
                "UPDATE allocations
                 SET status = ?, reclaim_signature = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(&[
                JsValue::from_str(solburn_core::STATUS_RECLAIMED),
                JsValue::from_str(reclaim_signature),
                js_i64(now_secs()),
                js_i64(id),
            ])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .run()
            .await
            .map_err(|e| anyhow!("d1 update: {e}"))?;
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    async fn abandon_old_pending(&self, older_than_secs: i64) -> Result<u64> {
        let now = now_secs();
        let cutoff = now - older_than_secs;
        let result = self
            .db
            .prepare(
                "UPDATE allocations
                 SET status = ?, updated_at = ?
                 WHERE status = ? AND created_at < ?",
            )
            .bind(&[
                JsValue::from_str(solburn_core::STATUS_ABANDONED),
                js_i64(now),
                JsValue::from_str(solburn_core::STATUS_PENDING),
                js_i64(cutoff),
            ])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .run()
            .await
            .map_err(|e| anyhow!("d1 update: {e}"))?;
        Ok(result
            .meta()
            .ok()
            .flatten()
            .and_then(|m| m.changes)
            .unwrap_or(0) as u64)
    }

    #[cfg(target_arch = "wasm32")]
    async fn get(&self, id: i64) -> Result<Option<Allocation>> {
        let stmt = self.db.prepare(
            "SELECT id, event_rent_payer_pubkey, event_rent_payer_secret,
                    message_sent_event_data_pubkey, message_sent_event_data_secret,
                    payout_address, status,
                    deposit_signature, attestation, destination_message, source_message,
                    reclaim_signature, created_at, updated_at
             FROM allocations WHERE id = ?",
        );
        stmt.bind(&[js_i64(id)])
            .map_err(|e| anyhow!("d1 bind: {e}"))?
            .first::<Allocation>(None)
            .await
            .map_err(|e| anyhow!("d1 query: {e}"))
    }

    // Native-arch stubs (only needed because D1Storage lives in the worker
    // crate and the workspace builds the worker for the host target by default
    // when running e.g. `cargo build --workspace`).

    #[cfg(not(target_arch = "wasm32"))]
    async fn insert(&self, _: &str, _: &[u8], _: &str, _: &[u8]) -> Result<i64> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn list_by_status(&self, _: &str) -> Result<Vec<Allocation>> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn mark_deposited(&self, _: i64, _: &str, _: &str) -> Result<()> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn mark_attested(&self, _: i64, _: &[u8], _: &[u8], _: &[u8]) -> Result<()> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn mark_submitted(&self, _: i64, _: &str) -> Result<()> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn revert_submitted_to_attested(&self, _: i64) -> Result<()> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn mark_reclaimed(&self, _: i64, _: &str) -> Result<()> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn abandon_old_pending(&self, _: i64) -> Result<u64> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn get(&self, _: i64) -> Result<Option<Allocation>> {
        Err(anyhow!("D1Storage only available on wasm32"))
    }
}
