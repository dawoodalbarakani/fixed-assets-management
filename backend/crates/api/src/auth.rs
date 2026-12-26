use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, header::AUTHORIZATION},
    middleware::Next,
    response::Response,
    routing::post,
};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::AppState;

const TOKEN_LIFETIME_SECONDS: u64 = 8 * 60 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Claims {
    pub(crate) sub: String,
    pub(crate) role: String,
    auth_version: i64,
    exp: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct LoginResponse {
    access_token: String,
    token_type: &'static str,
    expires_in: u64,
    user: AuthenticatedUser,
}

#[derive(Serialize)]
struct AuthenticatedUser {
    id: Uuid,
    username: String,
    role: String,
}

#[derive(Serialize)]
struct AuthError {
    code: &'static str,
    message: &'static str,
}

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api/v1/auth/login", post(login))
}

pub(crate) async fn bootstrap_admin(
    pool: &PgPool,
    username: &str,
    password: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let username = normalize_username(username)
        .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message))?;
    validate_password(password)
        .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message))?;
    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|error| std::io::Error::other(error.to_string()))?
        .to_string();

    sqlx::query(
        r#"INSERT INTO users (id, username, password_hash, role, is_active)
           VALUES ($1, $2, $3, 'admin', TRUE)
           ON CONFLICT (username) DO NOTHING"#,
    )
    .bind(Uuid::new_v4())
    .bind(username)
    .bind(password_hash)
    .execute(pool)
    .await?;

    Ok(())
}

fn normalize_username(value: &str) -> Result<String, &'static str> {
    let username = value.trim().to_ascii_lowercase();
    if !(3..=64).contains(&username.len())
        || !username
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err(
            "username must be 3-64 characters using letters, numbers, dot, underscore or hyphen",
        );
    }
    Ok(username)
}

pub(crate) fn validate_password(password: &str) -> Result<(), &'static str> {
    if password.len() < 12 {
        return Err("password must contain at least 12 characters");
    }
    if password.len() > 1024 {
        return Err("password must not exceed 1024 bytes");
    }
    Ok(())
}

async fn login(
    State(state): State<AppState>,
    Json(input): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, (StatusCode, Json<AuthError>)> {
    let username = normalize_username(&input.username).map_err(|_| {
        auth_error(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Invalid username or password",
        )
    })?;
    if input.password.len() > 1024 {
        return Err(auth_error(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Invalid username or password",
        ));
    }

    let row = sqlx::query_as::<_, (Uuid, String, String, i64)>(
        "SELECT id, password_hash, role, auth_version FROM users WHERE username = $1 AND is_active = TRUE",
    )
    .bind(&username)
    .fetch_optional(&state.db)
    .await
    .map_err(|error| {
        tracing::error!(%error, "user lookup failed during login");
        auth_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "authentication_unavailable",
            "Authentication is temporarily unavailable",
        )
    })?;

    let Some((user_id, stored_hash, role, auth_version)) = row else {
        return Err(auth_error(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Invalid username or password",
        ));
    };

    let parsed_hash = PasswordHash::new(&stored_hash).map_err(|error| {
        tracing::error!(%error, "stored password hash is invalid");
        auth_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "authentication_unavailable",
            "Authentication is temporarily unavailable",
        )
    })?;

    if Argon2::default()
        .verify_password(input.password.as_bytes(), &parsed_hash)
        .is_err()
    {
        return Err(auth_error(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Invalid username or password",
        ));
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| {
            auth_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "authentication_unavailable",
                "Authentication is temporarily unavailable",
            )
        })?
        .as_secs();
    let claims = Claims {
        sub: user_id.to_string(),
        role: role.clone(),
        auth_version,
        exp: (now + TOKEN_LIFETIME_SECONDS) as usize,
    };
    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(state.jwt_secret.as_bytes()),
    )
    .map_err(|error| {
        tracing::error!(%error, "JWT signing failed");
        auth_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "authentication_unavailable",
            "Authentication is temporarily unavailable",
        )
    })?;

    Ok(Json(LoginResponse {
        access_token: token,
        token_type: "Bearer",
        expires_in: TOKEN_LIFETIME_SECONDS,
        user: AuthenticatedUser {
            id: user_id,
            username,
            role,
        },
    }))
}

pub(crate) async fn require_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let token = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let mut claims = decode::<Claims>(
        token,
        &DecodingKey::from_secret(state.jwt_secret.as_bytes()),
        &Validation::default(),
    )
    .map_err(|_| StatusCode::UNAUTHORIZED)?
    .claims;

    let user_id = Uuid::parse_str(&claims.sub).map_err(|_| StatusCode::UNAUTHORIZED)?;
    let current_user = sqlx::query_as::<_, (String, i64)>(
        "SELECT role, auth_version FROM users WHERE id = $1 AND is_active = TRUE",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|error| {
        tracing::error!(%error, "active user validation failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    // Password resets increment auth_version, revoking all previously issued tokens.
    if claims.auth_version != current_user.1 {
        return Err(StatusCode::UNAUTHORIZED);
    }

    // Do not trust the role embedded at login time; role changes take effect immediately.
    claims.role = current_user.0;
    request.extensions_mut().insert(claims);
    Ok(next.run(request).await)
}

fn auth_error(
    status: StatusCode,
    code: &'static str,
    message: &'static str,
) -> (StatusCode, Json<AuthError>) {
    (status, Json(AuthError { code, message }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_are_normalized() {
        assert_eq!(normalize_username("  Admin.User  ").unwrap(), "admin.user");
    }

    #[test]
    fn usernames_reject_spaces_and_short_values() {
        assert!(normalize_username("ab").is_err());
        assert!(normalize_username("bad name").is_err());
    }

    #[test]
    fn passwords_require_twelve_characters_and_have_a_size_limit() {
        assert!(validate_password("short-pass").is_err());
        assert!(validate_password("a-strong-password").is_ok());
        assert!(validate_password(&"x".repeat(1024)).is_ok());
        assert!(validate_password(&"x".repeat(1025)).is_err());
    }
}
