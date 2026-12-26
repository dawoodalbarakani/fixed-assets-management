use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::put,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{AppState, auth::{Claims, validate_password}};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangePasswordRequest {
    current_password: String,
    new_password: String,
}

#[derive(serde::Serialize)]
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
    Router::new().route("/api/v1/auth/password", put(change_password))
}

async fn change_password(
    State(state): State<AppState>,
    Extension(claims): Extension<Claims>,
    Json(input): Json<ChangePasswordRequest>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    if validate_password(&input.new_password).is_err() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_new_password",
            "New password must contain between 12 and 1024 bytes",
        ));
    }
    if input.current_password.is_empty() || input.current_password.len() > 1024 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_current_password",
            "Current password must contain between 1 and 1024 bytes",
        ));
    }
    if input.current_password == input.new_password {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "password_unchanged",
            "New password must differ from the current password",
        ));
    }

    let user_id = Uuid::parse_str(&claims.sub).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "Invalid user identity",
        )
    })?;
    let (stored_hash, auth_version): (String, i64) = sqlx::query_as(
        "SELECT password_hash, auth_version FROM users WHERE id = $1 AND is_active = TRUE",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(%e, "current password lookup failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Password could not be changed",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_identity",
            "User is no longer active",
        )
    })?;

    let parsed_hash = PasswordHash::new(&stored_hash).map_err(|e| {
        tracing::error!(%e, "stored password hash is invalid");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "password_verification_unavailable",
            "Password could not be verified",
        )
    })?;
    if Argon2::default()
        .verify_password(input.current_password.as_bytes(), &parsed_hash)
        .is_err()
    {
        return Err(error(
            StatusCode::UNAUTHORIZED,
            "current_password_invalid",
            "Current password is incorrect",
        ));
    }

    let salt = SaltString::generate(&mut OsRng);
    let new_hash = Argon2::default()
        .hash_password(input.new_password.as_bytes(), &salt)
        .map_err(|e| {
            tracing::error!(%e, "new password hashing failed");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "password_hash_failed",
                "Password could not be secured",
            )
        })?
        .to_string();

    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(%e, "password change transaction failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Password could not be changed",
        )
    })?;
    let updated = sqlx::query(
        "UPDATE users
         SET password_hash = $2, auth_version = auth_version + 1, updated_at = NOW()
         WHERE id = $1 AND auth_version = $3 AND is_active = TRUE",
    )
    .bind(user_id)
    .bind(new_hash)
    .bind(auth_version)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "password change update failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Password could not be changed",
        )
    })?;
    if updated.rows_affected() != 1 {
        return Err(error(
            StatusCode::CONFLICT,
            "password_changed_concurrently",
            "Password changed in another session; authenticate again",
        ));
    }

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'user.password_changed','user',$2,$3)",
    )
    .bind(Uuid::new_v4())
    .bind(user_id)
    .bind(json!({"password_changed": true, "all_sessions_revoked": true}))
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "password change audit insert failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_failed",
            "Password could not be changed",
        )
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!(%e, "password change commit failed");
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_error",
            "Password could not be changed",
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}
