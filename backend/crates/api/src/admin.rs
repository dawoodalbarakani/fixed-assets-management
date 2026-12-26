use argon2::{
    Argon2,
    password_hash::{PasswordHasher, SaltString, rand_core::OsRng},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use uuid::Uuid;

use crate::{AppState, auth::Claims};

const ROLES: &[&str] = &["admin", "asset_manager", "accountant", "auditor", "viewer"];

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

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/users", get(list_users).post(create_user))
        .route("/api/v1/admin/audit-events", get(list_audit_events))
        .route(
            "/api/v1/admin/users/{id}",
            axum::routing::patch(update_user),
        )
        .route(
            "/api/v1/admin/users/{id}/password",
            put(reset_user_password),
        )
        .route(
            "/api/v1/admin/users/{id}/branches",
            get(get_user_branches).put(replace_user_branches),
        )
}

pub(crate) async fn require_admin(
    Extension(claims): Extension<Claims>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<axum::response::Response, StatusCode> {
    if claims.role != "admin" {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(request).await)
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

fn valid_role(role: &str) -> bool {
    ROLES.contains(&role)
}

fn normalize_username(value: &str) -> Result<String, (StatusCode, Json<ApiError>)> {
    let username = value.trim().to_ascii_lowercase();
    if !(3..=64).contains(&username.len())
        || !username
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_username",
            "Username must be 3-64 characters using letters, numbers, dot, underscore or hyphen",
        ));
    }
    Ok(username)
}

fn hash_password(password: &str) -> Result<String, (StatusCode, Json<ApiError>)> {
    if password.len() < 12 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "weak_password",
            "Password must contain at least 12 characters",
        ));
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "password_hash_failed",
                "Password could not be secured",
            )
        })
}

async fn audit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    actor: Uuid,
    action: &str,
    target_type: &str,
    target_id: Uuid,
    details: serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(Uuid::new_v4()).bind(actor).bind(action).bind(target_type).bind(target_id).bind(details)
        .execute(&mut **tx).await?;
    Ok(())
}

#[derive(Deserialize)]
struct AuditListQuery {
    target_type: Option<String>,
    target_id: Option<Uuid>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct AuditEventItem {
    id: Uuid,
    actor_user_id: Uuid,
    action: String,
    target_type: String,
    target_id: Uuid,
    details: serde_json::Value,
    created_at: chrono::DateTime<chrono::Utc>,
}

async fn list_audit_events(
    State(state): State<AppState>,
    Query(query): Query<AuditListQuery>,
) -> Result<Json<Vec<AuditEventItem>>, (StatusCode, Json<ApiError>)> {
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    if !(1..=100).contains(&limit) || offset < 0 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_pagination",
            "Limit must be 1-100 and offset must be non-negative",
        ));
    }
    if query
        .target_type
        .as_ref()
        .is_some_and(|value| value.len() > 40)
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_target_type",
            "Target type must not exceed 40 characters",
        ));
    }
    let rows = sqlx::query(
        "SELECT id, actor_user_id, action, target_type, target_id, details, created_at
         FROM audit_events
         WHERE ($1::varchar IS NULL OR target_type = $1)
           AND ($2::uuid IS NULL OR target_id = $2)
         ORDER BY created_at DESC, id DESC
         LIMIT $3 OFFSET $4",
    )
    .bind(query.target_type)
    .bind(query.target_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "audit event listing failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Audit events could not be loaded",
        )
    })?;
    let events = rows
        .into_iter()
        .map(|row| AuditEventItem {
            id: row.get("id"),
            actor_user_id: row.get("actor_user_id"),
            action: row.get("action"),
            target_type: row.get("target_type"),
            target_id: row.get("target_id"),
            details: row.get("details"),
            created_at: row.get("created_at"),
        })
        .collect();
    Ok(Json(events))
}

#[derive(Deserialize)]
struct UserListQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct UserItem {
    id: Uuid,
    username: String,
    role: String,
    is_active: bool,
    created_at: chrono::DateTime<chrono::Utc>,
}

