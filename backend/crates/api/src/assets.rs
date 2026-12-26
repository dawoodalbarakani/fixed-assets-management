use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::NaiveDate;
use efam_application::asset_registry::{AssetRepository, RegisterAssetError, RegisterAssetUseCase};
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

async fn register_asset(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<RegisterAssetRequest>,
) -> Result<(StatusCode, Json<Asset>), (StatusCode, Json<ApiError>)> {
    if !can_register_assets(&claims.role) {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Your role is not allowed to register assets",
        ));
    }

    let use_case = RegisterAssetUseCase::new(state.assets.clone());
    match use_case.execute(input.into()).await {
        Ok(asset) => Ok((StatusCode::CREATED, Json(asset))),
        Err(RegisterAssetError::Validation(_)) => Err(error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Asset data violates domain rules",
        )),
        Err(RegisterAssetError::DuplicateCode) => Err(error(
            StatusCode::CONFLICT,
            "duplicate_asset_code",
            "An asset with this code already exists",
        )),
        Err(RegisterAssetError::NotFound) => Err(error(
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested resource was not found",
        )),
        Err(RegisterAssetError::Persistence(details)) => {
            tracing::error!(%details, "asset registration persistence failure");
            Err(error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "The asset could not be saved",
            ))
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
    Query(query): Query<AssetListQuery>,
) -> Result<Json<AssetPage>, (StatusCode, Json<ApiError>)> {
    let items = state
        .assets
        .list(query.limit, query.offset)
        .await
        .map_err(|e| {
            tracing::error!(error = ?e, "asset list query failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "Assets could not be loaded",
            )
        })?;
    Ok(Json(AssetPage {
        items,
        limit: query.limit,
        offset: query.offset,
    }))
}

async fn get_asset(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Asset>, (StatusCode, Json<ApiError>)> {
    match state.assets.find_by_id(id).await {
        Ok(Some(asset)) => Ok(Json(asset)),
        Ok(None) => Err(error(
            StatusCode::NOT_FOUND,
            "asset_not_found",
            "The requested asset was not found",
        )),
        Err(e) => {
            tracing::error!(error = ?e, "asset lookup failed");
            Err(error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "Asset could not be loaded",
            ))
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
