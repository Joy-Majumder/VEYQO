//! Schema migrations applied in order on database open.

use chrono::Utc;
use sqlx::SqlitePool;
use veyqo_core::HarnessError;

use crate::database::{format_time, storage_error};

/// Ordered migrations. Never change an entry that has shipped; add a new one.
const MIGRATIONS: &[(i64, &str)] = &[(1, include_str!("../migrations/0001_initial.sql"))];

/// Apply all migrations that are not yet recorded in `schema_migrations`.
pub(crate) async fn migrate(pool: &SqlitePool) -> Result<(), HarnessError> {
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY NOT NULL,
            applied_at TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await
    .map_err(storage_error)?;

    for (version, sql) in MIGRATIONS {
        let applied: Option<i64> =
            sqlx::query_scalar("SELECT version FROM schema_migrations WHERE version = ?")
                .bind(version)
                .fetch_optional(pool)
                .await
                .map_err(storage_error)?;
        if applied.is_some() {
            continue;
        }

        let mut tx = pool.begin().await.map_err(storage_error)?;
        sqlx::raw_sql(sql)
            .execute(&mut *tx)
            .await
            .map_err(storage_error)?;
        sqlx::query("INSERT INTO schema_migrations (version, applied_at) VALUES (?, ?)")
            .bind(version)
            .bind(format_time(Utc::now()))
            .execute(&mut *tx)
            .await
            .map_err(storage_error)?;
        tx.commit().await.map_err(storage_error)?;
    }

    Ok(())
}
