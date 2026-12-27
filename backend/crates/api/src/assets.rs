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
use std::collections::HashSet;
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
        .route(
            "/api/v1/depreciation/batches/preview",
            post(preview_depreciation_batch),
        )
        .route(
            "/api/v1/depreciation/batches",
            post(create_depreciation_batch),
        )
        .route(
            "/api/v1/depreciation/batches/{id}/post",
            post(post_depreciation_batch),
        )
        .route(
            "/api/v1/depreciation/batches/{id}/cancel",
            post(cancel_depreciation_batch),
        )
        .route(
            "/api/v1/assets/{id}/depreciation/{period_end}/draft",
            post(create_depreciation_draft),
        )
        .route(
            "/api/v1/assets/{id}/depreciation/{period_end}/cancel",
            post(cancel_depreciation_draft),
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
pub(crate) struct ApiError {
    pub(crate) code: &'static str,
    pub(crate) message: &'static str,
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
pub(crate) async fn allowed_branches(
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DepreciationBatchPreviewRequest {
    period_end: NaiveDate,
    asset_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
struct DepreciationBatchPreviewItem {
    asset_id: Uuid,
    asset_code: String,
    asset_name: String,
    depreciation_amount_yer: Decimal,
}

#[derive(Debug, Serialize)]
struct DepreciationBatchPreviewResponse {
    period_end: NaiveDate,
    currency: &'static str,
    item_count: usize,
    total_depreciation_yer: Decimal,
    items: Vec<DepreciationBatchPreviewItem>,
}

#[derive(Debug, Serialize)]
struct DepreciationBatchItemResponse {
    asset_id: Uuid,
    run_id: Uuid,
    journal_entry_id: Uuid,
    amount_yer: Decimal,
}

#[derive(Debug, Serialize)]
struct DepreciationBatchResponse {
    batch_id: Uuid,
    period_end: NaiveDate,
    currency: &'static str,
    status: &'static str,
    item_count: usize,
    total_depreciation_yer: Decimal,
    items: Vec<DepreciationBatchItemResponse>,
}

async fn create_depreciation_batch(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<DepreciationBatchPreviewRequest>,
) -> Result<(StatusCode, Json<DepreciationBatchResponse>), (StatusCode, Json<ApiError>)> {
    if !matches!(claims.role.as_str(), "admin" | "accountant") {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Administrator or accountant role is required",
        ));
    }
    if input.asset_ids.is_empty() || input.asset_ids.len() > 100 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_batch_size",
            "A depreciation batch must contain between 1 and 100 assets",
        ));
    }
    let unique_ids: HashSet<Uuid> = input.asset_ids.iter().copied().collect();
    if unique_ids.len() != input.asset_ids.len() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "duplicate_asset_ids",
            "Each asset may appear only once in a depreciation batch",
        ));
    }
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let branches = allowed_branches(&state, &claims).await?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "depreciation batch transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be created",
        )
    })?;

    // Lock every selected asset in deterministic order. This serializes competing
    // single-asset and batch runs and prevents a preview/create race.
    let mut lock_ids = input.asset_ids.clone();
    lock_ids.sort_unstable();
    let locked_ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM assets WHERE id = ANY($1) ORDER BY id FOR UPDATE")
            .bind(&lock_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(|e| {
                tracing::error!(%e, "depreciation batch asset locking failed");
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "database_error",
                    "Batch assets could not be locked",
                )
            })?;
    if locked_ids.len() != lock_ids.len() {
        return Err(error(
            StatusCode::NOT_FOUND,
            "asset_not_found",
            "One or more assets were not found",
        ));
    }

    let mut prepared = Vec::with_capacity(input.asset_ids.len());
    let mut total = Decimal::ZERO;
    let mut fiscal_period_id: Option<Uuid> = None;

    for asset_id in &input.asset_ids {
        let asset = state
            .assets
            .find_by_id_scoped(*asset_id, branches.as_deref())
            .await
            .map_err(|e| {
                tracing::error!(?e, "locked batch asset reload failed");
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "database_error",
                    "Batch assets could not be reloaded",
                )
            })?
            .ok_or_else(|| {
                error(
                    StatusCode::NOT_FOUND,
                    "asset_not_found",
                    "One or more assets are missing or outside the caller's branch scope",
                )
            })?;

        if asset.transaction_currency != "YER" {
            return Err(error(
                StatusCode::CONFLICT,
                "functional_currency_conversion_required",
                "Every asset in a batch must be YER-denominated until the approved FX workflow is available",
            ));
        }
        let schedule = asset
            .straight_line_schedule(asset.available_for_use_date, 4)
            .map_err(|_| {
                error(
                    StatusCode::CONFLICT,
                    "asset_not_depreciable",
                    "Every asset in the batch must be active or under maintenance",
                )
            })?;
        let period = schedule
            .iter()
            .find(|p| p.period_end == input.period_end)
            .ok_or_else(|| {
                error(
                    StatusCode::BAD_REQUEST,
                    "invalid_depreciation_period",
                    "The requested period end must exist in every asset's depreciation schedule",
                )
            })?;
        if period.depreciation_amount <= Decimal::ZERO {
            return Err(error(
                StatusCode::CONFLICT,
                "no_depreciation_due",
                "Every selected asset must have a positive depreciation amount",
            ));
        }

        let duplicate: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM asset_depreciation_runs
             WHERE asset_id = $1 AND depreciation_period_end = $2 AND cancelled_at IS NULL)",
        )
        .bind(*asset_id)
        .bind(input.period_end)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "batch duplicate run check failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Existing depreciation runs could not be checked",
            )
        })?;
        if duplicate {
            return Err(error(
                StatusCode::CONFLICT,
                "depreciation_already_generated",
                "An active depreciation run already exists for one or more selected assets",
            ));
        }

        let prior_period_ends: Vec<NaiveDate> = schedule
            .iter()
            .filter(|p| p.period_number < period.period_number)
            .map(|p| p.period_end)
            .collect();
        if !prior_period_ends.is_empty() {
            let posted_count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::BIGINT FROM asset_depreciation_runs r
                 JOIN gl_journal_entries j ON j.id = r.journal_entry_id
                 WHERE r.asset_id = $1 AND r.depreciation_period_end = ANY($2)
                   AND r.cancelled_at IS NULL AND j.status = 'posted'",
            )
            .bind(*asset_id)
            .bind(&prior_period_ends)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| {
                tracing::error!(%e, "batch prior period check failed");
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "database_error",
                    "Prior depreciation periods could not be checked",
                )
            })?;
            if posted_count != prior_period_ends.len() as i64 {
                return Err(error(
                    StatusCode::CONFLICT,
                    "prior_depreciation_not_posted",
                    "All earlier depreciation periods must be posted for every selected asset",
                ));
            }
        }

        // Lock the category mapping and both mapped accounts while using them.
        let mapping = sqlx::query(
            "SELECT c.depreciation_expense_account_id, c.accumulated_depreciation_account_id
             FROM asset_categories c
             JOIN gl_accounts expense ON expense.id = c.depreciation_expense_account_id
             JOIN gl_accounts accumulated ON accumulated.id = c.accumulated_depreciation_account_id
             WHERE c.id = $1 AND expense.is_active = TRUE
               AND expense.account_type = 'expense'
               AND accumulated.is_active = TRUE
               AND accumulated.account_type = 'asset'
               AND accumulated.is_contra = TRUE
             FOR SHARE OF c, expense, accumulated",
        )
        .bind(asset.category_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "batch account mapping lookup failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Depreciation account mappings could not be checked",
            )
        })?
        .ok_or_else(|| {
            error(
                StatusCode::CONFLICT,
                "account_mapping_invalid",
                "Every selected asset must have active, correctly typed depreciation accounts",
            )
        })?;
        let expense_account: Uuid = mapping.get("depreciation_expense_account_id");
        let accumulated_account: Uuid = mapping.get("accumulated_depreciation_account_id");

        let period_row = sqlx::query(
            "SELECT id FROM gl_fiscal_periods
             WHERE status = 'open' AND $1 BETWEEN start_date AND end_date
             FOR UPDATE",
        )
        .bind(input.period_end)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "batch fiscal period lookup failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Fiscal period could not be checked",
            )
        })?
        .ok_or_else(|| {
            error(
                StatusCode::CONFLICT,
                "fiscal_period_unavailable",
                "An open GL fiscal period must contain the requested depreciation date",
            )
        })?;
        let current_period_id: Uuid = period_row.get("id");
        if fiscal_period_id.is_some_and(|existing| existing != current_period_id) {
            return Err(error(
                StatusCode::CONFLICT,
                "fiscal_period_ambiguous",
                "The depreciation date resolved to inconsistent fiscal periods",
            ));
        }
        fiscal_period_id = Some(current_period_id);

        total += period.depreciation_amount;
        prepared.push((
            asset,
            period.depreciation_amount,
            expense_account,
            accumulated_account,
        ));
    }

    let batch_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO asset_depreciation_batches
         (id, depreciation_period_end, item_count, total_depreciation_yer, created_by)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(batch_id)
    .bind(input.period_end)
    .bind(prepared.len() as i32)
    .bind(total)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation batch header insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be recorded",
        )
    })?;

    let mut items = Vec::with_capacity(prepared.len());
    for (asset, amount, expense_account, accumulated_account) in prepared {
        let run_id = Uuid::new_v4();
        let journal_id = Uuid::new_v4();
        let reference = format!(
            "DEP-{}-{}",
            asset.asset_code,
            input.period_end.format("%Y%m%d")
        );
        let description = format!(
            "Batch straight-line depreciation: {} ({})",
            asset.name, asset.asset_code
        );
        sqlx::query(
            "INSERT INTO gl_journal_entries
             (id, reference, description, journal_date, fiscal_period_id, currency,
              source_type, source_id, created_by)
             VALUES ($1,$2,$3,$4,$5,'YER','asset_depreciation_batch',$6,$7)",
        )
        .bind(journal_id)
        .bind(&reference)
        .bind(&description)
        .bind(input.period_end)
        .bind(fiscal_period_id.expect("fiscal period validated for each item"))
        .bind(run_id)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "batch depreciation journal header insert failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "journal_creation_failed",
                "A depreciation journal could not be created",
            )
        })?;

        for (line_no, account_id, debit, credit, line_description) in [
            (
                1_i32,
                expense_account,
                amount,
                Decimal::ZERO,
                "Depreciation expense",
            ),
            (
                2_i32,
                accumulated_account,
                Decimal::ZERO,
                amount,
                "Accumulated depreciation",
            ),
        ] {
            sqlx::query(
                "INSERT INTO gl_journal_lines
                 (id, journal_entry_id, line_number, account_id, description, debit, credit,
                  currency, transaction_debit, transaction_credit, exchange_rate)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,'YER',$6,$7,1)",
            )
            .bind(Uuid::new_v4())
            .bind(journal_id)
            .bind(line_no)
            .bind(account_id)
            .bind(line_description)
            .bind(debit)
            .bind(credit)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                tracing::error!(%e, "batch depreciation journal line insert failed");
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "journal_creation_failed",
                    "Depreciation journal lines could not be created",
                )
            })?;
        }

        sqlx::query(
            "INSERT INTO asset_depreciation_runs
             (id, asset_id, depreciation_period_end, depreciation_amount,
              journal_entry_id, created_by, batch_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(run_id)
        .bind(asset.id)
        .bind(input.period_end)
        .bind(amount)
        .bind(journal_id)
        .bind(actor)
        .bind(batch_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("23505") {
                error(
                    StatusCode::CONFLICT,
                    "depreciation_already_generated",
                    "An active depreciation run already exists for one or more selected assets",
                )
            } else {
                tracing::error!(%e, "batch depreciation run insert failed");
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "database_error",
                    "Depreciation run could not be recorded",
                )
            }
        })?;
        items.push(DepreciationBatchItemResponse {
            asset_id: asset.id,
            run_id,
            journal_entry_id: journal_id,
            amount_yer: amount,
        });
    }

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.depreciation.batch_created','asset_depreciation_batch',$3,$4)"
    ).bind(Uuid::new_v4()).bind(actor).bind(batch_id)
     .bind(serde_json::json!({"period_end":input.period_end,"item_count":items.len(),
         "total_depreciation_yer":total,"journal_entry_ids":items.iter().map(|i| i.journal_entry_id).collect::<Vec<_>>()}))
     .execute(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "depreciation batch audit insert failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "audit_failed",
            "Depreciation batch audit could not be recorded")
     })?;

    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "depreciation batch commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be committed",
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(DepreciationBatchResponse {
            batch_id,
            period_end: input.period_end,
            currency: "YER",
            status: "draft",
            item_count: items.len(),
            total_depreciation_yer: total,
            items,
        }),
    ))
}

