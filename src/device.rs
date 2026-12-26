//! The paths the FreeKiosk app calls. Their shape is the app's, not ours:
//! see docs/tablet-protocol.md.
//!
//! The app deletes its settings when the server keeps answering 401 or 403,
//! and someone must then walk to the tablet. A lost database would do that to
//! every tablet, so nothing here ever answers with either status. A tablet
//! that must go is told so with `force_unenroll`.

use axum::extract::{DefaultBodyLimit, FromRequestParts, Multipart, Path, State};
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::db::{json as parse, new_id, now, text_time, write};
use crate::error::{Error, Result};
use crate::{App, random, sha256};

const MAX_SCREENSHOT: usize = 10 * 1024 * 1024;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/devices/enroll/", post(enroll))
        .route("/api/v1/devices/{id}/heartbeat/", post(heartbeat))
        .route("/api/v1/devices/{id}/commands/", get(commands))
        .route("/api/v1/devices/{id}/updates/", get(updates))
        .route(
            "/api/v1/devices/{id}/screenshot/",
            post(screenshot).layer(DefaultBodyLimit::max(MAX_SCREENSHOT + 64 * 1024)),
        )
        .route("/api/v1/devices/{id}/unenroll/", post(unenroll))
        .route("/api/v1/commands/{id}/result/", post(result))
}

/// The tablet that sent the request, known by its key.
struct Device {
    id: String,
    removed: bool,
}

impl FromRequestParts<App> for Device {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let key = bearer(parts)
            .ok_or_else(|| Error::new(StatusCode::BAD_REQUEST, "no_key", "no device key"))?;
        let row: Option<(String, bool)> =
            sqlx::query_as("SELECT id, removed FROM devices WHERE key_hash = ?")
                .bind(&sha256(key.as_bytes())[..])
                .fetch_optional(&app.db)
                .await?;
        let unknown = || Error::not_found("unknown device");
        let (id, removed) = row.ok_or_else(unknown)?;
        // The device paths also name the tablet. A key opens only its own.
        let path = parts.uri.path();
        if path.starts_with("/api/v1/devices/") && path.split('/').nth(4) != Some(&id) {
            return Err(unknown());
        }
        Ok(Self { id, removed })
    }
}

impl Device {
    /// Refuses a tablet that was removed. Only its heartbeat is answered.
    fn active(self) -> Result<String> {
        if self.removed {
            return Err(Error::not_found("this device was removed"));
        }
        Ok(self.id)
    }
}

pub(crate) fn bearer(parts: &Parts) -> Option<&str> {
    let value = parts.headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

#[derive(Deserialize)]
struct Enroll {
    token: String,
    #[serde(default)]
    device_info: Map<String, Value>,
}

type TokenRow = (Option<String>, Option<String>, Option<String>);

async fn enroll(State(app): State<App>, Json(body): Json<Enroll>) -> Result<Json<Value>> {
    let now = now();
    let mut tx = write(&app.db).await?;
    // Deleting the token is what makes it work once only.
    let token: Option<TokenRow> = sqlx::query_as(
        "DELETE FROM tokens WHERE hash = ? AND expires_at > ? RETURNING name, config, secrets",
    )
    .bind(&sha256(body.token.trim().as_bytes())[..])
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((name, config, secrets)) = token else {
        return Err(Error::new(
            StatusCode::BAD_REQUEST,
            "bad_token",
            "This enrollment token is not valid. It may be used or expired.",
        ));
    };

    let id = new_id();
    let key: String = random::<32>().iter().map(|b| format!("{b:02x}")).collect();
    let key = format!("okd_{key}");
    let model = body.device_info.get("model").and_then(Value::as_str);
    let name = name
        .or_else(|| model.filter(|m| !m.is_empty()).map(str::to_owned))
        .unwrap_or_else(|| "tablet".into());
    let version = i64::from(config.is_some() || secrets.is_some());
    sqlx::query(
        "INSERT INTO devices (id, key_hash, name, info, enrolled_at, config_version,
                              pending_config, pending_secrets)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&sha256(key.as_bytes())[..])
    .bind(name)
    .bind(Value::Object(body.device_info).to_string())
    .bind(now)
    .bind(version)
    .bind(config)
    .bind(secrets)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(device = id, "enrolled");
    Ok(Json(json!({
        "device_id": id,
        "api_key": key,
        "organization_name": "OpenSeat Kiosk",
    })))
}

type SyncRow = (i64, Option<String>, Option<String>);

