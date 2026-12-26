use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use efam_domain::ledger::{JournalDraft, JournalLine};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::{AppState, auth::Claims};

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
    if claims.role == "admin" || claims.role == "accountant" {
        Ok(())
    } else {
        Err(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "An administrator or accountant role is required",
        ))
    }
}

fn require_admin(claims: &Claims) -> Result<(), (StatusCode, Json<ApiError>)> {
    if claims.role == "admin" {
        Ok(())
    } else {
        Err(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Administrator role is required",
        ))
    }
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/gl/accounts", get(list_accounts))
        .route("/api/v1/admin/gl/accounts", post(create_account))
        .route("/api/v1/gl/fiscal-periods", get(list_periods))
        .route("/api/v1/admin/gl/fiscal-periods", post(create_period))
        .route("/api/v1/gl/journals", post(create_journal))
        .route("/api/v1/gl/journals/{id}/post", post(post_journal))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountRequest {
    code: String,
    name: String,
    account_type: String,
    parent_account_id: Option<Uuid>,
    is_control_account: Option<bool>,
}

#[derive(Serialize)]
struct AccountResponse {
    id: Uuid,
    code: String,
    name: String,
    account_type: String,
    parent_account_id: Option<Uuid>,
    is_control_account: bool,
    is_active: bool,
}

async fn list_accounts(
    State(state): State<AppState>,
) -> Result<Json<Vec<AccountResponse>>, (StatusCode, Json<ApiError>)> {
    let rows = sqlx::query(
        "SELECT id, code, name, account_type, parent_account_id, is_control_account, is_active
         FROM gl_accounts ORDER BY code",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "GL account listing failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Accounts could not be loaded",
        )
    })?;
    Ok(Json(
        rows.into_iter()
            .map(|row| AccountResponse {
                id: row.get("id"),
                code: row.get("code"),
                name: row.get("name"),
                account_type: row.get("account_type"),
                parent_account_id: row.get("parent_account_id"),
                is_control_account: row.get("is_control_account"),
                is_active: row.get("is_active"),
            })
            .collect(),
    ))
}

async fn create_account(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<AccountRequest>,
) -> Result<(StatusCode, Json<AccountResponse>), (StatusCode, Json<ApiError>)> {
    require_admin(&claims)?;
    let actor = actor_id(&claims)?;
    let code = input.code.trim().to_ascii_uppercase();
    let name = input.name.trim().to_owned();
    if code.is_empty()
        || code.len() > 30
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        || name.is_empty()
        || name.len() > 160
        || !["asset", "liability", "equity", "revenue", "expense"]
            .contains(&input.account_type.as_str())
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_account",
            "Account code, name or type is invalid",
        ));
    }
    let id = Uuid::new_v4();
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "GL account transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Account could not be created",
        )
    })?;
    sqlx::query(
        "INSERT INTO gl_accounts (id, code, name, account_type, parent_account_id, is_control_account)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(&code)
    .bind(&name)
    .bind(&input.account_type)
    .bind(input.parent_account_id)
    .bind(input.is_control_account.unwrap_or(false))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("23505") {
            error(StatusCode::CONFLICT, "duplicate_account_code", "Account code already exists")
        } else {
            tracing::error!(%e, "GL account insert failed");
            error(StatusCode::BAD_REQUEST, "invalid_account_reference", "Account parent is invalid or account could not be created")
        }
    })?;
    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'gl.account.created','gl_account',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(id)
    .bind(serde_json::json!({"code": code, "name": name, "account_type": input.account_type}))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "GL account audit insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Account audit could not be recorded",
        )
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "GL account transaction commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Account could not be created",
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(AccountResponse {
            id,
            code,
            name,
            account_type: input.account_type,
            parent_account_id: input.parent_account_id,
            is_control_account: input.is_control_account.unwrap_or(false),
            is_active: true,
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PeriodRequest {
    code: String,
    name: String,
    start_date: chrono::NaiveDate,
    end_date: chrono::NaiveDate,
}

#[derive(Serialize)]
struct PeriodResponse {
    id: Uuid,
    code: String,
    name: String,
    start_date: chrono::NaiveDate,
    end_date: chrono::NaiveDate,
    status: String,
}

async fn list_periods(
    State(state): State<AppState>,
) -> Result<Json<Vec<PeriodResponse>>, (StatusCode, Json<ApiError>)> {
    let rows = sqlx::query(
        "SELECT id, code, name, start_date, end_date, status
         FROM gl_fiscal_periods ORDER BY start_date DESC",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "fiscal period listing failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Fiscal periods could not be loaded",
        )
    })?;
    Ok(Json(
        rows.into_iter()
            .map(|row| PeriodResponse {
                id: row.get("id"),
                code: row.get("code"),
                name: row.get("name"),
                start_date: row.get("start_date"),
                end_date: row.get("end_date"),
                status: row.get("status"),
            })
            .collect(),
    ))
}

