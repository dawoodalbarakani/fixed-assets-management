use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::NaiveDate;
use efam_application::asset_registry::{RegisterAssetError, RegisterAssetUseCase};
use efam_domain::{
    Asset, AssetLifecycleAction, AssetTransferError, AssetTransitionError, DepreciationError,
    DepreciationPeriod, RegisterAsset,
};
use efam_infrastructure::asset_repository::{AssetLifecycleTransition, AssetTransferCommand};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::{AppState, auth::Claims};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/assets", post(register_asset).get(list_assets))
        .route("/api/v1/assets/{id}", get(get_asset))
        .route(
            "/api/v1/assets/{id}/lifecycle",
            get(get_asset_lifecycle_history).post(transition_asset),
        )
        .route(
            "/api/v1/assets/{id}/transfers",
            get(get_asset_transfer_history),
        )
        .route("/api/v1/assets/{id}/transfer", post(transfer_asset))
        .route(
            "/api/v1/assets/{id}/depreciation-schedule",
            get(get_depreciation_schedule),
        )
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
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let rows = sqlx::query_scalar::<_, Uuid>(
        "SELECT branch_id FROM user_branch_access WHERE user_id = $1 ORDER BY branch_id",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|details| {
        tracing::error!(%details, "branch grants lookup failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "authorization_unavailable",
            "Authorization is temporarily unavailable",
        )
    })?;
    Ok(Some(rows))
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

    if let Some(branches) = allowed_branches(&state, &claims).await?
        && !branches.contains(&input.branch_id)
    {
        return Err(error(
            StatusCode::FORBIDDEN,
            "branch_access_denied",
            "You are not assigned to the requested branch",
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
        Err(RegisterAssetError::Conflict) => Err(error(
            StatusCode::CONFLICT,
            "concurrency_conflict",
            "The asset changed; reload it and retry",
        )),
        Err(RegisterAssetError::InvalidEffectiveDate) => Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_effective_date",
            "The effective date is earlier than the asset's latest recorded event",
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
struct DepreciationScheduleQuery {
    start_date: NaiveDate,
    rounding_scale: Option<u32>,
}

async fn get_depreciation_schedule(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
    Query(query): Query<DepreciationScheduleQuery>,
) -> Result<Json<Vec<DepreciationPeriod>>, (StatusCode, Json<ApiError>)> {
    let branches = allowed_branches(&state, &claims).await?;
    let asset = state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "depreciation schedule asset lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "Depreciation schedule could not be calculated",
            )
        })?
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "asset_not_found",
                "The requested asset was not found",
            )
        })?;
    let schedule = asset
        .straight_line_schedule(query.start_date, query.rounding_scale.unwrap_or(2))
        .map_err(|depreciation_error| match depreciation_error {
            DepreciationError::InvalidStartDate => error(
                StatusCode::BAD_REQUEST,
                "invalid_start_date",
                "Depreciation cannot start before the available-for-use date",
            ),
            DepreciationError::InvalidRoundingScale => error(
                StatusCode::BAD_REQUEST,
                "invalid_rounding_scale",
                "Rounding scale must be between 0 and 4",
            ),
            DepreciationError::InvalidAssetStatus => error(
                StatusCode::CONFLICT,
                "asset_not_depreciable",
                "Only active or under-maintenance assets can be depreciated",
            ),
            DepreciationError::DateOverflow => error(
                StatusCode::BAD_REQUEST,
                "schedule_date_overflow",
                "The requested schedule exceeds supported calendar dates",
            ),
        })?;
    Ok(Json(schedule))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetTransferRequest {
    to_branch_id: Uuid,
    expected_version: i64,
    effective_date: NaiveDate,
    reason: String,
}

