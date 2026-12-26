//! The paths for people and agents. All need the admin token.

use axum::extract::{Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::{FromRow, SqlitePool};
use subtle::ConstantTimeEq;

use crate::db::{json as parse, new_id, now, prune, text_time, write};
use crate::error::{Error, Result};
use crate::{App, catalog, device, random, settings, sha256};

/// A tablet reports every 30 seconds. Three missed reports make it offline.
const ONLINE_MS: i64 = 100_000;
const TOKEN_HOURS: i64 = 24;
const COMMAND_TTL: i64 = 600;

pub(crate) fn routes(app: App) -> Router<App> {
    Router::new()
        .route("/devices", get(list_devices))
        .route(
            "/devices/{id}",
            get(show_device).patch(rename_device).delete(remove_device),
        )
        .route(
            "/devices/{id}/config",
            get(show_config).patch(change_config),
        )
        .route(
            "/devices/{id}/commands",
            get(list_commands).post(send_command),
        )
        .route("/devices/{id}/screenshot", get(show_screenshot))
        .route("/commands/{id}", get(show_command))
        .route("/tokens", get(list_tokens).post(create_token))
        .route("/tokens/{id}", delete(revoke_token))
        .fallback(|| async { Error::not_found("no such path") })
        .layer(middleware::from_fn_with_state(app, only_admin))
}

async fn only_admin(State(app): State<App>, request: Request, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    let given = device::bearer(&parts).map(|t| sha256(t.as_bytes()));
    if !given.is_some_and(|hash| bool::from(hash.ct_eq(&*app.admin_hash))) {
        return Error::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "the admin token is missing or wrong",
        )
        .into_response();
    }
    next.run(Request::from_parts(parts, body)).await
}

#[derive(FromRow)]
struct DeviceRow {
    id: String,
    name: String,
    info: String,
    enrolled_at: i64,
    last_seen_at: Option<i64>,
    status: Option<String>,
    config_version: i64,
    reported_version: i64,
    waiting: bool,
}

const DEVICE: &str = "SELECT id, name, info, enrolled_at, last_seen_at, status, config_version,
    reported_version, (pending_config IS NOT NULL OR pending_secrets IS NOT NULL) AS waiting
    FROM devices WHERE removed = 0";

impl DeviceRow {
    fn short(&self) -> Value {
        let status = parse(self.status.clone()).unwrap_or_default();
        let online = self.last_seen_at.is_some_and(|t| now() - t < ONLINE_MS);
        json!({
            "id": self.id,
            "name": self.name,
            "online": online,
            "last_seen_at": self.last_seen_at.map(text_time),
            "current_url": status["app"]["current_url"],
            "screen_on": status["display"]["screen_on"],
            "battery": status["battery"]["level"],
            "config_pending": self.waiting,
        })
    }

    fn full(&self) -> Value {
        let mut value = self.short();
        value["enrolled_at"] = text_time(self.enrolled_at).into();
        value["config_version"] = self.config_version.into();
        value["config_version_on_tablet"] = self.reported_version.into();
        value["info"] = parse(Some(self.info.clone())).unwrap_or_default();
        value["status"] = parse(self.status.clone()).unwrap_or_default();
        value
    }
}

async fn list_devices(State(app): State<App>) -> Result<Json<Value>> {
    let rows: Vec<DeviceRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{DEVICE} ORDER BY name, id")))
            .fetch_all(&app.db)
            .await?;
    let devices: Vec<Value> = rows.iter().map(DeviceRow::short).collect();
    Ok(Json(json!({ "devices": devices })))
}

async fn device_row(db: &SqlitePool, id: &str) -> Result<DeviceRow> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{DEVICE} AND id = ?")))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(no_device)
}

fn no_device() -> Error {
    Error::not_found("no such device")
}

async fn show_device(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(device_row(&app.db, &id).await?.full()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    name: String,
}

async fn rename_device(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(body): Json<Rename>,
) -> Result<Json<Value>> {
    let name = checked_name(&body.name)?;
    sqlx::query("UPDATE devices SET name = ? WHERE id = ? AND removed = 0")
        .bind(name)
        .bind(&id)
        .execute(&app.db)
        .await?;
    Ok(Json(device_row(&app.db, &id).await?.full()))
}

fn checked_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(Error::invalid("a name has 1 to 80 characters on one line"));
    }
    Ok(name)
}

/// Deletes what is known of the tablet. Its key is kept, marked as removed,
/// so that the tablet can be told to leave whenever it next calls.
async fn remove_device(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let mut tx = write(&app.db).await?;
    let done = sqlx::query(
        "UPDATE devices SET removed = 1, info = '{}', status = NULL, reported_config = NULL,
                pending_config = NULL, pending_secrets = NULL
         WHERE id = ? AND removed = 0",
    )
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(no_device());
    }
    sqlx::query("DELETE FROM commands WHERE device_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM screenshots WHERE device_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(device = id, "removed");
    Ok(Json(json!({ "id": id, "removed": true })))
}