async fn create_period(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<PeriodRequest>,
) -> Result<(StatusCode, Json<PeriodResponse>), (StatusCode, Json<ApiError>)> {
    require_admin(&claims)?;
    let actor = actor_id(&claims)?;
    let code = input.code.trim().to_ascii_uppercase();
    let name = input.name.trim().to_owned();
    if code.is_empty()
        || code.len() > 20
        || name.is_empty()
        || name.len() > 100
        || input.end_date < input.start_date
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_fiscal_period",
            "Fiscal period details or date range are invalid",
        ));
    }
    let id = Uuid::new_v4();
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "fiscal period transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Fiscal period could not be created",
        )
    })?;
    sqlx::query(
        "INSERT INTO gl_fiscal_periods (id, code, name, start_date, end_date)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(&code)
    .bind(&name)
    .bind(input.start_date)
    .bind(input.end_date)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "fiscal period insert failed");
        error(
            StatusCode::CONFLICT,
            "fiscal_period_conflict",
            "Fiscal period code is duplicated or dates overlap",
        )
    })?;
    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'gl.fiscal_period.created','gl_fiscal_period',$3,$4)",
    )
    .bind(Uuid::new_v4()).bind(actor).bind(id)
    .bind(serde_json::json!({"code": code, "start_date": input.start_date, "end_date": input.end_date}))
    .execute(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "fiscal period audit insert failed");
        error(StatusCode::SERVICE_UNAVAILABLE, "audit_failed", "Fiscal period audit could not be recorded")
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "fiscal period transaction commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Fiscal period could not be created",
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(PeriodResponse {
            id,
            code,
            name,
            start_date: input.start_date,
            end_date: input.end_date,
            status: "open".into(),
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalLineRequest {
    account_id: Uuid,
    description: Option<String>,
    debit: Decimal,
    credit: Decimal,
    currency: String,
    transaction_debit: Decimal,
    transaction_credit: Decimal,
    exchange_rate: Decimal,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalRequest {
    reference: String,
    description: String,
    journal_date: chrono::NaiveDate,
    fiscal_period_id: Uuid,
    currency: String,
    lines: Vec<JournalLineRequest>,
}

async fn create_journal(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<JournalRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<ApiError>)> {
    require_accounting_role(&claims)?;
    let actor = actor_id(&claims)?;
    let currency = input.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_currency",
            "Journal currency must be a three-letter ISO code",
        ));
    }
    let draft = JournalDraft {
        reference: input.reference.clone(),
        description: input.description.clone(),
        currency: currency.clone(),
        lines: input
            .lines
            .iter()
            .map(|line| JournalLine {
                account_id: line.account_id,
                description: line.description.clone(),
                debit: line.debit,
                credit: line.credit,
                currency: line.currency.trim().to_ascii_uppercase(),
                transaction_debit: line.transaction_debit,
                transaction_credit: line.transaction_credit,
                exchange_rate: line.exchange_rate,
            })
            .collect(),
    };
    draft.validate().map_err(|validation| {
        let message = match validation {
            efam_domain::ledger::JournalValidationError::EmptyReference => {
                "Journal reference is required"
            }
            efam_domain::ledger::JournalValidationError::EmptyDescription => {
                "Journal description is required"
            }
            efam_domain::ledger::JournalValidationError::TooManyLines => {
                "A journal may contain at most 500 lines"
            }
            efam_domain::ledger::JournalValidationError::TooFewLines => {
                "A journal requires at least two lines"
            }
            efam_domain::ledger::JournalValidationError::InvalidCurrency => {
                "Line currency must be a three-letter uppercase ISO code"
            }
            efam_domain::ledger::JournalValidationError::NegativeAmount => {
                "Amounts must be non-negative and exchange rate positive"
            }
            efam_domain::ledger::JournalValidationError::BothDebitAndCredit => {
                "A line cannot contain both debit and credit"
            }
            efam_domain::ledger::JournalValidationError::ZeroLine => {
                "Each line must contain exactly one positive transaction and functional amount"
            }
            efam_domain::ledger::JournalValidationError::Unbalanced => {
                "Journal debits and credits must balance"
            }
            efam_domain::ledger::JournalValidationError::DuplicateAccountLine => {
                "Duplicate account lines are not allowed"
            }
        };
        error(StatusCode::BAD_REQUEST, "invalid_journal", message)
    })?;
    let id = Uuid::new_v4();
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "journal transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Journal could not be created",
        )
    })?;
    let period = sqlx::query(
        "SELECT status, (journal_date BETWEEN start_date AND end_date) AS date_valid
         FROM gl_fiscal_periods WHERE id = $1",
    )
    .bind(input.fiscal_period_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "fiscal period validation failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Fiscal period could not be checked",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_fiscal_period",
            "Fiscal period does not exist",
        )
    })?;
    if period.get::<String, _>("status") != "open" || !period.get::<bool, _>("date_valid") {
        return Err(error(
            StatusCode::CONFLICT,
            "fiscal_period_unavailable",
            "Journal date must fall within an open fiscal period",
        ));
    }
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, created_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(id)
    .bind(input.reference.trim())
    .bind(input.description.trim())
    .bind(input.journal_date)
    .bind(input.fiscal_period_id)
    .bind(currency)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "journal header insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Journal could not be created",
        )
    })?;
    for (index, line) in draft.lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO gl_journal_lines
             (id, journal_entry_id, line_number, account_id, description, debit, credit,
              currency, transaction_debit, transaction_credit, exchange_rate)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(Uuid::new_v4())
        .bind(id)
        .bind(i32::try_from(index + 1).unwrap_or(501))
        .bind(line.account_id)
        .bind(&line.description)
        .bind(line.debit)
        .bind(line.credit)
        .bind(&line.currency)
        .bind(line.transaction_debit)
        .bind(line.transaction_credit)
        .bind(line.exchange_rate)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "journal line insert failed");
            error(
                StatusCode::BAD_REQUEST,
                "invalid_journal_line",
                "A journal line references an invalid account or amount",
            )
        })?;
    }
    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'gl.journal.created','gl_journal_entry',$3,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(id)
    .bind(serde_json::json!({"reference": input.reference, "line_count": draft.lines.len()}))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "journal audit insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Journal audit could not be recorded",
        )
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "journal transaction commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Journal could not be created",
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({"id": id, "status": "draft"})),
    ))
}

async fn post_journal(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    require_accounting_role(&claims)?;
    let actor = actor_id(&claims)?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "journal posting transaction start failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Journal could not be posted",
        )
    })?;
    sqlx::query("SELECT post_gl_journal_entry($1, $2)")
        .bind(id).bind(actor)
        .execute(&mut *tx).await.map_err(|e| {
            tracing::warn!(%e, journal_id = %id, "journal posting rejected");
            error(StatusCode::CONFLICT, "journal_posting_rejected", "Journal is unbalanced, its period is closed, an account is inactive, or it is already posted")
        })?;
    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'gl.journal.posted','gl_journal_entry',$3,'{}'::jsonb)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "journal posting audit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Journal posting audit could not be recorded",
        )
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "journal posting commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Journal could not be posted",
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}
