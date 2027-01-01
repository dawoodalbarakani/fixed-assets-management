use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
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

#[derive(Serialize)]
struct AdminMasterDataResponse {
    id: Uuid,
    code: String,
    name: String,
    is_active: bool,
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/branches", get(list_branches))
        .route("/api/v1/asset-categories", get(list_categories))
}

pub(crate) fn admin_router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/admin/branches",
            get(list_admin_branches).post(create_branch),
        )
        .route(
            "/api/v1/admin/branches/{id}",
            axum::routing::patch(set_branch_active),
        )
        .route(
            "/api/v1/admin/asset-categories",
            get(list_admin_categories).post(create_category),
        )
        .route(
            "/api/v1/admin/asset-categories/{id}",
            axum::routing::patch(set_category_active),
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MasterDataRequest {
    code: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActiveRequest {
    is_active: bool,
}

#[derive(Serialize)]
struct CreatedMasterData {
    id: Uuid,
    code: String,
    name: String,
    is_active: bool,
}

fn validate_master_data(input: MasterDataRequest) -> Result<(String, String), StatusCode> {
    let code = input.code.trim().to_ascii_uppercase();
    let name = input.name.trim().to_owned();
    if code.is_empty()
        || code.len() > 40
        || !code
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || b"_-".contains(&c))
        || name.is_empty()
        || name.len() > 160
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok((code, name))
}

async fn create_branch(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<MasterDataRequest>,
) -> Result<(StatusCode, Json<CreatedMasterData>), StatusCode> {
    create_master_data(&state, &claims, input, true).await
}

async fn create_category(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<MasterDataRequest>,
) -> Result<(StatusCode, Json<CreatedMasterData>), StatusCode> {
    create_master_data(&state, &claims, input, false).await
}

async fn create_master_data(
    state: &AppState,
    claims: &Claims,
    input: MasterDataRequest,
    branch: bool,
) -> Result<(StatusCode, Json<CreatedMasterData>), StatusCode> {
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| StatusCode::UNAUTHORIZED)?;
    let (code, name) = validate_master_data(input)?;
    let id = Uuid::new_v4();
    let table = if branch {
        "branches"
    } else {
        "asset_categories"
    };
    let target_type = if branch { "branch" } else { "asset_category" };
    let action = if branch {
        "branch.created"
    } else {
        "category.created"
    };
    let query = format!("INSERT INTO {table} (id, code, name, is_active) VALUES ($1,$2,$3,TRUE)");
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "master data creation transaction failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    sqlx::query(&query)
        .bind(id)
        .bind(&code)
        .bind(&name)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("23505") {
                StatusCode::CONFLICT
            } else {
                tracing::error!(%e, "master data insert failed");
                StatusCode::SERVICE_UNAVAILABLE
            }
        })?;
    sqlx::query("INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(Uuid::new_v4()).bind(actor).bind(action).bind(target_type).bind(id).bind(json!({"code": code, "name": name}))
        .execute(&mut *tx).await.map_err(|e| { tracing::error!(%e, "master data audit insert failed"); StatusCode::SERVICE_UNAVAILABLE })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "master data commit failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedMasterData {
            id,
            code,
            name,
            is_active: true,
        }),
    ))
}

async fn set_branch_active(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(input): Json<ActiveRequest>,
) -> Result<StatusCode, StatusCode> {
    set_master_data_active(&state, &claims, id, input.is_active, true).await
}

async fn set_category_active(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(input): Json<ActiveRequest>,
) -> Result<StatusCode, StatusCode> {
    set_master_data_active(&state, &claims, id, input.is_active, false).await
}

async fn set_master_data_active(
    state: &AppState,
    claims: &Claims,
    id: Uuid,
    is_active: bool,
    branch: bool,
) -> Result<StatusCode, StatusCode> {
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| StatusCode::UNAUTHORIZED)?;
    let table = if branch {
        "branches"
    } else {
        "asset_categories"
    };
    let target_type = if branch { "branch" } else { "asset_category" };
    let action = if branch {
        "branch.updated"
    } else {
        "category.updated"
    };
    let query = format!("UPDATE {table} SET is_active = $2 WHERE id = $1");
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "master data update transaction failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    let result = sqlx::query(&query)
        .bind(id)
        .bind(is_active)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "master data update failed");
            StatusCode::SERVICE_UNAVAILABLE
        })?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    sqlx::query("INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(Uuid::new_v4()).bind(actor).bind(action).bind(target_type).bind(id).bind(json!({"is_active": is_active}))
        .execute(&mut *tx).await.map_err(|e| { tracing::error!(%e, "master data audit insert failed"); StatusCode::SERVICE_UNAVAILABLE })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "master data update commit failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_admin_branches(
    State(state): State<AppState>,
) -> Result<Json<Vec<AdminMasterDataResponse>>, StatusCode> {
    list_admin_master_data(&state, true).await
}

async fn list_admin_categories(
    State(state): State<AppState>,
) -> Result<Json<Vec<AdminMasterDataResponse>>, StatusCode> {
    list_admin_master_data(&state, false).await
}

async fn list_admin_master_data(
    state: &AppState,
    branch: bool,
) -> Result<Json<Vec<AdminMasterDataResponse>>, StatusCode> {
    let table = if branch {
        "branches"
    } else {
        "asset_categories"
    };
    let query = format!("SELECT id, code, name, is_active FROM {table} ORDER BY code, id");
    let rows = sqlx::query(&query)
        .fetch_all(&state.db)
        .await
        .map_err(|error| {
            tracing::error!(%error, "admin master data list query failed");
            StatusCode::SERVICE_UNAVAILABLE
        })?;
    Ok(Json(
        rows.into_iter()
            .map(|row| AdminMasterDataResponse {
                id: row.get("id"),
                code: row.get("code"),
                name: row.get("name"),
                is_active: row.get("is_active"),
            })
            .collect(),
    ))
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

    let branches = rows
        .into_iter()
        .map(|row| BranchResponse {
            id: row.get("id"),
            code: row.get("code"),
            name: row.get("name"),
        })
        .collect();
    Ok(Json(branches))
}

async fn list_categories(
    State(state): State<AppState>,
) -> Result<Json<Vec<CategoryResponse>>, StatusCode> {
    let rows = sqlx::query(
        "SELECT id, code, name FROM asset_categories WHERE is_active = TRUE ORDER BY code, id",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|error| {
        tracing::error!(%error, "asset category list query failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    let categories = rows
        .into_iter()
        .map(|row| CategoryResponse {
            id: row.get("id"),
            code: row.get("code"),
            name: row.get("name"),
        })
        .collect();
    Ok(Json(categories))
}

#[cfg(test)]
mod tests {
    use super::{MasterDataRequest, validate_master_data};

    #[test]
    fn master_data_codes_are_normalized_and_validated() {
        let (code, name) = validate_master_data(MasterDataRequest {
            code: "  branch-01 ".to_owned(),
            name: "  Sana'a Main ".to_owned(),
        })
        .unwrap();
        assert_eq!(code, "BRANCH-01");
        assert_eq!(name, "Sana'a Main");
    }

    #[test]
    fn master_data_rejects_invalid_codes_and_empty_names() {
        assert!(
            validate_master_data(MasterDataRequest {
                code: "branch code".to_owned(),
                name: "Valid".to_owned(),
            })
            .is_err()
        );
        assert!(
            validate_master_data(MasterDataRequest {
                code: "VALID".to_owned(),
                name: "  ".to_owned(),
            })
            .is_err()
        );
    }
}
