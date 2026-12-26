use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::{AppState, auth::Claims};

pub(crate) fn router() -> Router<AppState> {
    Router::new().route(
        "/api/v1/admin/asset-categories/{id}/accounts",
        get(get_mapping).put(set_mapping),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MappingRequest {
    asset_account_id: Uuid,
    accumulated_depreciation_account_id: Uuid,
    depreciation_expense_account_id: Uuid,
    disposal_gain_account_id: Uuid,
    disposal_loss_account_id: Uuid,
}

#[derive(Debug, Serialize)]
struct MappingResponse {
    category_id: Uuid,
    asset_account_id: Option<Uuid>,
    accumulated_depreciation_account_id: Option<Uuid>,
    depreciation_expense_account_id: Option<Uuid>,
    disposal_gain_account_id: Option<Uuid>,
    disposal_loss_account_id: Option<Uuid>,
}

async fn get_mapping(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<MappingResponse>, StatusCode> {
    let row = sqlx::query(
        "SELECT id, asset_account_id, accumulated_depreciation_account_id,
                depreciation_expense_account_id, disposal_gain_account_id,
                disposal_loss_account_id
         FROM asset_categories WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "asset category account mapping lookup failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    Ok(Json(MappingResponse {
        category_id: row.get("id"),
        asset_account_id: row.get("asset_account_id"),
        accumulated_depreciation_account_id: row.get("accumulated_depreciation_account_id"),
        depreciation_expense_account_id: row.get("depreciation_expense_account_id"),
        disposal_gain_account_id: row.get("disposal_gain_account_id"),
        disposal_loss_account_id: row.get("disposal_loss_account_id"),
    }))
}

async fn set_mapping(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
    Json(input): Json<MappingRequest>,
) -> Result<Json<MappingResponse>, StatusCode> {
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| StatusCode::UNAUTHORIZED)?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "asset category mapping transaction start failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;

    let row = sqlx::query(
        "UPDATE asset_categories
         SET asset_account_id = $2,
             accumulated_depreciation_account_id = $3,
             depreciation_expense_account_id = $4,
             disposal_gain_account_id = $5,
             disposal_loss_account_id = $6
         WHERE id = $1
         RETURNING id, asset_account_id, accumulated_depreciation_account_id,
                   depreciation_expense_account_id, disposal_gain_account_id,
                   disposal_loss_account_id",
    )
    .bind(id)
    .bind(input.asset_account_id)
    .bind(input.accumulated_depreciation_account_id)
    .bind(input.depreciation_expense_account_id)
    .bind(input.disposal_gain_account_id)
    .bind(input.disposal_loss_account_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::warn!(%e, category_id = %id, "asset category account mapping rejected");
        StatusCode::BAD_REQUEST
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'category.gl_mapping.updated','asset_category',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(id)
    .bind(serde_json::json!({
        "asset_account_id": input.asset_account_id,
        "accumulated_depreciation_account_id": input.accumulated_depreciation_account_id,
        "depreciation_expense_account_id": input.depreciation_expense_account_id,
        "disposal_gain_account_id": input.disposal_gain_account_id,
        "disposal_loss_account_id": input.disposal_loss_account_id
    }))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "asset category mapping audit insert failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "asset category mapping transaction commit failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;

    Ok(Json(MappingResponse {
        category_id: row.get("id"),
        asset_account_id: row.get("asset_account_id"),
        accumulated_depreciation_account_id: row.get("accumulated_depreciation_account_id"),
        depreciation_expense_account_id: row.get("depreciation_expense_account_id"),
        disposal_gain_account_id: row.get("disposal_gain_account_id"),
        disposal_loss_account_id: row.get("disposal_loss_account_id"),
    }))
}
