use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::post,
};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::{AppState, assets::allowed_branches, auth::Claims};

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

fn actor_id(claims: &Claims) -> Result<Uuid, (StatusCode, Json<ApiError>)> {
    Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })
}

fn require_accounting_role(claims: &Claims) -> Result<(), (StatusCode, Json<ApiError>)> {
    if matches!(claims.role.as_str(), "admin" | "accountant") {
        Ok(())
    } else {
        Err(error(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            "Administrator or accountant role is required",
        ))
    }
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/assets/{id}/disposal/draft",
            post(create_disposal_draft),
        )
        .route("/api/v1/disposals/{id}/post", post(post_disposal))
        .route("/api/v1/disposals/{id}/cancel", post(cancel_disposal))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateDisposalRequest {
    disposal_date: NaiveDate,
    proceeds_amount: Decimal,
    proceeds_account_id: Option<Uuid>,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelDisposalRequest {
    reason: String,
}

#[derive(Serialize)]
struct DisposalResponse {
    id: Uuid,
    asset_id: Uuid,
    disposal_date: NaiveDate,
    proceeds_amount: Decimal,
    accumulated_depreciation_amount: Decimal,
    carrying_amount: Decimal,
    gain_amount: Decimal,
    loss_amount: Decimal,
    journal_entry_id: Uuid,
    status: String,
}

async fn create_disposal_draft(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(asset_id): Path<Uuid>,
    Json(input): Json<CreateDisposalRequest>,
) -> Result<(StatusCode, Json<DisposalResponse>), (StatusCode, Json<ApiError>)> {
    require_accounting_role(&claims)?;
    let actor = actor_id(&claims)?;
    let reason = input.reason.trim().to_owned();
    if reason.is_empty()
        || reason.len() > 500
        || input.proceeds_amount < Decimal::ZERO
        || input.proceeds_amount.scale() > 4
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_disposal",
            "Reason and proceeds amount are invalid",
        ));
    }
    if (input.proceeds_amount > Decimal::ZERO) != input.proceeds_account_id.is_some() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_proceeds_account",
            "A proceeds account is required only when proceeds are greater than zero",
        ));
    }

    let branches = allowed_branches(&state, &claims)
        .await
        .map_err(|(status, _)| {
            error(
                status,
                "authorization_unavailable",
                "Branch authorization could not be checked",
            )
        })?;
    let asset = state
        .assets
        .find_by_id_scoped(asset_id, branches.as_deref())
        .await
        .map_err(|e| {
            tracing::error!(?e, "disposal asset lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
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
            "Automated disposal posting currently supports YER-denominated assets only",
        ));
    }
    if input.disposal_date < asset.available_for_use_date {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_disposal_date",
            "Disposal date cannot precede the available-for-use date",
        ));
    }
    let schedule = asset
        .straight_line_schedule(asset.available_for_use_date, 4)
        .map_err(|_| {
            error(
                StatusCode::CONFLICT,
                "asset_not_disposable",
                "Only active or under-maintenance assets can be disposed",
            )
        })?;
    let due_periods: Vec<NaiveDate> = schedule
        .iter()
        .filter(|p| p.period_end <= input.disposal_date)
        .map(|p| p.period_end)
        .collect();

    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "disposal transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal draft could not be created",
        )
    })?;
    let locked = sqlx::query("SELECT branch_id, status FROM assets WHERE id = $1 FOR UPDATE")
        .bind(asset_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "disposal asset lock failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Asset could not be locked",
            )
        })?
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "asset_not_found",
                "Asset was not found",
            )
        })?;
    let branch_id: Uuid = locked.get("branch_id");
    let status: String = locked.get("status");
    if let Some(allowed) = branches.as_ref() {
        if !allowed.contains(&branch_id) {
            return Err(error(
                StatusCode::FORBIDDEN,
                "branch_access_denied",
                "You are not assigned to the asset branch",
            ));
        }
    }
    if !matches!(status.as_str(), "active" | "under_maintenance") {
        return Err(error(
            StatusCode::CONFLICT,
            "asset_not_disposable",
            "Only active or under-maintenance assets can be disposed",
        ));
    }

    if !due_periods.is_empty() {
        let posted_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::BIGINT FROM asset_depreciation_runs r
             JOIN gl_journal_entries j ON j.id = r.journal_entry_id
             WHERE r.asset_id = $1 AND r.depreciation_period_end = ANY($2)
               AND r.cancelled_at IS NULL AND j.status = 'posted'",
        )
        .bind(asset_id)
        .bind(&due_periods)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "disposal depreciation validation failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Depreciation history could not be checked",
            )
        })?;
        if posted_count != due_periods.len() as i64 {
            return Err(error(
                StatusCode::CONFLICT,
                "depreciation_not_up_to_date",
                "All scheduled depreciation periods ending on or before the disposal date must be posted before disposal",
            ));
        }
    }

    let later_runs_exist: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM asset_depreciation_runs r
            WHERE r.asset_id = $1 AND r.depreciation_period_end > $2
              AND r.cancelled_at IS NULL
        )",
    )
    .bind(asset_id)
    .bind(input.disposal_date)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "future depreciation lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Future depreciation periods could not be checked",
        )
    })?;
    if later_runs_exist {
        return Err(error(
            StatusCode::CONFLICT,
            "future_depreciation_exists",
            "Cancel any depreciation drafts after the disposal date and ensure no later depreciation has been posted before preparing disposal",
        ));
    }

    let accumulated: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(r.depreciation_amount), 0)::NUMERIC(20,4)
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id
         WHERE r.asset_id = $1 AND r.depreciation_period_end <= $2
           AND r.cancelled_at IS NULL AND j.status = 'posted'",
    )
    .bind(asset_id)
    .bind(input.disposal_date)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "disposal accumulated depreciation lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Accumulated depreciation could not be calculated",
        )
    })?;
    let depreciable_base = asset.original_cost - asset.residual_value;
    if accumulated < Decimal::ZERO || accumulated > depreciable_base {
        return Err(error(
            StatusCode::CONFLICT,
            "invalid_accumulated_depreciation",
            "Posted accumulated depreciation is outside the asset's depreciable base",
        ));
    }
    let carrying = asset.original_cost - accumulated;
    let gain = (input.proceeds_amount - carrying).max(Decimal::ZERO);
    let loss = (carrying - input.proceeds_amount).max(Decimal::ZERO);

    let mapping = sqlx::query(
        "SELECT asset_account_id, accumulated_depreciation_account_id, disposal_gain_account_id, disposal_loss_account_id
         FROM asset_categories WHERE id = $1 FOR SHARE",
    ).bind(asset.category_id).fetch_optional(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "disposal account mapping lookup failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "database_error", "Disposal account mapping could not be loaded")
    })?.ok_or_else(|| error(StatusCode::CONFLICT, "account_mapping_missing", "Asset category has no GL account mapping"))?;
    let asset_account: Option<Uuid> = mapping.get("asset_account_id");
    let accumulated_account: Option<Uuid> = mapping.get("accumulated_depreciation_account_id");
    let gain_account: Option<Uuid> = mapping.get("disposal_gain_account_id");
    let loss_account: Option<Uuid> = mapping.get("disposal_loss_account_id");
    let (Some(asset_account), Some(accumulated_account), Some(gain_account), Some(loss_account)) = (
        asset_account,
        accumulated_account,
        gain_account,
        loss_account,
    ) else {
        return Err(error(
            StatusCode::CONFLICT,
            "account_mapping_missing",
            "Asset category disposal account mapping is incomplete",
        ));
    };

    if let Some(proceeds_account) = input.proceeds_account_id {
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM gl_accounts WHERE id = $1 AND account_type = 'asset' AND is_contra = FALSE AND is_active = TRUE)",
        ).bind(proceeds_account).fetch_one(&mut *tx).await.map_err(|e| {
            tracing::error!(%e, "proceeds account validation failed");
            error(StatusCode::SERVICE_UNAVAILABLE, "database_error", "Proceeds account could not be validated")
        })?;
        if !valid {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_proceeds_account",
                "Proceeds account must be an active non-contra asset account",
            ));
        }
    }

    let period_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM gl_fiscal_periods WHERE $1 BETWEEN start_date AND end_date AND status = 'open' FOR UPDATE",
    ).bind(input.disposal_date).fetch_optional(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "disposal fiscal period lookup failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "database_error", "Fiscal period could not be checked")
    })?.ok_or_else(|| error(StatusCode::CONFLICT, "fiscal_period_closed", "No open fiscal period contains the disposal date"))?;

    let journal_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, source_type, source_id, created_by)
         VALUES ($1,$2,$3,$4,$5,'YER','asset_disposal',$6,$7)",
    ).bind(journal_id).bind(format!("DISP-{}", &Uuid::new_v4().simple().to_string()[..12]))
      .bind(format!("Asset disposal: {}", asset.asset_code)).bind(input.disposal_date)
      .bind(period_id).bind(asset_id).bind(actor).execute(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "disposal journal creation failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "database_error", "Disposal journal could not be created")
    })?;

    let mut lines: Vec<(Uuid, Decimal, Decimal, &'static str)> = Vec::new();
    if input.proceeds_amount > Decimal::ZERO {
        lines.push((
            input
                .proceeds_account_id
                .expect("validated proceeds account"),
            input.proceeds_amount,
            Decimal::ZERO,
            "Disposal proceeds",
        ));
    }
    if accumulated > Decimal::ZERO {
        lines.push((
            accumulated_account,
            accumulated,
            Decimal::ZERO,
            "Remove accumulated depreciation",
        ));
    }
    lines.push((
        asset_account,
        Decimal::ZERO,
        asset.original_cost,
        "Remove historical asset cost",
    ));
    if gain > Decimal::ZERO {
        lines.push((gain_account, Decimal::ZERO, gain, "Gain on disposal"));
    }
    if loss > Decimal::ZERO {
        lines.push((loss_account, loss, Decimal::ZERO, "Loss on disposal"));
    }
    for (index, (account_id, debit, credit, description)) in lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO gl_journal_lines
             (id, journal_entry_id, line_number, account_id, description, debit, credit, currency,
              transaction_debit, transaction_credit, exchange_rate)
             VALUES ($1,$2,$3,$4,$5,$6,$7,'YER',$6,$7,1)",
        )
        .bind(Uuid::new_v4())
        .bind(journal_id)
        .bind((index + 1) as i32)
        .bind(account_id)
        .bind(description)
        .bind(debit)
        .bind(credit)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "disposal journal line insert failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Disposal journal lines could not be created",
            )
        })?;
    }

    let disposal_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO asset_disposals
         (id, asset_id, disposal_date, proceeds_amount, proceeds_account_id,
          accumulated_depreciation_amount, carrying_amount, gain_amount, loss_amount,
          journal_entry_id, reason, created_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(disposal_id)
    .bind(asset_id)
    .bind(input.disposal_date)
    .bind(input.proceeds_amount)
    .bind(input.proceeds_account_id)
    .bind(accumulated)
    .bind(carrying)
    .bind(gain)
    .bind(loss)
    .bind(journal_id)
    .bind(&reason)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("23505") {
            error(
                StatusCode::CONFLICT,
                "disposal_exists",
                "An active disposal already exists for this asset",
            )
        } else {
            tracing::error!(%e, "disposal record insert failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_error",
                "Disposal draft could not be saved",
            )
        }
    })?;

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.disposal.draft_created','asset_disposal',$3,$4)",
    ).bind(Uuid::new_v4()).bind(actor).bind(disposal_id)
     .bind(serde_json::json!({"asset_id":asset_id,"journal_entry_id":journal_id,"disposal_date":input.disposal_date,"carrying_amount":carrying,"proceeds_amount":input.proceeds_amount,"gain_amount":gain,"loss_amount":loss}))
     .execute(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "disposal audit insert failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "audit_failed", "Disposal audit event could not be recorded")
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "disposal transaction commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal draft could not be committed",
        )
    })?;

    Ok((
        StatusCode::CREATED,
        Json(DisposalResponse {
            id: disposal_id,
            asset_id,
            disposal_date: input.disposal_date,
            proceeds_amount: input.proceeds_amount,
            accumulated_depreciation_amount: accumulated,
            carrying_amount: carrying,
            gain_amount: gain,
            loss_amount: loss,
            journal_entry_id: journal_id,
            status: "draft".to_owned(),
        }),
    ))
}

