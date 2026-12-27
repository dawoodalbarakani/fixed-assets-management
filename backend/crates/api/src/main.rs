mod admin;
mod asset_accounting;
mod asset_disposal;
mod depreciation_register;
mod asset_reports;
mod assets;
mod auth;
mod config;
mod ledger;
mod master_data;
mod password;

use axum::{Json, Router, extract::State, http::StatusCode, middleware, routing::get};
use efam_infrastructure::{
    asset_repository::PgAssetRepository,
    database::{DbPool, connect_postgres},
    migrations::run_postgres_migrations,
};
use serde::Serialize;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) db: DbPool,
    pub(crate) assets: PgAssetRepository,
    pub(crate) jwt_secret: String,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn live() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

async fn ready(State(state): State<AppState>) -> Result<Json<HealthResponse>, StatusCode> {
    sqlx::query("SELECT 1")
        .execute(&state.db)
        .await
        .map_err(|error| {
            tracing::error!(%error, "database readiness check failed");
            StatusCode::SERVICE_UNAVAILABLE
        })?;
    Ok(Json(HealthResponse { status: "ready" }))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = config::AppConfig::from_env()?;
    let db = connect_postgres(&config.database_url, config.database_max_connections).await?;
    run_postgres_migrations(&db).await?;
    auth::bootstrap_admin(&db, &config.bootstrap_username, &config.bootstrap_password).await?;
    tracing::info!("database migrations completed and bootstrap administrator checked");

    let state = AppState {
        assets: PgAssetRepository::new(db.clone()),
        db,
        jwt_secret: config.jwt_secret,
    };
    let protected_assets = assets::router().route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_auth,
    ));
    let protected_master_data = master_data::router().route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_auth,
    ));
    let protected_master_data_admin = master_data::admin_router()
        .route_layer(middleware::from_fn(admin::require_admin))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));
    let protected_admin = admin::router()
        .route_layer(middleware::from_fn(admin::require_admin))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));
    let protected_asset_accounting = asset_accounting::router()
        .route_layer(middleware::from_fn(admin::require_admin))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));
    let protected_asset_disposal = asset_disposal::router().route_layer(
        middleware::from_fn_with_state(state.clone(), auth::require_auth),
    );
    let protected_asset_reports = asset_reports::router().route_layer(
        middleware::from_fn_with_state(state.clone(), auth::require_auth),
    );
    let protected_depreciation_register = depreciation_register::router().route_layer(
        middleware::from_fn_with_state(state.clone(), auth::require_auth),
    );
    let protected_password = password::router().route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_auth,
    ));
    let protected_ledger = ledger::router().route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_auth,
    ));
    let app = Router::new()
        .route("/health/live", get(live))
        .route("/health/ready", get(ready))
        .route("/api/v1/health", get(live))
        .merge(auth::router())
        .merge(protected_admin)
        .merge(protected_asset_accounting)
        .merge(protected_asset_disposal)
        .merge(protected_asset_reports)
        .merge(protected_depreciation_register)
        .merge(protected_ledger)
        .merge(protected_password)
        .merge(protected_master_data)
        .merge(protected_master_data_admin)
        .merge(protected_assets)
        .with_state(state);

    let listener = TcpListener::bind(config.bind_addr).await?;
    tracing::info!(address = %config.bind_addr, "EFAM API listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
    tracing::info!("shutdown signal received");
}