async fn list_users(
    State(state): State<AppState>,
    Query(query): Query<UserListQuery>,
) -> Result<Json<Vec<UserItem>>, (StatusCode, Json<ApiError>)> {
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    if !(1..=100).contains(&limit) || offset < 0 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_pagination",
            "Limit must be 1-100 and offset must be non-negative",
        ));
    }
    let rows = sqlx::query("SELECT id, username, role, is_active, created_at FROM users ORDER BY username LIMIT $1 OFFSET $2")
        .bind(limit).bind(offset).fetch_all(&state.db).await
        .map_err(|e| { tracing::error!(%e, "user listing failed"); error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Users could not be loaded") })?;
    let users = rows
        .into_iter()
        .map(|row| UserItem {
            id: row.get("id"),
            username: row.get("username"),
            role: row.get("role"),
            is_active: row.get("is_active"),
            created_at: row.get("created_at"),
        })
        .collect();
    Ok(Json(users))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateUserRequest {
    username: String,
    password: String,
    role: String,
}

#[derive(Serialize)]
struct CreatedUser {
    id: Uuid,
    username: String,
    role: String,
    is_active: bool,
}

async fn create_user(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<CreatedUser>), (StatusCode, Json<ApiError>)> {
    let actor = actor_id(&claims)?;
    let username = normalize_username(&input.username)?;
    if !valid_role(&input.role) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_role",
            "Role must be one of admin, asset_manager, accountant, auditor or viewer",
        ));
    }
    let password_hash = hash_password(&input.password)?;
    let id = Uuid::new_v4();
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "user creation transaction failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "User could not be created",
        )
    })?;
    sqlx::query("INSERT INTO users (id, username, password_hash, role, is_active) VALUES ($1,$2,$3,$4,TRUE)")
        .bind(id).bind(&username).bind(password_hash).bind(&input.role)
        .execute(&mut *tx).await.map_err(|e| {
            if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("23505") {
                error(StatusCode::CONFLICT, "username_exists", "Username is already in use")
            } else {
                tracing::error!(%e, "user insert failed");
                error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "User could not be created")
            }
        })?;
    audit(
        &mut tx,
        actor,
        "user.created",
        "user",
        id,
        json!({"username": username, "role": input.role}),
    )
    .await
    .map_err(|e| {
        tracing::error!(%e, "audit insert failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "audit_error",
            "User could not be created",
        )
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "user creation commit failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "User could not be created",
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedUser {
            id,
            username,
            role: input.role,
            is_active: true,
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateUserRequest {
    role: Option<String>,
    is_active: Option<bool>,
}

async fn update_user(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateUserRequest>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let actor = actor_id(&claims)?;
    if input.role.is_none() && input.is_active.is_none() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "empty_update",
            "At least one of role or is_active is required",
        ));
    }
    if input.role.as_deref().is_some_and(|role| !valid_role(role)) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_role",
            "Role must be one of admin, asset_manager, accountant, auditor or viewer",
        ));
    }
    if id == actor
        && (input.role.as_deref().is_some_and(|role| role != "admin")
            || input.is_active == Some(false))
    {
        return Err(error(
            StatusCode::CONFLICT,
            "self_lockout",
            "You cannot remove your own administrator access",
        ));
    }

    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "user update transaction failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "User could not be updated",
        )
    })?;
    sqlx::query("SELECT pg_advisory_xact_lock(74190261)")
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "admin lock failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "User could not be updated",
            )
        })?;
    let current = sqlx::query("SELECT role, is_active FROM users WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "user lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "User could not be updated",
            )
        })?
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "User was not found",
            )
        })?;
    let old_role: String = current.get("role");
    let old_active: bool = current.get("is_active");
    let role = input.role.as_deref().unwrap_or(&old_role);
    let active = input.is_active.unwrap_or(old_active);
    if old_role == "admin" && old_active && (role != "admin" || !active) {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users WHERE role = 'admin' AND is_active = TRUE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "active administrator count failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "User could not be updated",
            )
        })?;
        if count <= 1 {
            return Err(error(
                StatusCode::CONFLICT,
                "last_admin",
                "The last active administrator cannot be demoted or disabled",
            ));
        }
    }
    sqlx::query("UPDATE users SET role = $2, is_active = $3, updated_at = NOW() WHERE id = $1")
        .bind(id)
        .bind(role)
        .bind(active)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "user update failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "User could not be updated",
            )
        })?;
    audit(&mut tx, actor, "user.updated", "user", id, json!({"old_role": old_role, "role": role, "old_is_active": old_active, "is_active": active}))
        .await.map_err(|e| { tracing::error!(%e, "audit insert failed"); error(StatusCode::INTERNAL_SERVER_ERROR, "audit_error", "User could not be updated") })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "user update commit failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "User could not be updated",
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResetPasswordRequest {
    password: String,
}

