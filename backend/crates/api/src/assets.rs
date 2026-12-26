use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::NaiveDate;
use efam_application::asset_registry::{RegisterAssetError, RegisterAssetUseCase};
use efam_domain::{Asset, RegisterAsset};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AppState, auth::Claims};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/assets", post(register_asset).get(list_assets))
        .route("/api/v1/assets/{id}", get(get_asset))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterAssetRequest {
    asset_code: String,
    name: String,
    category_id: Uuid,
    branch_id: Uuid,
    acquisition_date: NaiveDate,
    available_for_use_date: NaiveDate,
    original_cost: Decimal,
    transaction_currency: String,
    residual_value: Decimal,
    useful_life_months: u32,
}

impl From<RegisterAssetRequest> for RegisterAsset {
    fn from(input: RegisterAssetRequest) -> Self {
        Self {
            asset_code: input.asset_code,
            name: input.name,
            category_id: input.category_id,
            branch_id: input.branch_id,
            acquisition_date: input.acquisition_date,
            available_for_use_date: input.available_for_use_date,
            original_cost: input.original_cost,
            transaction_currency: input.transaction_currency,
            residual_value: input.residual_value,
            useful_life_months: input.useful_life_months,
        }
    }
}

#[derive(Serialize)]
struct ApiError {
    code: &'static str,
    message: &'static str,
}

fn error(
    status: StatusCode,
    code: &'static str,
    message: &'static str,
) -> (StatusCode, Json<ApiError>) {
    (status, Json(ApiError { code, message }))
}

fn can_register_assets(role: &str) -> bool {
    matches!(role, "admin" | "asset_manager")
}

/// None means global administrator access; Some(empty) means no branch access.
async fn allowed_branches(
    state: &AppState,
    claims: &Claims,
) -> Result<Option<Vec<Uuid>>, (StatusCode, Json<ApiError>)> {
    if claims.role == "admin" {
        return Ok(None);
    }
    let user_id = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(\n            StatusCode::UNAUTHORIZED,\n            "invalid_identity",\n            "Invalid user identity",\n        )
    })?;
    let rows = sqlx::query_scalar::<_, Uuid>(
        "SELECT branch_id FROM user_branch_access WHERE user_id = $1 ORDER BY branch_id",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|details| {
        tracing::error!(%details, "branch grants lookup failed");
        error(\n            StatusCode::INTERNAL_SERVER_ERROR,\n            "authorization_unavailable",\n            "Authorization is temporarily unavailable",\n        )
    })?;
    Ok(Some(rows))
}

async fn register_asset(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<RegisterAssetRequest>,
) -> Result<(StatusCode, Json<Asset>), (StatusCode, Json<ApiError>)> {
    if !can_register_assets(&claims.role) {
        return Err(error(\n            StatusCode::FORBIDDEN,\n            "insufficient_permissions",\n            "Your role is not allowed to register assets",\n        ));
    }

    if let Some(branches) = allowed_branches(&state, &claims).await? {
        if !branches.contains(&input.branch_id) {
            return Err(error(\n                StatusCode::FORBIDDEN,\n                "branch_access_denied",\n                "You are not assigned to the requested branch",\n            ));
        }
    }

    let use_case = RegisterAssetUseCase::new(state.assets.clone());
    match use_case.execute(input.into()).await {
        Ok(asset) => Ok((StatusCode::CREATED, Json(asset))),
        Err(RegisterAssetError::Validation(_)) => Err(error(\n            StatusCode::BAD_REQUEST,\n            "validation_error",\n            "Asset data violates domain rules",\n        )),
        Err(RegisterAssetError::DuplicateCode) => Err(error(\n            StatusCode::CONFLICT,\n            "duplicate_asset_code",\n            "An asset with this code already exists",\n        )),
        Err(RegisterAssetError::NotFound) => Err(error(\n            StatusCode::NOT_FOUND,\n            "not_found",\n            "The requested resource was not found",\n        )),
        Err(RegisterAssetError::Persistence(details)) => {
            tracing::error!(%details, "asset registration persistence failure");
            Err(error(\n                StatusCode::INTERNAL_SERVER_ERROR,\n                "persistence_error",\n                "The asset could not be saved",\n            ))
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "AssetListQueryInput")]
struct AssetListQuery {
    limit: i64,
    offset: i64,
}

#[derive(Debug, Deserialize)]
struct AssetListQueryInput {
    limit: Option<i64>,
    offset: Option<i64>,
}

impl TryFrom<AssetListQueryInput> for AssetListQuery {
    type Error = &'static str;

    fn try_from(input: AssetListQueryInput) -> Result<Self, Self::Error> {
        let limit = input.limit.unwrap_or(25);
        let offset = input.offset.unwrap_or(0);
        if !(1..=100).contains(&limit) {
            return Err("limit must be between 1 and 100");
        }
        if offset < 0 {
            return Err("offset must be zero or greater");
        }
        Ok(Self { limit, offset })
    }
}

#[derive(Serialize)]
struct AssetPage {
    items: Vec<Asset>,
    limit: i64,
    offset: i64,
}

async fn list_assets(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Query(query): Query<AssetListQuery>,
) -> Result<Json<AssetPage>, (StatusCode, Json<ApiError>)> {
    let branches = allowed_branches(&state, &claims).await?;
    let items = state.assets.list_scoped(query.limit, query.offset, branches.as_deref())
        .await.map_err(|details| {
            tracing::error!(?details, "asset list query failed");
            error(\n                StatusCode::INTERNAL_SERVER_ERROR,\n                "persistence_error",\n                "Assets could not be loaded",\n            )
        })?;
    Ok(Json(AssetPage {\n        items,\n        limit: query.limit,\n        offset: query.offset,\n    }))
}

async fn get_asset(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
) -> Result<Json<Asset>, (StatusCode, Json<ApiError>)> {
    let branches = allowed_branches(&state, &claims).await?;
    match state\n        .assets\n        .find_by_id_scoped(id, branches.as_deref())\n        .await\n    {
        Ok(Some(asset)) => Ok(Json(asset)),
        Ok(None) => Err(error(\n            StatusCode::NOT_FOUND,\n            "asset_not_found",\n            "The requested asset was not found",\n        )),
        Err(details) => {
            tracing::error!(?details, "asset lookup failed");
            Err(error(\n                StatusCode::INTERNAL_SERVER_ERROR,\n                "persistence_error",\n                "Asset could not be loaded",\n            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::can_register_assets;

    #[test]
    fn only_admin_and_asset_manager_can_register_assets() {
        assert!(can_register_assets("admin"));
        assert!(can_register_assets("asset_manager"));
        assert!(!can_register_assets("accountant"));
        assert!(!can_register_assets("auditor"));
        assert!(!can_register_assets("viewer"));
        assert!(!can_register_assets("unknown"));
    }
}
