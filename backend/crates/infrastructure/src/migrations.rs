//! Versioned PostgreSQL migrations.
use sqlx::{migrate::Migrator, PgPool};

// The migration directory is shared at backend/migrations/postgres.
static POSTGRES_MIGRATOR: Migrator = sqlx::migrate!("../../migrations/postgres");

pub async fn run_postgres_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    POSTGRES_MIGRATOR.run(pool).await
}
