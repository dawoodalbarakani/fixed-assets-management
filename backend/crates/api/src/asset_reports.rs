use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};
use chrono::{NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::collections::BTreeMap;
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
    Router::new().route("/api/v1/reports/fixed-assets", get(fixed_asset_report))
}

#[derive(Deserialize)]
struct ReportQuery {
    as_of_date: Option<NaiveDate>,
    branch_id: Option<Uuid>,
    category_id: Option<Uuid>,
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct AssetReportItem {
    id: Uuid,
    asset_code: String,
    name: String,
    category: String,
    branch: String,
    status: String,
    acquisition_date: NaiveDate,
    transaction_currency: String,
    original_cost: Decimal,
    accumulated_depreciation: Decimal,
    net_book_value: Decimal,
    disposed_as_of_date: bool,
}

#[derive(Serialize)]
struct CurrencyTotals {
    currency: String,
    asset_count: i64,
    original_cost: Decimal,
    accumulated_depreciation: Decimal,
    net_book_value: Decimal,
}

#[derive(Serialize)]
struct AssetReportResponse {
    as_of_date: NaiveDate,
    items: Vec<AssetReportItem>,
    page_totals_by_currency: Vec<CurrencyTotals>,
    total_count: i64,
    limit: i64,
    offset: i64,
    valuation_basis: &'static str,
}

async fn fixed_asset_report(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Query(query): Query<ReportQuery>,
) -> Result<Json<AssetReportResponse>, (StatusCode, Json<ApiError>)> {
    let as_of_date = query.as_of_date.unwrap_or_else(|| Utc::now().date_naive());
    let limit = query.limit.unwrap_or(100);
    let offset = query.offset.unwrap_or(0);
    if !(1..=500).contains(&limit) || offset < 0 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_pagination",
            "Limit must be between 1 and 500 and offset cannot be negative",
        ));
    }
    if let Some(status) = query.status.as_deref() {
        if ![
            "draft",
            "active",
            "under_maintenance",
            "disposed",
            "written_off",
        ]
        .contains(&status)
        {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_status",
                "Asset status filter is invalid",
            ));
        }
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
    if let (Some(branch_id), Some(allowed)) = (query.branch_id, branches.as_ref()) {
        if !allowed.contains(&branch_id) {
            return Err(error(
                StatusCode::FORBIDDEN,
                "branch_access_denied",
                "You are not assigned to the requested branch",
            ));
        }
    }
    let rows = sqlx::query(
        "SELECT a.id, a.asset_code, a.name, c.name AS category_name, b.name AS branch_name,
                a.status, a.acquisition_date, a.transaction_currency,
                a.original_cost,
                LEAST(COALESCE(dep.accumulated, 0), a.original_cost - a.residual_value)::NUMERIC(20,4) AS accumulated_depreciation,
                CASE WHEN d.id IS NOT NULL THEN 0::NUMERIC(20,4)
                     ELSE GREATEST(a.original_cost - COALESCE(dep.accumulated, 0), a.residual_value)::NUMERIC(20,4)
                END AS net_book_value,
                (d.id IS NOT NULL) AS disposed_as_of_date
         FROM assets a
         JOIN asset_categories c ON c.id = a.category_id
         JOIN branches b ON b.id = a.branch_id
         LEFT JOIN LATERAL (
             SELECT SUM(r.depreciation_amount) AS accumulated
             FROM asset_depreciation_runs r
             JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
             WHERE r.asset_id = a.id AND r.depreciation_period_end <= $1
               AND r.cancelled_at IS NULL
         ) dep ON TRUE
         LEFT JOIN asset_disposals d ON d.asset_id = a.id AND d.status = 'posted'
             AND d.disposal_date <= $1
         WHERE a.acquisition_date <= $1
           AND ($2::UUID[] IS NULL OR a.branch_id = ANY($2))
           AND ($3::UUID IS NULL OR a.branch_id = $3)
           AND ($4::UUID IS NULL OR a.category_id = $4)
           AND ($5::VARCHAR IS NULL OR a.status = $5)
         ORDER BY a.asset_code
         LIMIT $6 OFFSET $7",
    )
    .bind(as_of_date)
    .bind(branches.clone())
    .bind(query.branch_id)
    .bind(query.category_id)
    .bind(query.status.as_deref())
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "fixed asset report query failed");
        error(StatusCode::INTERNAL_SERVER_ERROR, "report_query_failed", "Fixed asset report could not be generated")
    })?;

    // Query parameter order is intentionally explicit in the SQL bindings below.
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::BIGINT FROM assets a
         WHERE a.acquisition_date <= $1
           AND ($2::UUID[] IS NULL OR a.branch_id = ANY($2))
           AND ($3::UUID IS NULL OR a.branch_id = $3)
           AND ($4::UUID IS NULL OR a.category_id = $4)
           AND ($5::VARCHAR IS NULL OR a.status = $5)",
    )
    .bind(as_of_date)
    .bind(branches.clone())
    .bind(query.branch_id)
    .bind(query.category_id)
    .bind(query.status.as_deref())
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "fixed asset report count failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "report_query_failed",
            "Fixed asset report count could not be generated",
        )
    })?;

    let mut items = Vec::with_capacity(rows.len());
    let mut totals: BTreeMap<String, (i64, Decimal, Decimal, Decimal)> = BTreeMap::new();
    for row in rows {
        let currency: String = row
            .get::<String, _>("transaction_currency")
            .trim()
            .to_owned();
        let original_cost: Decimal = row.get("original_cost");
        let accumulated_depreciation: Decimal = row.get("accumulated_depreciation");
        let net_book_value: Decimal = row.get("net_book_value");
        let entry = totals.entry(currency.clone()).or_insert((
            0,
            Decimal::ZERO,
            Decimal::ZERO,
            Decimal::ZERO,
        ));
        entry.0 += 1;
        entry.1 += original_cost;
        entry.2 += accumulated_depreciation;
        entry.3 += net_book_value;
        items.push(AssetReportItem {
            id: row.get("id"),
            asset_code: row.get("asset_code"),
            name: row.get("name"),
            category: row.get("category_name"),
            branch: row.get("branch_name"),
            status: row.get("status"),
            acquisition_date: row.get("acquisition_date"),
            transaction_currency: currency,
            original_cost,
            accumulated_depreciation,
            net_book_value,
            disposed_as_of_date: row.get("disposed_as_of_date"),
        });
    }
    let totals_by_currency = totals
        .into_iter()
        .map(
            |(currency, (asset_count, original_cost, accumulated_depreciation, net_book_value))| {
                CurrencyTotals {
                    currency,
                    asset_count,
                    original_cost,
                    accumulated_depreciation,
                    net_book_value,
                }
            },
        )
        .collect();

    Ok(Json(AssetReportResponse {
        as_of_date,
        items,
        page_totals_by_currency: totals_by_currency,
        total_count: count,
        limit,
        offset,
        valuation_basis: "Transaction-currency book values; only posted depreciation and posted disposals are included. No FX translation or tax depreciation is applied.",
    }))
}