async fn post_disposal(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(disposal_id): Path<Uuid>,
) -> Result<Json<DisposalResponse>, (StatusCode, Json<ApiError>)> {
    require_accounting_role(&claims)?;
    let actor = actor_id(&claims)?;
    let branches = allowed_branches(&state, &claims)
        .await
        .map_err(|(status, _)| {
            error(
                status,
                "authorization_unavailable",
                "Branch authorization could not be checked",
            )
        })?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "disposal posting transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal could not be posted",
        )
    })?;
    let row = sqlx::query(
        "SELECT d.*, a.branch_id, a.status AS asset_status, a.original_cost
         FROM asset_disposals d JOIN assets a ON a.id = d.asset_id
         WHERE d.id = $1 FOR UPDATE OF d, a",
    )
    .bind(disposal_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "disposal posting lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal could not be loaded",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::NOT_FOUND,
            "disposal_not_found",
            "Disposal was not found",
        )
    })?;
    let branch_id: Uuid = row.get("branch_id");
    if let Some(allowed) = branches.as_ref() {
        if !allowed.contains(&branch_id) {
            return Err(error(
                StatusCode::FORBIDDEN,
                "branch_access_denied",
                "You are not assigned to the asset branch",
            ));
        }
    }
    let status: String = row.get("status");
    let asset_status: String = row.get("asset_status");
    if status != "draft" || !matches!(asset_status.as_str(), "active" | "under_maintenance") {
        return Err(error(
            StatusCode::CONFLICT,
            "disposal_not_postable",
            "Only a draft disposal for an active asset can be posted",
        ));
    }
    let journal_id: Uuid = row.get("journal_entry_id");
    sqlx::query("SELECT post_gl_journal_entry($1,$2)")
        .bind(journal_id)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "disposal journal posting failed");
            error(
                StatusCode::CONFLICT,
                "journal_posting_failed",
                "Disposal journal failed posting validation",
            )
        })?;
    let proceeds: Decimal = row.get("proceeds_amount");
    let new_asset_status = if proceeds == Decimal::ZERO {
        "written_off"
    } else {
        "disposed"
    };
    sqlx::query(
        "UPDATE assets SET status = $2, version = version + 1, updated_at = NOW() WHERE id = $1",
    )
    .bind(row.get::<Uuid, _>("asset_id"))
    .bind(new_asset_status)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "disposed asset status update failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Asset status could not be updated",
        )
    })?;
    sqlx::query("UPDATE asset_disposals SET status = 'posted', posted_by = $2, posted_at = NOW() WHERE id = $1 AND status = 'draft'")
        .bind(disposal_id).bind(actor).execute(&mut *tx).await.map_err(|e| {
            tracing::error!(%e, "disposal status update failed");
            error(StatusCode::SERVICE_UNAVAILABLE, "database_error", "Disposal status could not be saved")
        })?;
    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.disposal.posted','asset_disposal',$3,$4)",
    ).bind(Uuid::new_v4()).bind(actor).bind(disposal_id)
     .bind(serde_json::json!({"asset_id":row.get::<Uuid,_>("asset_id"),"journal_entry_id":journal_id,"asset_status":new_asset_status}))
     .execute(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "disposal posting audit failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "audit_failed", "Disposal audit event could not be recorded")
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "disposal posting commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal could not be committed",
        )
    })?;
    Ok(Json(DisposalResponse {
        id: disposal_id,
        asset_id: row.get("asset_id"),
        disposal_date: row.get("disposal_date"),
        proceeds_amount: proceeds,
        accumulated_depreciation_amount: row.get("accumulated_depreciation_amount"),
        carrying_amount: row.get("carrying_amount"),
        gain_amount: row.get("gain_amount"),
        loss_amount: row.get("loss_amount"),
        journal_entry_id: journal_id,
        status: "posted".to_owned(),
    }))
}

