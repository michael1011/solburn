use anyhow::{Context, Result, anyhow};
use solburn_core::{Allocation, Storage as StorageTrait};
use sqlx::any::{AnyPoolOptions, AnyRow};
use sqlx::{AnyPool, Row};
use std::sync::Once;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Storage {
    pool: AnyPool,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

enum Backend {
    Sqlite,
    Postgres,
}

fn detect_backend(url: &str) -> Result<Backend> {
    if url.starts_with("sqlite:") {
        Ok(Backend::Sqlite)
    } else if url.starts_with("postgres:") || url.starts_with("postgresql:") {
        Ok(Backend::Postgres)
    } else {
        Err(anyhow!(
            "unsupported database_url: {url}; expected sqlite: or postgres:// scheme"
        ))
    }
}

static INIT_DRIVERS: Once = Once::new();

// sqlx-sqlite's default open mode is rw (no create). Inject mode=rwc for
// file-backed sqlite URLs that don't already specify a mode, so users get
// create-if-missing behavior without remembering the flag.
fn normalize_url(database_url: &str, backend: &Backend) -> String {
    if !matches!(backend, Backend::Sqlite)
        || database_url.contains("mode=")
        || database_url.starts_with("sqlite::memory:")
    {
        return database_url.to_string();
    }
    let sep = if database_url.contains('?') { '&' } else { '?' };
    format!("{database_url}{sep}mode=rwc")
}

fn row_to_allocation(row: &AnyRow) -> sqlx::Result<Allocation> {
    Ok(Allocation {
        id: row.try_get("id")?,
        event_rent_payer_pubkey: row.try_get("event_rent_payer_pubkey")?,
        event_rent_payer_secret: row.try_get("event_rent_payer_secret")?,
        message_sent_event_data_pubkey: row.try_get("message_sent_event_data_pubkey")?,
        message_sent_event_data_secret: row.try_get("message_sent_event_data_secret")?,
        payout_address: row.try_get("payout_address")?,
        status: row.try_get("status")?,
        deposit_signature: row.try_get("deposit_signature")?,
        attestation: row.try_get("attestation")?,
        destination_message: row.try_get("destination_message")?,
        source_message: row.try_get("source_message")?,
        reclaim_signature: row.try_get("reclaim_signature")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

impl Storage {
    pub async fn open(database_url: &str) -> Result<Self> {
        INIT_DRIVERS.call_once(sqlx::any::install_default_drivers);
        let backend = detect_backend(database_url)?;
        let url = normalize_url(database_url, &backend);

        let pool = AnyPoolOptions::new()
            .max_connections(5)
            .connect(&url)
            .await
            .with_context(|| format!("connect to {url}"))?;

        match backend {
            Backend::Sqlite => sqlx::migrate!("./migrations/sqlite")
                .run(&pool)
                .await
                .context("run sqlite migrations")?,
            Backend::Postgres => sqlx::migrate!("./migrations/postgres")
                .run(&pool)
                .await
                .context("run postgres migrations")?,
        }

        Ok(Self { pool })
    }
}

impl StorageTrait for Storage {
    async fn insert(
        &self,
        event_rent_payer_pubkey: &str,
        event_rent_payer_secret: &[u8],
        message_sent_event_data_pubkey: &str,
        message_sent_event_data_secret: &[u8],
    ) -> Result<i64> {
        let now = now();
        let id: i64 = sqlx::query_scalar(
            r#"INSERT INTO allocations (
                event_rent_payer_pubkey, event_rent_payer_secret,
                message_sent_event_data_pubkey, message_sent_event_data_secret,
                status, created_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id"#,
        )
        .bind(event_rent_payer_pubkey)
        .bind(event_rent_payer_secret)
        .bind(message_sent_event_data_pubkey)
        .bind(message_sent_event_data_secret)
        .bind(solburn_core::STATUS_PENDING)
        .bind(now)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    async fn list_by_status(&self, status: &str) -> Result<Vec<Allocation>> {
        let rows = sqlx::query(
            r#"SELECT id, event_rent_payer_pubkey, event_rent_payer_secret,
                      message_sent_event_data_pubkey, message_sent_event_data_secret,
                      payout_address, status,
                      deposit_signature, attestation, destination_message, source_message,
                      reclaim_signature, created_at, updated_at
               FROM allocations WHERE status = ? ORDER BY id"#,
        )
        .bind(status)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(row_to_allocation)
            .collect::<sqlx::Result<_>>()
            .map_err(Into::into)
    }

    async fn mark_deposited(
        &self,
        id: i64,
        deposit_signature: &str,
        payout_address: &str,
    ) -> Result<()> {
        sqlx::query(
            r#"UPDATE allocations
               SET status = ?, deposit_signature = ?, payout_address = ?, updated_at = ?
               WHERE id = ?"#,
        )
        .bind(solburn_core::STATUS_DEPOSITED)
        .bind(deposit_signature)
        .bind(payout_address)
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn mark_attested(
        &self,
        id: i64,
        attestation: &[u8],
        destination_message: &[u8],
        source_message: &[u8],
    ) -> Result<()> {
        sqlx::query(
            r#"UPDATE allocations
               SET status = ?, attestation = ?, destination_message = ?, source_message = ?, updated_at = ?
               WHERE id = ?"#,
        )
        .bind(solburn_core::STATUS_ATTESTED)
        .bind(attestation)
        .bind(destination_message)
        .bind(source_message)
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn mark_submitted(&self, id: i64, reclaim_signature: &str) -> Result<()> {
        sqlx::query(
            r#"UPDATE allocations
               SET status = ?, reclaim_signature = ?, updated_at = ?
               WHERE id = ?"#,
        )
        .bind(solburn_core::STATUS_SUBMITTED)
        .bind(reclaim_signature)
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn revert_submitted_to_attested(&self, id: i64) -> Result<()> {
        sqlx::query(
            r#"UPDATE allocations
               SET status = ?, reclaim_signature = NULL, updated_at = ?
               WHERE id = ?"#,
        )
        .bind(solburn_core::STATUS_ATTESTED)
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn mark_reclaimed(&self, id: i64, reclaim_signature: &str) -> Result<()> {
        sqlx::query(
            r#"UPDATE allocations
               SET status = ?, reclaim_signature = ?, updated_at = ?
               WHERE id = ?"#,
        )
        .bind(solburn_core::STATUS_RECLAIMED)
        .bind(reclaim_signature)
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn abandon_old_pending(&self, older_than_secs: i64) -> Result<u64> {
        let cutoff = now() - older_than_secs;
        let result = sqlx::query(
            r#"UPDATE allocations
               SET status = ?, updated_at = ?
               WHERE status = ? AND created_at < ?"#,
        )
        .bind(solburn_core::STATUS_ABANDONED)
        .bind(now())
        .bind(solburn_core::STATUS_PENDING)
        .bind(cutoff)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    async fn get(&self, id: i64) -> Result<Option<Allocation>> {
        let row = sqlx::query(
            r#"SELECT id, event_rent_payer_pubkey, event_rent_payer_secret,
                      message_sent_event_data_pubkey, message_sent_event_data_secret,
                      payout_address, status,
                      deposit_signature, attestation, destination_message, source_message,
                      reclaim_signature, created_at, updated_at
               FROM allocations WHERE id = ?"#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref()
            .map(row_to_allocation)
            .transpose()
            .map_err(Into::into)
    }
}