async fn reset_user_password(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(user_id): Path<Uuid>,
    Json(input): Json<ResetPasswordRequest>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let actor = actor_id(&claims)?;
    let password_hash = hash_password(&input.password)?;
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "password reset transaction failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Password could not be reset",
        )
    })?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "password reset user lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "Password could not be reset",
            )
        })?;
    if !exists {
        return Err(error(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "User was not found",
        ));
    }
    sqlx::query("UPDATE users SET password_hash = $2, auth_version = auth_version + 1, updated_at = NOW() WHERE id = $1")
        .bind(user_id)
        .bind(password_hash)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "password hash update failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "Password could not be reset",
            )
        })?;
    audit(
        &mut tx,
        actor,
        "user.password_reset",
        "user",
        user_id,
        json!({"password_changed": true}),
    )
    .await
    .map_err(|e| {
        tracing::error!(%e, "password reset audit failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "audit_error",
            "Password could not be reset",
        )
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "password reset commit failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Password could not be reset",
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_user_branches(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> Result<Json<Vec<BranchGrant>>, (StatusCode, Json<ApiError>)> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(%e, "branch grant user lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "Branch grants could not be loaded",
            )
        })?;
    if !exists {
        return Err(error(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "User was not found",
        ));
    }
    let rows = sqlx::query_scalar::<_, Uuid>(
        "SELECT branch_id FROM user_branch_access WHERE user_id = $1 ORDER BY branch_id",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "branch grants query failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Branch grants could not be loaded",
        )
    })?;
    Ok(Json(
        rows.into_iter()
            .map(|branch_id| BranchGrant { branch_id })
            .collect(),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplaceBranchesRequest {
    branch_ids: Vec<Uuid>,
}

#[derive(Serialize)]
struct BranchGrant {
    branch_id: Uuid,
}

async fn replace_user_branches(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Path(user_id): Path<Uuid>,
    Json(input): Json<ReplaceBranchesRequest>,
) -> Result<Json<Vec<BranchGrant>>, (StatusCode, Json<ApiError>)> {
    let actor = actor_id(&claims)?;
    let expected_count = input.branch_ids.len();
    let mut branch_ids = input.branch_ids;
    branch_ids.sort_unstable();
    branch_ids.dedup();
    if branch_ids.len() != expected_count {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "duplicate_branch",
            "branch_ids must not contain duplicates",
        ));
    }
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "branch grant transaction failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Branch grants could not be updated",
        )
    })?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "target user lookup failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "Branch grants could not be updated",
            )
        })?;
    if !exists {
        return Err(error(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "User was not found",
        ));
    }
    if !branch_ids.is_empty() {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM branches WHERE id = ANY($1) AND is_active = TRUE",
        )
        .bind(&branch_ids)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "branch validation failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "Branch grants could not be updated",
            )
        })?;
        if count != branch_ids.len() as i64 {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_branch",
                "Every branch must exist and be active",
            ));
        }
    }
    sqlx::query("DELETE FROM user_branch_access WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "branch grant deletion failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "Branch grants could not be updated",
            )
        })?;
    for branch_id in &branch_ids {
        sqlx::query(
            "INSERT INTO user_branch_access (user_id, branch_id, granted_by) VALUES ($1,$2,$3)",
        )
        .bind(user_id)
        .bind(branch_id)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "branch grant insert failed");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database_error",
                "Branch grants could not be updated",
            )
        })?;
    }
    audit(
        &mut tx,
        actor,
        "user.branches_replaced",
        "user",
        user_id,
        json!({"branch_ids": branch_ids}),
    )
    .await
    .map_err(|e| {
        tracing::error!(%e, "audit insert failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "audit_error",
            "Branch grants could not be updated",
        )
    })?;
    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "branch grant commit failed");
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Branch grants could not be updated",
        )
    })?;
    Ok(Json(
        branch_ids
            .into_iter()
            .map(|branch_id| BranchGrant { branch_id })
            .collect(),
    ))
}