async fn transfer_asset(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
    Json(input): Json<AssetTransferRequest>,
) -> Result<Json<Asset>, (StatusCode, Json<ApiError>)> {
    if !can_register_assets(&claims.role) {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Your role is not allowed to transfer assets",
        ));
    }
    let branches = allowed_branches(&state, &claims).await?;
    if let Some(allowed) = branches.as_ref()
        && !allowed.contains(&input.to_branch_id)
    {
        return Err(error(
            StatusCode::FORBIDDEN,
            "branch_access_denied",
            "You are not assigned to the destination branch",
        ));
    }
    let asset = state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "asset transfer lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "Asset could not be loaded",
            )
        })?
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "asset_not_found",
                "The requested asset was not found",
            )
        })?;
    if asset.version != input.expected_version {
        return Err(error(
            StatusCode::CONFLICT,
            "concurrency_conflict",
            "The asset changed; reload it and retry",
        ));
    }
    asset
        .validate_transfer(input.to_branch_id, input.effective_date, &input.reason)
        .map_err(|transfer_error| match transfer_error {
            AssetTransferError::SameBranch => error(
                StatusCode::BAD_REQUEST,
                "same_branch",
                "Destination branch must differ from the current branch",
            ),
            AssetTransferError::TerminalStatus => error(
                StatusCode::CONFLICT,
                "terminal_asset",
                "Disposed or written-off assets cannot be transferred",
            ),
            AssetTransferError::EffectiveDateBeforeAvailable => error(
                StatusCode::BAD_REQUEST,
                "invalid_effective_date",
                "Transfer date cannot precede the available-for-use date",
            ),
            AssetTransferError::ReasonRequired => error(
                StatusCode::BAD_REQUEST,
                "reason_required",
                "A reason is required for every transfer",
            ),
            AssetTransferError::ReasonTooLong => error(
                StatusCode::BAD_REQUEST,
                "reason_too_long",
                "Reason must not exceed 500 characters",
            ),
        })?;
    let actor_user_id = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let updated = state
        .assets
        .transfer_branch_scoped(AssetTransferCommand {
            asset_id: id,
            expected_version: input.expected_version,
            from_branch_id: asset.branch_id,
            to_branch_id: input.to_branch_id,
            effective_date: input.effective_date,
            reason: input.reason,
            actor_user_id,
            allowed_branches: branches,
        })
        .await
        .map_err(|transfer_error| match transfer_error {
            RegisterAssetError::Conflict => error(
                StatusCode::CONFLICT,
                "concurrency_conflict",
                "The asset or destination branch changed; reload and retry",
            ),
            RegisterAssetError::InvalidEffectiveDate => error(
                StatusCode::BAD_REQUEST,
                "invalid_effective_date",
                "Transfer date cannot precede the asset's latest recorded event",
            ),
            _ => {
                tracing::error!(?transfer_error, "asset transfer persistence failed");
                error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "persistence_error",
                    "Asset transfer could not be saved",
                )
            }
        })?;
    Ok(Json(updated))
}

#[derive(Serialize)]
struct AssetTransferEventResponse {
    id: Uuid,
    actor_user_id: Uuid,
    from_branch_id: Uuid,
    to_branch_id: Uuid,
    effective_date: NaiveDate,
    reason: String,
    asset_version: i64,
    created_at: chrono::DateTime<chrono::Utc>,
}

async fn get_asset_transfer_history(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<AssetTransferEventResponse>>, (StatusCode, Json<ApiError>)> {
    let branches = allowed_branches(&state, &claims).await?;
    let asset = state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "asset transfer history access check failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "Asset transfer history could not be loaded",
            )
        })?;
    if asset.is_none() {
        return Err(error(
            StatusCode::NOT_FOUND,
            "asset_not_found",
            "The requested asset was not found",
        ));
    }
    let rows = sqlx::query(
        "SELECT id, actor_user_id, from_branch_id, to_branch_id, effective_date,
                reason, asset_version, created_at
         FROM asset_transfer_events
         WHERE asset_id = $1
         ORDER BY effective_date DESC, created_at DESC, id DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|details| {
        tracing::error!(?details, "asset transfer history query failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "persistence_error",
            "Asset transfer history could not be loaded",
        )
    })?;
    let events = rows
        .into_iter()
        .map(|row| AssetTransferEventResponse {
            id: row.get("id"),
            actor_user_id: row.get("actor_user_id"),
            from_branch_id: row.get("from_branch_id"),
            to_branch_id: row.get("to_branch_id"),
            effective_date: row.get("effective_date"),
            reason: row.get("reason"),
            asset_version: row.get("asset_version"),
            created_at: row.get("created_at"),
        })
        .collect();
    Ok(Json(events))
}

#[derive(Serialize)]
struct AssetLifecycleEventResponse {
    id: Uuid,
    actor_user_id: Uuid,
    action: String,
    from_status: String,
    to_status: String,
    effective_date: NaiveDate,
    reason: String,
    asset_version: i64,
    created_at: chrono::DateTime<chrono::Utc>,
}

