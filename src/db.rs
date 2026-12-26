use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Opens the database file, creating it if needed, and brings its tables up
/// to date.
///
/// Two servers may have it open for a short time while a new version takes
/// over from the old one, so a writer waits for another rather than failing.
pub async fn open(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(10))
        // Overwrite deleted PINs and passwords instead of leaving them in free pages.
        .pragma("secure_delete", "ON");
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await?;
    sqlx::migrate!().run(&pool).await?;
    prune(&pool, now()).await?;
    Ok(pool)
}

/// A transaction that takes the write lock at once, so that it can read and
/// then write without another writer coming between.
pub async fn write(
    db: &SqlitePool,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, sqlx::Error> {
    db.begin_with("BEGIN IMMEDIATE").await
}

/// Deletes expired tokens, and commands older than 30 days.
pub async fn prune(db: &SqlitePool, now: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM tokens WHERE expires_at <= ?")
        .bind(now)
        .execute(db)
        .await?;
    sqlx::query("DELETE FROM commands WHERE created_at < ?")
        .bind(now - 30 * 24 * 3600 * 1000)
        .execute(db)
        .await?;
    Ok(())
}

pub fn now() -> i64 {
    let now = OffsetDateTime::now_utc();
    now.unix_timestamp() * 1000 + i64::from(now.millisecond())
}

/// A stored time as text, to the second. The app reads this form.
pub fn text_time(millis: i64) -> String {
    OffsetDateTime::from_unix_timestamp(millis.div_euclid(1000))
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

/// A stored JSON text as a value. `None` for a missing or broken one.
pub fn json(text: Option<String>) -> Option<Value> {
    text.and_then(|t| serde_json::from_str(&t).ok())
}

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