async fn cancel_disposal(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(disposal_id): Path<Uuid>,
    Json(input): Json<CancelDisposalRequest>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    require_accounting_role(&claims)?;
    let actor = actor_id(&claims)?;
    let reason = input.reason.trim().to_owned();
    if reason.is_empty() || reason.len() > 500 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_cancellation_reason",
            "Cancellation reason must contain between 1 and 500 characters",
        ));
    }
    let branches = allowed_branches(&state, &claims)
        .await
        .map_err(|(status, _)| {
            error(
                status,
                "authorization_unavailable",
                "Branch authorization could not be checked",
            )
        })?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "disposal cancellation transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal could not be cancelled",
        )
    })?;
    let row = sqlx::query(
        "SELECT d.status, d.journal_entry_id, a.branch_id
         FROM asset_disposals d JOIN assets a ON a.id = d.asset_id
         WHERE d.id = $1 FOR UPDATE OF d, a",
    )
    .bind(disposal_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "disposal cancellation lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal could not be loaded",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::NOT_FOUND,
            "disposal_not_found",
            "Disposal was not found",
        )
    })?;
    let branch_id: Uuid = row.get("branch_id");
    if let Some(allowed) = branches.as_ref() {
        if !allowed.contains(&branch_id) {
            return Err(error(
                StatusCode::FORBIDDEN,
                "branch_access_denied",
                "You are not assigned to the asset branch",
            ));
        }
    }
    if row.get::<String, _>("status") != "draft" {
        return Err(error(
            StatusCode::CONFLICT,
            "disposal_not_cancellable",
            "Only draft disposals can be cancelled; posted disposals require a reversal workflow",
        ));
    }
    let journal_id: Uuid = row.get("journal_entry_id");
    sqlx::query(
        "UPDATE gl_journal_entries SET status = 'voided' WHERE id = $1 AND status = 'draft'",
    )
    .bind(journal_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "disposal journal void failed");
        error(
            StatusCode::CONFLICT,
            "journal_not_cancellable",
            "Disposal journal is no longer a draft",
        )
    })?;
    sqlx::query(
        "UPDATE asset_disposals SET status = 'cancelled', cancelled_by = $2, cancelled_at = NOW(), cancellation_reason = $3 WHERE id = $1 AND status = 'draft'",
    ).bind(disposal_id).bind(actor).bind(&reason).execute(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "disposal cancellation update failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "database_error", "Disposal cancellation could not be saved")
    })?;
    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'asset.disposal.cancelled','asset_disposal',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(disposal_id)
    .bind(serde_json::json!({"journal_entry_id":journal_id,"reason":reason}))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "disposal cancellation audit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Disposal audit event could not be recorded",
        )
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "disposal cancellation commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Disposal could not be cancelled",
        )
    })?;
    Ok(StatusCode::OK)
}
