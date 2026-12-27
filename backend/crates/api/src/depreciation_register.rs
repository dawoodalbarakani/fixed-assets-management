use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::{
    AppState,
    assets::{ApiError, allowed_branches},
    auth::Claims,
};

fn error(
    status: StatusCode,
    code: &'static str,
    message: &'static str,
) -> (StatusCode, Json<ApiError>) {
    (status, Json(ApiError { code, message }))
}

pub(crate) fn router() -> Router<AppState> {
    Router::new().route(
        "/api/v1/reports/depreciation-register",
        get(depreciation_register),
    )
}

#[derive(Deserialize)]
struct RegisterQuery {
    period_start: NaiveDate,
    period_end: NaiveDate,
    branch_id: Option<Uuid>,
    category_id: Option<Uuid>,
    asset_id: Option<Uuid>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct RegisterItem {
    run_id: Uuid,
    asset_id: Uuid,
    asset_code: String,
    asset_name: String,
    category: String,
    branch: String,
    depreciation_period_end: NaiveDate,
    transaction_currency: String,
    depreciation_amount: Decimal,
    cumulative_depreciation: Decimal,
    journal_entry_id: Uuid,
    batch_id: Option<Uuid>,
}

#[derive(Serialize)]
struct CurrencyTotal {
    currency: String,
    run_count: i64,
    depreciation_amount: Decimal,
}

#[derive(Serialize)]
struct RegisterResponse {
    period_start: NaiveDate,
    period_end: NaiveDate,
    items: Vec<RegisterItem>,
    period_totals_by_currency: Vec<CurrencyTotal>,
    total_count: i64,
    limit: i64,
    offset: i64,
    calculation_basis: &'static str,
}

async fn depreciation_register(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Query(query): Query<RegisterQuery>,
) -> Result<Json<RegisterResponse>, (StatusCode, Json<ApiError>)> {
    if query.period_start > query.period_end {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_period_range",
            "Period start must be on or before period end",
        ));
    }
    let limit = query.limit.unwrap_or(100);
    let offset = query.offset.unwrap_or(0);
    if !(1..=500).contains(&limit) || offset < 0 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_pagination",
            "Limit must be between 1 and 500 and offset cannot be negative",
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
    if let (Some(branch_id), Some(allowed)) = (query.branch_id, branches.as_ref())
        && !allowed.contains(&branch_id)
    {
        return Err(error(
            StatusCode::FORBIDDEN,
            "branch_access_denied",
            "You are not assigned to the requested branch",
        ));
    }

    let rows = sqlx::query(
        "SELECT r.id AS run_id, a.id AS asset_id, a.asset_code, a.name AS asset_name,
                c.name AS category_name, b.name AS branch_name,
                r.depreciation_period_end, a.transaction_currency,
                r.depreciation_amount, r.journal_entry_id, r.batch_id,
                COALESCE(cumulative.amount, 0)::NUMERIC(20,4) AS cumulative_depreciation
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
         JOIN assets a ON a.id = r.asset_id
         JOIN asset_categories c ON c.id = a.category_id
         JOIN branches b ON b.id = a.branch_id
         LEFT JOIN LATERAL (
             SELECT SUM(pr.depreciation_amount) AS amount
             FROM asset_depreciation_runs pr
             JOIN gl_journal_entries pj ON pj.id = pr.journal_entry_id AND pj.status = 'posted'
             WHERE pr.asset_id = r.asset_id
               AND pr.depreciation_period_end <= r.depreciation_period_end
               AND pr.cancelled_at IS NULL
         ) cumulative ON TRUE
         WHERE r.depreciation_period_end BETWEEN $1 AND $2
           AND r.cancelled_at IS NULL
           AND ($3::UUID[] IS NULL OR a.branch_id = ANY($3))
           AND ($4::UUID IS NULL OR a.branch_id = $4)
           AND ($5::UUID IS NULL OR a.category_id = $5)
           AND ($6::UUID IS NULL OR a.id = $6)
         ORDER BY r.depreciation_period_end, a.asset_code, r.id
         LIMIT $7 OFFSET $8",
    )
    .bind(query.period_start)
    .bind(query.period_end)
    .bind(branches.clone())
    .bind(query.branch_id)
    .bind(query.category_id)
    .bind(query.asset_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await
    .map_err(|details| {
        tracing::error!(%details, "depreciation register query failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "report_query_failed",
            "Depreciation register could not be generated",
        )
    })?;

    let total_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::BIGINT
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
         JOIN assets a ON a.id = r.asset_id
         WHERE r.depreciation_period_end BETWEEN $1 AND $2
           AND r.cancelled_at IS NULL
           AND ($3::UUID[] IS NULL OR a.branch_id = ANY($3))
           AND ($4::UUID IS NULL OR a.branch_id = $4)
           AND ($5::UUID IS NULL OR a.category_id = $5)
           AND ($6::UUID IS NULL OR a.id = $6)",
    )
    .bind(query.period_start)
    .bind(query.period_end)
    .bind(branches.clone())
    .bind(query.branch_id)
    .bind(query.category_id)
    .bind(query.asset_id)
    .fetch_one(&state.db)
    .await
    .map_err(|details| {
        tracing::error!(%details, "depreciation register count failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "report_query_failed",
            "Depreciation register count could not be generated",
        )
    })?;

    let totals = sqlx::query(
        "SELECT a.transaction_currency AS currency,
                COUNT(*)::BIGINT AS run_count,
                COALESCE(SUM(r.depreciation_amount), 0)::NUMERIC(20,4) AS depreciation_amount
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
         JOIN assets a ON a.id = r.asset_id
         WHERE r.depreciation_period_end BETWEEN $1 AND $2
           AND r.cancelled_at IS NULL
           AND ($3::UUID[] IS NULL OR a.branch_id = ANY($3))
           AND ($4::UUID IS NULL OR a.branch_id = $4)
           AND ($5::UUID IS NULL OR a.category_id = $5)
           AND ($6::UUID IS NULL OR a.id = $6)
         GROUP BY a.transaction_currency
         ORDER BY a.transaction_currency",
    )
    .bind(query.period_start)
    .bind(query.period_end)
    .bind(branches)
    .bind(query.branch_id)
    .bind(query.category_id)
    .bind(query.asset_id)
    .fetch_all(&state.db)
    .await
    .map_err(|details| {
        tracing::error!(%details, "depreciation register totals query failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "report_query_failed",
            "Depreciation register totals could not be generated",
        )
    })?;

    let items = rows
        .into_iter()
        .map(|row| RegisterItem {
            run_id: row.get("run_id"),
            asset_id: row.get("asset_id"),
            asset_code: row.get("asset_code"),
            asset_name: row.get("asset_name"),
            category: row.get("category_name"),
            branch: row.get("branch_name"),
            depreciation_period_end: row.get("depreciation_period_end"),
            transaction_currency: row
                .get::<String, _>("transaction_currency")
                .trim()
                .to_owned(),
            depreciation_amount: row.get("depreciation_amount"),
            cumulative_depreciation: row.get("cumulative_depreciation"),
            journal_entry_id: row.get("journal_entry_id"),
            batch_id: row.get("batch_id"),
        })
        .collect();

    let period_totals_by_currency = totals
        .into_iter()
        .map(|row| CurrencyTotal {
            currency: row.get("currency"),
            run_count: row.get("run_count"),
            depreciation_amount: row.get("depreciation_amount"),
        })
        .collect();

    Ok(Json(RegisterResponse {
        period_start: query.period_start,
        period_end: query.period_end,
        items,
        period_totals_by_currency,
        total_count,
        limit,
        offset,
        calculation_basis: "Only depreciation runs linked to posted GL journals are included; cumulative depreciation is the sum of posted runs through each row period end. Values are in transaction currency with no FX translation or tax depreciation.",
    }))
}