#[derive(Debug, Serialize)]
struct DepreciationBatchPostResponse {
    batch_id: Uuid,
    status: &'static str,
    item_count: usize,
}

async fn post_depreciation_batch(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(batch_id): Path<Uuid>,
) -> Result<Json<DepreciationBatchPostResponse>, (StatusCode, Json<ApiError>)> {
    if !matches!(claims.role.as_str(), "admin" | "accountant") {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Administrator or accountant role is required",
        ));
    }
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let branches = allowed_branches(&state, &claims).await?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "depreciation batch posting transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be posted",
        )
    })?;

    let batch = sqlx::query(
        "SELECT id, status, item_count FROM asset_depreciation_batches
         WHERE id = $1 FOR UPDATE",
    )
    .bind(batch_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation batch lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be loaded",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::NOT_FOUND,
            "batch_not_found",
            "Depreciation batch was not found",
        )
    })?;
    let status: String = batch.get("status");
    if status != "draft" {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_not_draft",
            "Only draft depreciation batches can be posted",
        ));
    }
    let expected_count: i32 = batch.get("item_count");

    let branch_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT a.branch_id FROM asset_depreciation_runs r
         JOIN assets a ON a.id = r.asset_id WHERE r.batch_id = $1",
    )
    .bind(batch_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch branch scope lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Batch branch access could not be checked",
        )
    })?;
    if let Some(allowed) = branches.as_ref()
        && branch_ids
            .iter()
            .any(|branch_id| !allowed.contains(branch_id))
    {
        return Err(error(
            StatusCode::FORBIDDEN,
            "branch_access_denied",
            "You no longer have access to every branch represented in this batch",
        ));
    }

    let rows = sqlx::query(
        "SELECT r.id AS run_id, r.journal_entry_id, r.cancelled_at, j.status AS journal_status
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id
         WHERE r.batch_id = $1
         ORDER BY r.asset_id
         FOR UPDATE OF r, j",
    )
    .bind(batch_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch journal lock failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Batch journals could not be locked",
        )
    })?;
    if rows.len() != expected_count as usize
        || rows.iter().any(|row| {
            row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("cancelled_at")
                .is_some()
                || row.get::<String, _>("journal_status") != "draft"
        })
    {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_incomplete",
            "Every batch item must still have an uncancelled draft journal before posting",
        ));
    }

    for row in &rows {
        let journal_id: Uuid = row.get("journal_entry_id");
        sqlx::query("SELECT post_gl_journal_entry($1, $2)")
            .bind(journal_id).bind(actor).execute(&mut *tx).await.map_err(|e| {
                tracing::error!(%e, journal_id = %journal_id, "atomic batch journal posting failed");
                error(StatusCode::CONFLICT, "batch_posting_validation_failed",
                    "At least one journal failed validation; no batch journals were posted")
            })?;
    }

    sqlx::query(
        "UPDATE asset_depreciation_batches
         SET status = 'posted', posted_by = $2, posted_at = NOW()
         WHERE id = $1 AND status = 'draft'",
    )
    .bind(batch_id)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch status update failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Batch posting status could not be saved",
        )
    })?;

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.depreciation.batch_posted','asset_depreciation_batch',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(batch_id)
    .bind(
        serde_json::json!({"item_count":rows.len(),"journal_entry_ids":rows.iter()
         .map(|row| row.get::<Uuid, _>("journal_entry_id")).collect::<Vec<_>>()}),
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch posting audit insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Batch posting audit could not be recorded",
        )
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "batch posting commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be committed",
        )
    })?;
    Ok(Json(DepreciationBatchPostResponse {
        batch_id,
        status: "posted",
        item_count: rows.len(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DepreciationBatchCancelRequest {
    reason: String,
}

#[derive(Debug, Serialize)]
struct DepreciationBatchCancelResponse {
    batch_id: Uuid,
    status: &'static str,
    item_count: usize,
}

async fn cancel_depreciation_batch(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(batch_id): Path<Uuid>,
    Json(input): Json<DepreciationBatchCancelRequest>,
) -> Result<Json<DepreciationBatchCancelResponse>, (StatusCode, Json<ApiError>)> {
    if !matches!(claims.role.as_str(), "admin" | "accountant") {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Administrator or accountant role is required",
        ));
    }
    let reason = input.reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_cancellation_reason",
            "Cancellation reason must contain between 1 and 500 characters",
        ));
    }
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let branches = allowed_branches(&state, &claims).await?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "depreciation batch cancellation transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be cancelled",
        )
    })?;

    let batch = sqlx::query(
        "SELECT status, item_count FROM asset_depreciation_batches
         WHERE id = $1 FOR UPDATE",
    )
    .bind(batch_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation batch cancellation lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch could not be loaded",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::NOT_FOUND,
            "batch_not_found",
            "Depreciation batch was not found",
        )
    })?;
    let status: String = batch.get("status");
    if status != "draft" {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_not_draft",
            "Only draft depreciation batches can be cancelled",
        ));
    }
    let expected_count: i32 = batch.get("item_count");

    let branch_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT a.branch_id
         FROM asset_depreciation_runs r
         JOIN assets a ON a.id = r.asset_id
         WHERE r.batch_id = $1",
    )
    .bind(batch_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch cancellation branch scope lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Batch branch access could not be checked",
        )
    })?;
    if let Some(allowed) = branches.as_ref()
        && branch_ids
            .iter()
            .any(|branch_id| !allowed.contains(branch_id))
    {
        return Err(error(
            StatusCode::FORBIDDEN,
            "branch_access_denied",
            "You no longer have access to every branch represented in this batch",
        ));
    }

    let rows = sqlx::query(
        "SELECT r.id AS run_id, r.journal_entry_id, r.cancelled_at,
                j.status AS journal_status
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id
         WHERE r.batch_id = $1
         ORDER BY r.asset_id
         FOR UPDATE OF r, j",
    )
    .bind(batch_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch cancellation item locking failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Batch items could not be locked",
        )
    })?;
    if rows.len() != expected_count as usize
        || rows.iter().any(|row| {
            row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("cancelled_at")
                .is_some()
                || row.get::<String, _>("journal_status") != "draft"
        })
    {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_incomplete",
            "Every batch item must still have an uncancelled draft journal before cancellation",
        ));
    }

    let journal_ids: Vec<Uuid> = rows
        .iter()
        .map(|row| row.get::<Uuid, _>("journal_entry_id"))
        .collect();
    let run_ids: Vec<Uuid> = rows
        .iter()
        .map(|row| row.get::<Uuid, _>("run_id"))
        .collect();

    let journal_update = sqlx::query(
        "UPDATE gl_journal_entries
         SET status = 'voided'
         WHERE id = ANY($1) AND status = 'draft'",
    )
    .bind(&journal_ids)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch draft journals could not be voided");
        error(
            StatusCode::CONFLICT,
            "batch_cancellation_failed",
            "Batch journals could not be cancelled",
        )
    })?;
    if journal_update.rows_affected() != expected_count as u64 {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_incomplete",
            "Not every batch journal remained in draft status",
        ));
    }

    let run_update = sqlx::query(
        "UPDATE asset_depreciation_runs
         SET cancelled_at = NOW(), cancelled_by = $2, cancellation_reason = $3
         WHERE id = ANY($1) AND cancelled_at IS NULL",
    )
    .bind(&run_ids)
    .bind(actor)
    .bind(reason)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch depreciation runs could not be cancelled");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Batch depreciation runs could not be cancelled",
        )
    })?;
    if run_update.rows_affected() != expected_count as u64 {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_incomplete",
            "Not every depreciation run could be cancelled",
        ));
    }

    let batch_update = sqlx::query(
        "UPDATE asset_depreciation_batches
         SET status = 'cancelled', cancelled_by = $2, cancelled_at = NOW(),
             cancellation_reason = $3
         WHERE id = $1 AND status = 'draft'",
    )
    .bind(batch_id)
    .bind(actor)
    .bind(reason)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation batch cancellation status update failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Batch cancellation status could not be saved",
        )
    })?;
    if batch_update.rows_affected() != 1 {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_not_draft",
            "Only draft depreciation batches can be cancelled",
        ));
    }

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.depreciation.batch_cancelled','asset_depreciation_batch',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(batch_id)
    .bind(serde_json::json!({
        "item_count": rows.len(),
        "journal_entry_ids": journal_ids,
        "reason": reason
    }))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "batch cancellation audit insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Batch cancellation audit could not be recorded",
        )
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "batch cancellation commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation batch cancellation could not be committed",
        )
    })?;
    Ok(Json(DepreciationBatchCancelResponse {
        batch_id,
        status: "cancelled",
        item_count: rows.len(),
    }))
}