async fn heartbeat(
    State(app): State<App>,
    device: Device,
    Json(mut body): Json<Map<String, Value>>,
) -> Result<Json<Value>> {
    let now = now();
    let mut answer = json!({
        "status": "ok",
        "pending_commands": 0,
        "server_time": text_time(now),
        "sync_action": "none",
        "config": null,
        "sensitive_config": null,
        "config_version": 0,
        "force_unenroll": false,
    });
    if device.removed {
        answer["force_unenroll"] = true.into();
        return Ok(Json(answer));
    }

    let reported = body.remove("config").filter(Value::is_object);
    let has = body
        .remove("config_version")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    // The tablet also sends its own passwords. They are not wanted here.
    body.remove("sensitive_config");

    let mut tx = write(&app.db).await?;
    // A tablet that reports our version has applied every change up to it, so
    // what was waiting is deleted, the PIN included. A version above ours
    // means that an older copy of the database was put back.
    let row: Option<SyncRow> = sqlx::query_as(
        "UPDATE devices SET
            last_seen_at = ?1, status = ?2, reported_config = coalesce(?3, reported_config),
            reported_version = ?4,
            pending_config = iif(?4 >= config_version, NULL, pending_config),
            pending_secrets = iif(?4 >= config_version, NULL, pending_secrets),
            config_version = max(config_version, ?4)
         WHERE id = ?5
         RETURNING config_version, pending_config, pending_secrets",
    )
    .bind(now)
    .bind(Value::Object(body).to_string())
    .bind(reported.map(|c| c.to_string()))
    .bind(has)
    .bind(&device.id)
    .fetch_optional(&mut *tx)
    .await?;
    let (version, config, secrets) = row.ok_or_else(|| Error::not_found("unknown device"))?;
    let waiting: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM commands WHERE device_id = ? AND state = 'pending' AND expires_at > ?",
    )
    .bind(&device.id)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    answer["pending_commands"] = waiting.into();
    answer["config_version"] = version.into();
    if config.is_some() || secrets.is_some() {
        answer["sync_action"] = "apply".into();
        // The app reads the secrets only when there is a settings object.
        answer["config"] = parse(config).unwrap_or_else(|| json!({}));
        answer["sensitive_config"] = parse(secrets).unwrap_or(Value::Null);
    }
    Ok(Json(answer))
}

type CommandRow = (String, String, String, i64, i64);

/// Hands over the waiting commands. Each is handed over once: if the answer
/// is lost, a command is not run rather than run twice.
async fn commands(State(app): State<App>, device: Device) -> Result<Json<Value>> {
    let id = device.active()?;
    let now = now();
    let mut tx = write(&app.db).await?;
    let mut rows: Vec<CommandRow> = sqlx::query_as(
        "SELECT id, type, params, created_at, expires_at FROM commands
         WHERE device_id = ? AND state = 'pending' AND expires_at > ?",
    )
    .bind(&id)
    .bind(now)
    .fetch_all(&mut *tx)
    .await?;
    // A Wi-Fi password is not needed here once the tablet has it.
    sqlx::query(
        "UPDATE commands SET state = 'sent', sent_at = ?2, params = json_remove(params, '$.password')
         WHERE device_id = ?1 AND state = 'pending' AND expires_at > ?2",
    )
    .bind(&id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    rows.sort();
    let commands: Vec<Value> = rows
        .into_iter()
        .map(|(id, kind, params, created, expires)| {
            json!({
                "id": id,
                "type": kind,
                "params": parse(Some(params)).unwrap_or_else(|| json!({})),
                "created_at": text_time(created),
                "expires_at": text_time(expires),
            })
        })
        .collect();
    Ok(Json(json!({ "commands": commands })))
}

/// App installs are not offered yet. The app reads a bare list.
async fn updates(device: Device) -> Result<Json<Value>> {
    device.active()?;
    Ok(Json(json!([])))
}

#[derive(Deserialize)]
struct Outcome {
    status: String,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    error_message: Option<String>,
}

/// Takes a command's outcome. The app may send it late or more than once; the
/// first one stands.
async fn result(
    State(app): State<App>,
    device: Device,
    Path(command): Path<String>,
    Json(body): Json<Outcome>,
) -> Result<Json<Value>> {
    let id = device.active()?;
    let ok = body.status == "success";
    let known = sqlx::query(
        "UPDATE commands SET
            state = iif(finished_at IS NULL, ?3, state),
            result = iif(finished_at IS NULL, ?4, result),
            error = iif(finished_at IS NULL, ?5, error),
            finished_at = coalesce(finished_at, ?6)
         WHERE id = ?1 AND device_id = ?2",
    )
    .bind(command)
    .bind(id)
    .bind(if ok { "success" } else { "error" })
    .bind((!body.result.is_null()).then(|| body.result.to_string()))
    .bind((!ok).then(|| body.error_message.unwrap_or_default()))
    .bind(now())
    .execute(&app.db)
    .await?;
    if known.rows_affected() == 0 {
        return Err(Error::not_found("unknown command"));
    }
    Ok(Json(json!({ "status": "ok" })))
}

/// Keeps the tablet's latest screenshot.
async fn screenshot(
    State(app): State<App>,
    device: Device,
    mut form: Multipart,
) -> Result<Json<Value>> {
    let id = device.active()?;
    let bad = |e: axum::extract::multipart::MultipartError| {
        Error::new(e.status(), "bad_upload", e.body_text())
    };
    while let Some(field) = form.next_field().await.map_err(bad)? {
        if field.name() != Some("image") {
            continue;
        }
        let image = field.bytes().await.map_err(bad)?;
        if !image.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(Error::invalid("the image is not a PNG"));
        }
        sqlx::query(
            "INSERT OR REPLACE INTO screenshots (device_id, image, received_at) VALUES (?, ?, ?)",
        )
        .bind(id)
        .bind(&image[..])
        .bind(now())
        .execute(&app.db)
        .await?;
        return Ok(Json(json!({ "status": "ok" })));
    }
    Err(Error::invalid("no image"))
}

/// The tablet leaves of its own accord.
async fn unenroll(State(app): State<App>, device: Device) -> Result<Json<Value>> {
    sqlx::query("DELETE FROM devices WHERE id = ?")
        .bind(&device.id)
        .execute(&app.db)
        .await?;
    tracing::info!(device = device.id, "left");
    Ok(Json(json!({ "status": "ok" })))
}