type ConfigRow = (Option<String>, Option<String>, Option<String>, i64, i64);

async fn show_config(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let row: Option<ConfigRow> = sqlx::query_as(
        "SELECT reported_config, pending_config, pending_secrets, config_version, reported_version
         FROM devices WHERE id = ? AND removed = 0",
    )
    .bind(&id)
    .fetch_optional(&app.db)
    .await?;
    let (reported, pending, secrets, version, on_tablet) = row.ok_or_else(no_device)?;
    // The names of waiting secrets are shown, never their values.
    let secrets: Vec<String> = match parse(secrets) {
        Some(Value::Object(map)) => map.into_iter().map(|(key, _)| key).collect(),
        _ => Vec::new(),
    };
    Ok(Json(json!({
        "config": parse(reported),
        "pending": parse(pending),
        "pending_secrets": secrets,
        "config_version": version,
        "config_version_on_tablet": on_tablet,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    #[serde(default)]
    config: Map<String, Value>,
    #[serde(default)]
    secrets: Map<String, Value>,
    /// Send settings the tablet did not report.
    #[serde(default)]
    force: bool,
}

type PendingRow = (Option<String>, Option<String>, Option<String>);

async fn change_config(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(body): Json<Change>,
) -> Result<Json<Value>> {
    if body.config.is_empty() && body.secrets.is_empty() {
        return Err(Error::invalid("nothing to change"));
    }
    settings::check_secrets(&body.secrets).map_err(Error::invalid)?;
    let mut tx = write(&app.db).await?;
    let row: Option<PendingRow> = sqlx::query_as(
        "SELECT reported_config, pending_config, pending_secrets FROM devices
         WHERE id = ? AND removed = 0",
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;
    let (reported, config, secrets) = row.ok_or_else(no_device)?;
    let reported = parse(reported).filter(|_| !body.force);
    settings::check(&body.config, reported.as_ref()).map_err(Error::invalid)?;
    let version: i64 = sqlx::query_scalar(
        "UPDATE devices SET pending_config = ?, pending_secrets = ?,
                config_version = config_version + 1
         WHERE id = ? RETURNING config_version",
    )
    .bind(joined(config, body.config))
    .bind(joined(secrets, body.secrets))
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({ "config_version": version, "config_pending": true }),
    ))
}

/// The waiting changes with a new one joined in.
fn joined(waiting: Option<String>, change: Map<String, Value>) -> Option<String> {
    let mut all = match parse(waiting) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    settings::merge(&mut all, change);
    (!all.is_empty()).then(|| Value::Object(all).to_string())
}

#[derive(FromRow)]
struct CommandRow {
    id: String,
    device_id: String,
    r#type: String,
    params: String,
    state: String,
    result: Option<String>,
    error: Option<String>,
    created_at: i64,
    expires_at: i64,
    sent_at: Option<i64>,
    finished_at: Option<i64>,
}

impl CommandRow {
    fn show(self) -> Value {
        let mut params = parse(Some(self.params)).unwrap_or_default();
        if let Some(password) = params.get_mut("password") {
            *password = "(hidden)".into();
        }
        json!({
            "id": self.id,
            "device_id": self.device_id,
            "type": self.r#type,
            "params": params,
            "state": self.state,
            "result": parse(self.result),
            "error": self.error,
            "created_at": text_time(self.created_at),
            "expires_at": text_time(self.expires_at),
            "sent_at": self.sent_at.map(text_time),
            "finished_at": self.finished_at.map(text_time),
        })
    }
}

/// Marks the commands nobody fetched in time.
async fn expire(db: &SqlitePool) -> Result<()> {
    sqlx::query(
        "UPDATE commands SET state = 'expired', params = json_remove(params, '$.password')
         WHERE state = 'pending' AND expires_at <= ?",
    )
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

async fn list_commands(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    device_row(&app.db, &id).await?;
    expire(&app.db).await?;
    let rows: Vec<CommandRow> =
        sqlx::query_as("SELECT * FROM commands WHERE device_id = ? ORDER BY id DESC LIMIT 50")
            .bind(&id)
            .fetch_all(&app.db)
            .await?;
    let commands: Vec<Value> = rows.into_iter().map(CommandRow::show).collect();
    Ok(Json(json!({ "commands": commands })))
}

async fn command(db: &SqlitePool, id: &str) -> Result<Json<Value>> {
    let row: Option<CommandRow> = sqlx::query_as("SELECT * FROM commands WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(|r| Json(r.show()))
        .ok_or_else(|| Error::not_found("no such command"))
}

async fn show_command(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    expire(&app.db).await?;
    command(&app.db, &id).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    r#type: String,
    #[serde(default)]
    params: Map<String, Value>,
    ttl_seconds: Option<i64>,
}

async fn send_command(
    State(app): State<App>,
    Path(device): Path<String>,
    Json(body): Json<Send>,
) -> Result<Json<Value>> {
    device_row(&app.db, &device).await?;
    catalog::check(&body.r#type, &body.params).map_err(Error::invalid)?;
    let ttl = body.ttl_seconds.unwrap_or(COMMAND_TTL);
    if !(1..=7 * 24 * 3600).contains(&ttl) {
        return Err(Error::invalid("ttl_seconds must be between 1 and 604800"));
    }
    let (id, now) = (new_id(), now());
    prune(&app.db, now).await?;
    sqlx::query(
        "INSERT INTO commands (id, device_id, type, params, state, created_at, expires_at)
         VALUES (?, ?, ?, ?, 'pending', ?, ?)",
    )
    .bind(&id)
    .bind(&device)
    .bind(&body.r#type)
    .bind(Value::Object(body.params).to_string())
    .bind(now)
    .bind(now + ttl * 1000)
    .execute(&app.db)
    .await?;
    tracing::info!(device, command = id, kind = body.r#type, "command queued");
    command(&app.db, &id).await
}

#[derive(Deserialize)]
struct ShotQuery {
    /// Only a screenshot received at or after this command was sent.
    after_command: Option<String>,
}

async fn show_screenshot(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(query): Query<ShotQuery>,
) -> Result<Response> {
    device_row(&app.db, &id).await?;
    let row: Option<(Vec<u8>, i64)> = sqlx::query_as(
        "SELECT image, received_at FROM screenshots WHERE device_id = ?1
         AND received_at >= coalesce((SELECT sent_at FROM commands WHERE id = ?2), 0)",
    )
    .bind(id)
    .bind(query.after_command)
    .fetch_optional(&app.db)
    .await?;
    let (image, at) = row.ok_or_else(|| Error::not_found("no screenshot"))?;
    let headers = [
        (header::CONTENT_TYPE, "image/png".to_owned()),
        (header::CACHE_CONTROL, "no-store".to_owned()),
        (
            header::HeaderName::from_static("x-received-at"),
            text_time(at),
        ),
    ];
    Ok((headers, image).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewToken {
    name: Option<String>,
    #[serde(default)]
    config: Map<String, Value>,
    #[serde(default)]
    secrets: Map<String, Value>,
}

/// Makes a token that enrolls one tablet, once, within a day.
async fn create_token(State(app): State<App>, Json(body): Json<NewToken>) -> Result<Json<Value>> {
    let name = body.name.as_deref().map(checked_name).transpose()?;
    settings::check(&body.config, None).map_err(Error::invalid)?;
    settings::check_secrets(&body.secrets).map_err(Error::invalid)?;
    // Short enough to type on a tablet, without letters that look alike. 60
    // random bits are far beyond guessing within a day.
    let token: String = random::<12>()
        .iter()
        .map(|b| char::from(b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789"[usize::from(b % 32)]))
        .collect();
    let (id, now) = (new_id(), now());
    let expires = now + TOKEN_HOURS * 3600 * 1000;
    prune(&app.db, now).await?;
    sqlx::query(
        "INSERT INTO tokens (id, hash, name, config, secrets, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&sha256(token.as_bytes())[..])
    .bind(name)
    .bind(joined(None, body.config))
    .bind(joined(None, body.secrets))
    .bind(now)
    .bind(expires)
    .execute(&app.db)
    .await?;
    Ok(Json(json!({
        "id": id,
        "token": token,
        "name": name,
        "expires_at": text_time(expires),
    })))
}

type OpenToken = (String, Option<String>, i64, i64);

async fn list_tokens(State(app): State<App>) -> Result<Json<Value>> {
    let rows: Vec<OpenToken> = sqlx::query_as(
        "SELECT id, name, created_at, expires_at FROM tokens WHERE expires_at > ? ORDER BY id",
    )
    .bind(now())
    .fetch_all(&app.db)
    .await?;
    let tokens: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, created, expires)| {
            json!({
                "id": id,
                "name": name,
                "created_at": text_time(created),
                "expires_at": text_time(expires),
            })
        })
        .collect();
    Ok(Json(json!({ "tokens": tokens })))
}

async fn revoke_token(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let done = sqlx::query("DELETE FROM tokens WHERE id = ?")
        .bind(&id)
        .execute(&app.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such token"));
    }
    Ok(Json(json!({ "id": id, "revoked": true })))
}