async fn get_asset_lifecycle_history(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<AssetLifecycleEventResponse>>, (StatusCode, Json<ApiError>)> {
    let branches = allowed_branches(&state, &claims).await?;
    let asset = state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "asset lifecycle history access check failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "Asset history could not be loaded",
            )
        })?;
    if asset.is_none() {
        return Err(error(
            StatusCode::NOT_FOUND,
            "asset_not_found",
            "The requested asset was not found",
        ));
    }

    let rows = sqlx::query(
        "SELECT id, actor_user_id, action, from_status, to_status, effective_date, reason, asset_version, created_at
         FROM asset_lifecycle_events
         WHERE asset_id = $1
         ORDER BY effective_date DESC, created_at DESC, id DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|details| {
        tracing::error!(?details, "asset lifecycle history query failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "persistence_error",
            "Asset history could not be loaded",
        )
    })?;
    let events = rows
        .into_iter()
        .map(|row| AssetLifecycleEventResponse {
            id: row.get("id"),
            actor_user_id: row.get("actor_user_id"),
            action: row.get("action"),
            from_status: row.get("from_status"),
            to_status: row.get("to_status"),
            effective_date: row.get("effective_date"),
            reason: row.get("reason"),
            asset_version: row.get("asset_version"),
            created_at: row.get("created_at"),
        })
        .collect();
    Ok(Json(events))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetLifecycleRequest {
    action: AssetLifecycleAction,
    expected_version: i64,
    effective_date: NaiveDate,
    reason: String,
}

async fn transition_asset(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
    Json(input): Json<AssetLifecycleRequest>,
) -> Result<Json<Asset>, (StatusCode, Json<ApiError>)> {
    let branches = allowed_branches(&state, &claims).await?;
    let asset = state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "asset lifecycle lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "persistence_error",
                "Asset could not be loaded",
            )
        })?
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "asset_not_found",
                "The requested asset was not found",
            )
        })?;

    if asset.version != input.expected_version {
        return Err(error(
            StatusCode::CONFLICT,
            "concurrency_conflict",
            "The asset changed; reload it and retry",
        ));
    }

    let next_status = asset
        .transition(input.action, input.effective_date, &input.reason)
        .map_err(|transition_error| match transition_error {
            AssetTransitionError::InvalidTransition => error(
                StatusCode::CONFLICT,
                "invalid_lifecycle_transition",
                "The requested transition is not allowed from the current asset status",
            ),
            AssetTransitionError::EffectiveDateBeforeAvailable => error(
                StatusCode::BAD_REQUEST,
                "invalid_effective_date",
                "Activation cannot precede the available-for-use date",
            ),
            AssetTransitionError::ReasonRequired => error(
                StatusCode::BAD_REQUEST,
                "reason_required",
                "A reason is required for every lifecycle transition",
            ),
            AssetTransitionError::ReasonTooLong => error(
                StatusCode::BAD_REQUEST,
                "reason_too_long",
                "Reason must not exceed 500 characters",
            ),
        })?;

    let actor_user_id = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let updated = state
        .assets
        .transition_status_scoped(AssetLifecycleTransition {
            id,
            expected_version: input.expected_version,
            expected_status: asset.status,
            next_status,
            effective_date: input.effective_date,
            reason: input.reason,
            actor_user_id,
            allowed_branches: branches,
        })
        .await
        .map_err(|transition_error| match transition_error {
            RegisterAssetError::Conflict => error(
                StatusCode::CONFLICT,
                "concurrency_conflict",
                "The asset changed; reload it and retry",
            ),
            RegisterAssetError::InvalidEffectiveDate => error(
                StatusCode::BAD_REQUEST,
                "invalid_effective_date",
                "Lifecycle events must be dated on or after the previous event",
            ),
            RegisterAssetError::NotFound => error(
                StatusCode::NOT_FOUND,
                "asset_not_found",
                "The requested asset was not found",
            ),
            _ => {
                tracing::error!(?transition_error, "asset lifecycle persistence failed");
                error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "persistence_error",
                    "Asset lifecycle could not be updated",
                )
            }
        })?;
    Ok(Json(updated))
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
    let items = state
        .assets
        .list_scoped(query.limit, query.offset, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "asset list query failed");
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
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
) -> Result<Json<Asset>, (StatusCode, Json<ApiError>)> {
    let branches = allowed_branches(&state, &claims).await?;
    match state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
    {
        Ok(Some(asset)) => Ok(Json(asset)),
        Ok(None) => Err(error(
            StatusCode::NOT_FOUND,
            "asset_not_found",
            "The requested asset was not found",
        )),
        Err(details) => {
            tracing::error!(?details, "asset lookup failed");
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
