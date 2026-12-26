//! OpenSeat Kiosk: a server that manages FreeKiosk tablets.
//!
//! `device` answers the tablets, in the shape the FreeKiosk app expects.
//! `admin` answers people and agents. Both share one SQLite file.

mod admin;
pub mod catalog;
mod db;
mod device;
mod error;
pub mod settings;

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::routing::get;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

pub use db::open;

/// The shortest admin token the server accepts.
pub const MIN_ADMIN_TOKEN: usize = 32;

#[derive(Clone)]
pub(crate) struct App {
    pub db: SqlitePool,
    pub admin_hash: Arc<[u8; 32]>,
}

/// Builds the server's routes.
pub fn router(db: SqlitePool, admin_token: &str) -> Router {
    let app = App {
        db,
        admin_hash: Arc::new(sha256(admin_token.as_bytes())),
    };
    Router::new()
        // The Hub's readiness check asks for this path.
        .route(
            "/",
            get(|| async {
                axum::Json(serde_json::json!({
                    "name": "openseat-kiosk",
                    "version": env!("CARGO_PKG_VERSION"),
                }))
            }),
        )
        .merge(device::routes())
        .nest("/api/admin/v1", admin::routes(app.clone()))
        .fallback(|| async { error::Error::not_found("no such path") })
        .with_state(app)
}

/// Opens the database in `dir` and builds the routes.
pub async fn start(dir: &Path, admin_token: &str) -> Result<Router, sqlx::Error> {
    Ok(router(open(&dir.join("kiosk.db")).await?, admin_token))
}

pub(crate) fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes
}
