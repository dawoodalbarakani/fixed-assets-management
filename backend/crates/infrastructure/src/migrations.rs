//! Versioned PostgreSQL migrations.
use sqlx::{migrate::Migrator, PgPool};

static POSTGRES_MIGRATOR: Migrator = sqlx::migrate!("./migrations/postgres");

pub async fn run_postgres_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    POSTGRES_MIGRATOR.run(pool).await
}
