use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::get,
};
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;

use crate::{AppState, auth::Claims};

#[derive(Serialize)]
struct BranchResponse {
    id: Uuid,
    code: String,
    name: String,
}

#[derive(Serialize)]
struct CategoryResponse {
    id: Uuid,
    code: String,
    name: String,
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/branches", get(list_branches))
        .route("/api/v1/asset-categories", get(list_categories))
}

async fn list_branches(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
) -> Result<Json<Vec<BranchResponse>>, StatusCode> {
    let rows = if claims.role == "admin" {
        sqlx::query("SELECT id, code, name FROM branches WHERE is_active = TRUE ORDER BY code, id")
            .fetch_all(&state.db).await
    } else {
        let user_id = Uuid::parse_str(&claims.sub).map_err(|_| StatusCode::UNAUTHORIZED)?;
        let branch_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT branch_id FROM user_branch_access WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_all(&state.db)
        .await
        .map_err(|error| {
            tracing::error!(%error, "branch access lookup failed");
            StatusCode::SERVICE_UNAVAILABLE
        })?;
        sqlx::query("SELECT id, code, name FROM branches WHERE is_active = TRUE AND id = ANY($1) ORDER BY code, id")
            .bind(&branch_ids)
            .fetch_all(&state.db).await
    }.map_err(|error| {
        tracing::error!(%error, "branch list query failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;

    let branches = rows.into_iter().map(|row| BranchResponse {
        id: row.get("id"),
        code: row.get("code"),
        name: row.get("name"),
    }).collect();
    Ok(Json(branches))
}

async fn list_categories(
    State(state): State<AppState>,
) -> Result<Json<Vec<CategoryResponse>>, StatusCode> {
    let rows = sqlx::query("SELECT id, code, name FROM asset_categories WHERE is_active = TRUE ORDER BY code, id")
        .fetch_all(&state.db)
        .await
        .map_err(|error| {
            tracing::error!(%error, "asset category list query failed");
            StatusCode::SERVICE_UNAVAILABLE
        })?;
    let categories = rows.into_iter().map(|row| CategoryResponse {
        id: row.get("id"),
        code: row.get("code"),
        name: row.get("name"),
    }).collect();
    Ok(Json(categories))
}