async fn preview_depreciation_batch(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<DepreciationBatchPreviewRequest>,
) -> Result<Json<DepreciationBatchPreviewResponse>, (StatusCode, Json<ApiError>)> {
    if !matches!(claims.role.as_str(), "admin" | "accountant") {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Administrator or accountant role is required",
        ));
    }
    if input.asset_ids.is_empty() || input.asset_ids.len() > 100 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_batch_size",
            "A depreciation batch must contain between 1 and 100 assets",
        ));
    }
    let unique_ids: HashSet<Uuid> = input.asset_ids.iter().copied().collect();
    if unique_ids.len() != input.asset_ids.len() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "duplicate_asset_ids",
            "Each asset may appear only once in a depreciation batch",
        ));
    }

    let branches = allowed_branches(&state, &claims).await?;
    let mut items = Vec::with_capacity(input.asset_ids.len());
    let mut total = Decimal::ZERO;

    for asset_id in input.asset_ids {
        let asset = state
            .assets
            .find_by_id_scoped(asset_id, branches.as_deref())
            .await
            .map_err(|details| {
                tracing::error!(?details, "batch depreciation asset lookup failed");
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "persistence_error",
                    "Batch assets could not be loaded",
                )
            })?
            .ok_or_else(|| {
                error(
                    StatusCode::NOT_FOUND,
                    "asset_not_found",
                    "One or more assets are missing or outside the caller's branch scope",
                )
            })?;

        if asset.transaction_currency != "YER" {
            return Err(error(
                StatusCode::CONFLICT,
                "functional_currency_conversion_required",
                "Every asset in a batch must be YER-denominated until the approved FX workflow is available",
            ));
        }

        let schedule = asset
            .straight_line_schedule(asset.available_for_use_date, 4)
            .map_err(|_| {
                error(
                    StatusCode::CONFLICT,
                    "asset_not_depreciable",
                    "Every asset in the batch must be active or under maintenance",
                )
            })?;
        let period = schedule
            .iter()
            .find(|scheduled| scheduled.period_end == input.period_end)
            .ok_or_else(|| {
                error(
                    StatusCode::BAD_REQUEST,
                    "invalid_depreciation_period",
                    "The requested period end must exist in every asset's depreciation schedule",
                )
            })?;
        if period.depreciation_amount <= Decimal::ZERO {
            return Err(error(
                StatusCode::CONFLICT,
                "no_depreciation_due",
                "Every selected asset must have a positive depreciation amount for this period",
            ));
        }

        let already_generated: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM asset_depreciation_runs
                WHERE asset_id = $1 AND depreciation_period_end = $2
                  AND cancelled_at IS NULL
            )",
        )
        .bind(asset_id)
        .bind(input.period_end)
        .fetch_one(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(%e, "batch depreciation duplicate check failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Existing depreciation runs could not be checked",
            )
        })?;
        if already_generated {
            return Err(error(
                StatusCode::CONFLICT,
                "depreciation_already_generated",
                "An active depreciation run already exists for one or more selected assets",
            ));
        }

        let prior_period_ends: Vec<NaiveDate> = schedule
            .iter()
            .filter(|scheduled| scheduled.period_number < period.period_number)
            .map(|scheduled| scheduled.period_end)
            .collect();
        if !prior_period_ends.is_empty() {
            let posted_prior_count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::BIGINT
                 FROM asset_depreciation_runs r
                 JOIN gl_journal_entries j ON j.id = r.journal_entry_id
                 WHERE r.asset_id = $1
                   AND r.depreciation_period_end = ANY($2)
                   AND r.cancelled_at IS NULL
                   AND j.status = 'posted'",
            )
            .bind(asset_id)
            .bind(&prior_period_ends)
            .fetch_one(&state.db)
            .await
            .map_err(|e| {
                tracing::error!(%e, "batch prior depreciation check failed");
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "database_error",
                    "Prior depreciation periods could not be checked",
                )
            })?;
            if posted_prior_count != prior_period_ends.len() as i64 {
                return Err(error(
                    StatusCode::CONFLICT,
                    "prior_depreciation_not_posted",
                    "All earlier depreciation periods must be posted for every selected asset",
                ));
            }
        }

        let accounts_valid: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1
                FROM asset_categories c
                JOIN gl_accounts expense ON expense.id = c.depreciation_expense_account_id
                JOIN gl_accounts accumulated ON accumulated.id = c.accumulated_depreciation_account_id
                WHERE c.id = $1
                  AND expense.is_active = TRUE
                  AND expense.account_type = 'expense'
                  AND accumulated.is_active = TRUE
                  AND accumulated.account_type = 'asset'
                  AND accumulated.is_contra = TRUE
            )",
        )
        .bind(asset.category_id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(%e, "batch depreciation mapping validation failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Depreciation account mappings could not be validated",
            )
        })?;
        if !accounts_valid {
            return Err(error(
                StatusCode::CONFLICT,
                "account_mapping_invalid",
                "Every selected asset must have active, correctly typed depreciation accounts",
            ));
        }

        let fiscal_period_open: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM gl_fiscal_periods
                WHERE status = 'open' AND $1 BETWEEN start_date AND end_date
            )",
        )
        .bind(input.period_end)
        .fetch_one(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(%e, "batch depreciation fiscal period check failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Fiscal period availability could not be checked",
            )
        })?;
        if !fiscal_period_open {
            return Err(error(
                StatusCode::CONFLICT,
                "fiscal_period_unavailable",
                "An open GL fiscal period must contain the requested depreciation date",
            ));
        }

        total += period.depreciation_amount;
        items.push(DepreciationBatchPreviewItem {
            asset_id,
            asset_code: asset.asset_code,
            asset_name: asset.name,
            depreciation_amount_yer: period.depreciation_amount,
        });
    }

    Ok(Json(DepreciationBatchPreviewResponse {
        period_end: input.period_end,
        currency: "YER",
        item_count: items.len(),
        total_depreciation_yer: total,
        items,
    }))
}

#[derive(Debug, Serialize)]
struct DepreciationDraftResponse {
    run_id: Uuid,
    journal_entry_id: Uuid,
    asset_id: Uuid,
    depreciation_period_end: NaiveDate,
    amount_yer: Decimal,
    journal_status: &'static str,
}

async fn create_depreciation_draft(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path((id, period_end)): Path<(Uuid, NaiveDate)>,
) -> Result<(StatusCode, Json<DepreciationDraftResponse>), (StatusCode, Json<ApiError>)> {
    if !matches!(claims.role.as_str(), "admin" | "accountant") {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Administrator or accountant role is required",
        ));
    }
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let branches = allowed_branches(&state, &claims).await?;
    let asset = state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "depreciation asset lookup failed");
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
                "Asset was not found",
            )
        })?;

    if asset.transaction_currency != "YER" {
        return Err(error(
            StatusCode::CONFLICT,
            "functional_currency_conversion_required",
            "Automated depreciation drafts currently require YER-denominated asset cost; foreign-currency assets need an approved period exchange-rate workflow",
        ));
    }

    let schedule = asset
        .straight_line_schedule(asset.available_for_use_date, 4)
        .map_err(|_| {
            error(
                StatusCode::CONFLICT,
                "asset_not_depreciable",
                "Only active or under-maintenance assets can be depreciated",
            )
        })?;
    let period = schedule
        .iter()
        .find(|p| p.period_end == period_end)
        .ok_or_else(|| {
            error(
                StatusCode::BAD_REQUEST,
                "invalid_depreciation_period",
                "Period end must match a scheduled straight-line depreciation period",
            )
        })?;
    if period.depreciation_amount <= Decimal::ZERO {
        return Err(error(
            StatusCode::CONFLICT,
            "no_depreciation_due",
            "No depreciation is due for this period",
        ));
    }

    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "depreciation transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation draft could not be created",
        )
    })?;

    // Serialize depreciation generation per asset to prevent concurrent periods
    // from bypassing the chronological posting requirement.
    sqlx::query("SELECT id FROM assets WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "depreciation asset lock failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Asset could not be locked for depreciation",
            )
        })?;

    let prior_period_ends: Vec<NaiveDate> = schedule
        .iter()
        .filter(|scheduled| scheduled.period_number < period.period_number)
        .map(|scheduled| scheduled.period_end)
        .collect();
    if !prior_period_ends.is_empty() {
        let posted_prior_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::BIGINT
             FROM asset_depreciation_runs r
             JOIN gl_journal_entries j ON j.id = r.journal_entry_id
             WHERE r.asset_id = $1
               AND r.depreciation_period_end = ANY($2)
               AND r.cancelled_at IS NULL
               AND j.status = 'posted'",
        )
        .bind(id)
        .bind(&prior_period_ends)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "prior depreciation posting check failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Prior depreciation periods could not be checked",
            )
        })?;
        if posted_prior_count != prior_period_ends.len() as i64 {
            return Err(error(
                StatusCode::CONFLICT,
                "prior_depreciation_not_posted",
                "All earlier depreciation periods must have posted journals before this period can be generated",
            ));
        }
    }

    let mapping = sqlx::query(
        "SELECT asset_account_id, accumulated_depreciation_account_id,
                depreciation_expense_account_id
         FROM asset_categories WHERE id = $1",
    )
    .bind(asset.category_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation account mapping lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Account mapping could not be loaded",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::CONFLICT,
            "account_mapping_missing",
            "Asset category has no GL account mapping",
        )
    })?;

    let expense_account: Uuid = mapping.get("depreciation_expense_account_id");
    let accumulated_account: Uuid = mapping.get("accumulated_depreciation_account_id");
    let valid_accounts: bool = sqlx::query_scalar(
        "SELECT COUNT(*) = 2 FROM gl_accounts
         WHERE id = ANY($1) AND is_active = TRUE",
    )
    .bind(vec![expense_account, accumulated_account])
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation account validation failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Accounts could not be validated",
        )
    })?;
    if !valid_accounts {
        return Err(error(
            StatusCode::CONFLICT,
            "inactive_depreciation_accounts",
            "Mapped depreciation accounts must both be active",
        ));
    }

    let fiscal_period = sqlx::query(
        "SELECT id FROM gl_fiscal_periods
         WHERE status = 'open' AND $1 BETWEEN start_date AND end_date",
    )
    .bind(period_end)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation fiscal period lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Fiscal period could not be checked",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::CONFLICT,
            "fiscal_period_unavailable",
            "No open fiscal period contains this depreciation date",
        )
    })?;
    let fiscal_period_id: Uuid = fiscal_period.get("id");

    let run_id = Uuid::new_v4();
    let journal_id = Uuid::new_v4();
    let reference = format!("DEP-{}-{}", asset.asset_code, period_end.format("%Y%m%d"));
    let description = format!(
        "Straight-line depreciation: {} ({})",
        asset.name, asset.asset_code
    );

    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, source_type, source_id, created_by)
         VALUES ($1,$2,$3,$4,$5,'YER','asset_depreciation',$6,$7)",
    )
    .bind(journal_id)
    .bind(&reference)
    .bind(&description)
    .bind(period_end)
    .bind(fiscal_period_id)
    .bind(run_id)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation journal header insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "journal_creation_failed",
            "Depreciation journal could not be created",
        )
    })?;

    for (line_no, account_id, debit, credit, line_description) in [
        (
            1_i32,
            expense_account,
            period.depreciation_amount,
            Decimal::ZERO,
            "Depreciation expense",
        ),
        (
            2_i32,
            accumulated_account,
            Decimal::ZERO,
            period.depreciation_amount,
            "Accumulated depreciation",
        ),
    ] {
        sqlx::query(
            "INSERT INTO gl_journal_lines
             (id, journal_entry_id, line_number, account_id, description, debit, credit,
              currency, transaction_debit, transaction_credit, exchange_rate)
             VALUES ($1,$2,$3,$4,$5,$6,$7,'YER',$6,$7,1)",
        )
        .bind(Uuid::new_v4())
        .bind(journal_id)
        .bind(line_no)
        .bind(account_id)
        .bind(line_description)
        .bind(debit)
        .bind(credit)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "depreciation journal line insert failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "journal_creation_failed",
                "Depreciation journal lines could not be created",
            )
        })?;
    }

    sqlx::query(
        "INSERT INTO asset_depreciation_runs
         (id, asset_id, depreciation_period_end, depreciation_amount, journal_entry_id, created_by)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(run_id)
    .bind(id)
    .bind(period_end)
    .bind(period.depreciation_amount)
    .bind(journal_id)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("23505") {
            error(
                StatusCode::CONFLICT,
                "depreciation_already_generated",
                "A depreciation draft already exists for this asset and period",
            )
        } else {
            tracing::error!(%e, "depreciation run insert failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Depreciation run could not be recorded",
            )
        }
    })?;

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.depreciation.draft_created','asset_depreciation_run',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(run_id)
    .bind(serde_json::json!({
        "asset_id": id,
        "journal_entry_id": journal_id,
        "period_end": period_end,
        "amount_yer": period.depreciation_amount
    }))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation audit insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Depreciation audit could not be recorded",
        )
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "depreciation transaction commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation draft could not be committed",
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(DepreciationDraftResponse {
            run_id,
            journal_entry_id: journal_id,
            asset_id: id,
            depreciation_period_end: period_end,
            amount_yer: period.depreciation_amount,
            journal_status: "draft",
        }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelDepreciationDraftRequest {
    reason: String,
}

#[derive(Debug, Serialize)]
struct CancelDepreciationDraftResponse {
    run_id: Uuid,
    journal_entry_id: Uuid,
    status: &'static str,
}

async fn cancel_depreciation_draft(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path((id, period_end)): Path<(Uuid, NaiveDate)>,
    Json(input): Json<CancelDepreciationDraftRequest>,
) -> Result<Json<CancelDepreciationDraftResponse>, (StatusCode, Json<ApiError>)> {
    if !matches!(claims.role.as_str(), "admin" | "accountant") {
        return Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Administrator or accountant role is required",
        ));
    }
    let reason = input.reason.trim().to_owned();
    if reason.is_empty() || reason.len() > 500 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_cancellation_reason",
            "Cancellation reason must contain between 1 and 500 characters",
        ));
    }
    let actor = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let branches = allowed_branches(&state, &claims).await?;
    state
        .assets
        .find_by_id_scoped(id, branches.as_deref())
        .await
        .map_err(|details| {
            tracing::error!(?details, "depreciation cancellation asset lookup failed");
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
                "Asset was not found",
            )
        })?;

    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "depreciation cancellation transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation draft could not be cancelled",
        )
    })?;
    sqlx::query("SELECT id FROM assets WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "depreciation cancellation asset lock failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Asset could not be locked",
            )
        })?;

    let run = sqlx::query(
        "SELECT r.id, r.journal_entry_id, r.cancelled_at, r.batch_id, j.status AS journal_status
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id
         WHERE r.asset_id = $1 AND r.depreciation_period_end = $2
         FOR UPDATE OF r, j",
    )
    .bind(id)
    .bind(period_end)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation cancellation lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation run could not be loaded",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::NOT_FOUND,
            "depreciation_run_not_found",
            "No depreciation run exists for this asset and period",
        )
    })?;

    let run_id: Uuid = run.get("id");
    let journal_entry_id: Uuid = run.get("journal_entry_id");
    let journal_status: String = run.get("journal_status");
    let cancelled_at: Option<chrono::DateTime<chrono::Utc>> = run.get("cancelled_at");
    let batch_id: Option<Uuid> = run.get("batch_id");
    if batch_id.is_some() {
        return Err(error(
            StatusCode::CONFLICT,
            "batch_item_requires_batch_action",
            "A depreciation draft belonging to a batch must be managed through its batch",
        ));
    }
    if cancelled_at.is_some() || journal_status != "draft" {
        return Err(error(
            StatusCode::CONFLICT,
            "depreciation_draft_not_cancellable",
            "Only an active draft journal can be cancelled; posted or previously cancelled runs are immutable",
        ));
    }

    sqlx::query(
        "UPDATE gl_journal_entries SET status = 'voided' WHERE id = $1 AND status = 'draft'",
    )
    .bind(journal_entry_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation journal void failed");
        error(
            StatusCode::CONFLICT,
            "journal_not_cancellable",
            "Journal is no longer an active draft",
        )
    })?;

    sqlx::query(
        "UPDATE asset_depreciation_runs
         SET cancelled_at = NOW(), cancelled_by = $2, cancellation_reason = $3
         WHERE id = $1 AND cancelled_at IS NULL",
    )
    .bind(run_id)
    .bind(actor)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation run cancellation update failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation run could not be cancelled",
        )
    })?;

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.depreciation.draft_cancelled','asset_depreciation_run',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(run_id)
    .bind(serde_json::json!({
        "asset_id": id,
        "journal_entry_id": journal_entry_id,
        "period_end": period_end,
        "reason": reason
    }))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "depreciation cancellation audit insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Cancellation audit could not be recorded",
        )
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "depreciation cancellation transaction commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Depreciation draft could not be cancelled",
        )
    })?;

    Ok(Json(CancelDepreciationDraftResponse {
        run_id,
        journal_entry_id,
        status: "cancelled",
    }))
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
