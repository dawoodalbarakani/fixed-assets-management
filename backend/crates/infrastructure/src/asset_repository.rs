//! PostgreSQL implementation of application persistence ports.
use async_trait::async_trait;
use chrono::NaiveDate;
use efam_application::asset_registry::{AssetRepository, RegisterAssetError};
use efam_domain::{Asset, AssetStatus};
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub struct AssetLifecycleTransition {
    pub id: Uuid,
    pub expected_version: i64,
    pub expected_status: AssetStatus,
    pub next_status: AssetStatus,
    pub effective_date: NaiveDate,
    pub reason: String,
    pub actor_user_id: Uuid,
    pub allowed_branches: Option<Vec<Uuid>>,
}

pub struct AssetTransferCommand {
    pub asset_id: Uuid,
    pub expected_version: i64,
    pub from_branch_id: Uuid,
    pub to_branch_id: Uuid,
    pub effective_date: NaiveDate,
    pub reason: String,
    pub actor_user_id: Uuid,
    pub allowed_branches: Option<Vec<Uuid>>,
}

#[derive(Clone)]
pub struct PgAssetRepository {
    pool: PgPool,
}

impl PgAssetRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Admin callers pass None; other callers pass their explicit branch grants.
    pub async fn find_by_id_scoped(
        &self,
        id: Uuid,
        allowed_branches: Option<&[Uuid]>,
    ) -> Result<Option<Asset>, RegisterAssetError> {
        let query = match allowed_branches {
            None => format!("SELECT {ASSET_COLUMNS} FROM assets WHERE id = $1"),
            Some(_) => {
                format!("SELECT {ASSET_COLUMNS} FROM assets WHERE id = $1 AND branch_id = ANY($2)")
            }
        };
        let mut statement = sqlx::query(&query).bind(id);
        if let Some(branches) = allowed_branches {
            statement = statement.bind(branches);
        }
        let row = statement
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)?;
        row.map(map_row).transpose()
    }

    pub async fn transfer_branch_scoped(
        &self,
        transfer: AssetTransferCommand,
    ) -> Result<Asset, RegisterAssetError> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let latest_event_date = sqlx::query_scalar::<_, Option<NaiveDate>>(
            "SELECT MAX(effective_date) FROM (
                SELECT effective_date FROM asset_lifecycle_events WHERE asset_id = $1
                UNION ALL
                SELECT effective_date FROM asset_transfer_events WHERE asset_id = $1
            ) AS asset_events",
        )
        .bind(transfer.asset_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if latest_event_date.is_some_and(|last_date| transfer.effective_date < last_date) {
            return Err(RegisterAssetError::InvalidEffectiveDate);
        }
        let row = sqlx::query(
            r#"UPDATE assets
               SET branch_id = $3, version = version + 1, updated_at = NOW()
               WHERE id = $1
                 AND version = $2
                 AND branch_id = $4
                 AND status NOT IN ('disposed', 'written_off')
                 AND ($5::uuid[] IS NULL OR branch_id = ANY($5))
                 AND EXISTS (
                     SELECT 1 FROM branches
                     WHERE id = $3 AND is_active = TRUE
                 )
               RETURNING id, asset_code, name, category_id, branch_id, acquisition_date,
                         available_for_use_date, original_cost, transaction_currency,
                         residual_value, useful_life_months, status, version"#,
        )
        .bind(transfer.asset_id)
        .bind(transfer.expected_version)
        .bind(transfer.to_branch_id)
        .bind(transfer.from_branch_id)
        .bind(&transfer.allowed_branches)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?
        .ok_or(RegisterAssetError::Conflict)?;

        let updated_asset = map_row(row)?;
        sqlx::query(
            r#"INSERT INTO asset_transfer_events
               (id, asset_id, actor_user_id, from_branch_id, to_branch_id,
                effective_date, reason, asset_version)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8)"#,
        )
        .bind(Uuid::new_v4())
        .bind(transfer.asset_id)
        .bind(transfer.actor_user_id)
        .bind(transfer.from_branch_id)
        .bind(transfer.to_branch_id)
        .bind(transfer.effective_date)
        .bind(transfer.reason.trim())
        .bind(updated_asset.version)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;

        tx.commit().await.map_err(db_error)?;
        Ok(updated_asset)
    }

    pub async fn transition_status_scoped(
        &self,
        transition: AssetLifecycleTransition,
    ) -> Result<Asset, RegisterAssetError> {
        let AssetLifecycleTransition {
            id,
            expected_version,
            expected_status,
            next_status,
            effective_date,
            reason,
            actor_user_id,
            allowed_branches,
        } = transition;
        let action = match (expected_status, next_status) {
            (AssetStatus::Draft, AssetStatus::Active) => "activate",
            (AssetStatus::Active, AssetStatus::UnderMaintenance) => "start_maintenance",
            (AssetStatus::UnderMaintenance, AssetStatus::Active) => "complete_maintenance",
            _ => {
                return Err(RegisterAssetError::Persistence(
                    "unsupported lifecycle transition".to_owned(),
                ));
            }
        };
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let latest_event_date = sqlx::query_scalar::<_, Option<NaiveDate>>(
            "SELECT MAX(effective_date) FROM asset_lifecycle_events WHERE asset_id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if latest_event_date.is_some_and(|last_date| effective_date < last_date) {
            return Err(RegisterAssetError::InvalidEffectiveDate);
        }
        let row = sqlx::query(
            r#"UPDATE assets
               SET status = $3, version = version + 1, updated_at = NOW()
               WHERE id = $1
                 AND version = $2
                 AND status = $4
                 AND ($5::uuid[] IS NULL OR branch_id = ANY($5))
               RETURNING id, asset_code, name, category_id, branch_id, acquisition_date,
                         available_for_use_date, original_cost, transaction_currency,
                         residual_value, useful_life_months, status, version"#,
        )
        .bind(id)
        .bind(expected_version)
        .bind(status_to_db(next_status))
        .bind(status_to_db(expected_status))
        .bind(allowed_branches)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?
        .ok_or(RegisterAssetError::Conflict)?;

        let updated_asset = map_row(row)?;
        sqlx::query(
            r#"INSERT INTO asset_lifecycle_events
               (id, asset_id, actor_user_id, action, from_status, to_status,
                effective_date, reason, asset_version)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
        )
        .bind(Uuid::new_v4())
        .bind(id)
        .bind(actor_user_id)
        .bind(action)
        .bind(status_to_db(expected_status))
        .bind(status_to_db(next_status))
        .bind(effective_date)
        .bind(reason.trim())
        .bind(updated_asset.version)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;

        tx.commit().await.map_err(db_error)?;
        Ok(updated_asset)
    }

    pub async fn list_scoped(
        &self,
        limit: i64,
        offset: i64,
        allowed_branches: Option<&[Uuid]>,
    ) -> Result<Vec<Asset>, RegisterAssetError> {
        let query = match allowed_branches {
            None => format!(
                "SELECT {ASSET_COLUMNS} FROM assets ORDER BY asset_code, id LIMIT $1 OFFSET $2"
            ),
            Some(_) => format!(
                "SELECT {ASSET_COLUMNS} FROM assets WHERE branch_id = ANY($3) ORDER BY asset_code, id LIMIT $1 OFFSET $2"
            ),
        };
        let mut statement = sqlx::query(&query).bind(limit).bind(offset);
        if let Some(branches) = allowed_branches {
            statement = statement.bind(branches);
        }
        let rows = statement.fetch_all(&self.pool).await.map_err(db_error)?;
        rows.into_iter().map(map_row).collect()
    }
}

fn status_to_db(status: AssetStatus) -> &'static str {
    match status {
        AssetStatus::Draft => "draft",
        AssetStatus::Active => "active",
        AssetStatus::UnderMaintenance => "under_maintenance",
        AssetStatus::Disposed => "disposed",
        AssetStatus::WrittenOff => "written_off",
    }
}

fn status_from_db(value: &str) -> Result<AssetStatus, RegisterAssetError> {
    match value {
        "draft" => Ok(AssetStatus::Draft),
        "active" => Ok(AssetStatus::Active),
        "under_maintenance" => Ok(AssetStatus::UnderMaintenance),
        "disposed" => Ok(AssetStatus::Disposed),
        "written_off" => Ok(AssetStatus::WrittenOff),
        other => Err(RegisterAssetError::Persistence(format!(
            "unknown asset status: {other}"
        ))),
    }
}

fn map_row(row: sqlx::postgres::PgRow) -> Result<Asset, RegisterAssetError> {
    let status: String = row.try_get("status").map_err(db_error)?;
    let useful_life: i32 = row.try_get("useful_life_months").map_err(db_error)?;
    Ok(Asset {
        id: row.try_get("id").map_err(db_error)?,
        asset_code: row.try_get("asset_code").map_err(db_error)?,
        name: row.try_get("name").map_err(db_error)?,
        category_id: row.try_get("category_id").map_err(db_error)?,
        branch_id: row.try_get("branch_id").map_err(db_error)?,
        acquisition_date: row.try_get("acquisition_date").map_err(db_error)?,
        available_for_use_date: row.try_get("available_for_use_date").map_err(db_error)?,
        original_cost: row.try_get("original_cost").map_err(db_error)?,
        transaction_currency: row.try_get("transaction_currency").map_err(db_error)?,
        residual_value: row.try_get("residual_value").map_err(db_error)?,
        useful_life_months: u32::try_from(useful_life)
            .map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
        status: status_from_db(&status)?,
        version: row.try_get("version").map_err(db_error)?,
    })
}

fn db_error(error: sqlx::Error) -> RegisterAssetError {
    RegisterAssetError::Persistence(error.to_string())
}

const ASSET_COLUMNS: &str = "id, asset_code, name, category_id, branch_id, acquisition_date, available_for_use_date, original_cost, transaction_currency, residual_value, useful_life_months, status, version";

#[async_trait]
impl AssetRepository for PgAssetRepository {
    async fn save(&self, asset: &Asset) -> Result<(), RegisterAssetError> {
        let useful_life = i32::try_from(asset.useful_life_months)
            .map_err(|e| RegisterAssetError::Persistence(e.to_string()))?;
        let result = sqlx::query(
            r#"INSERT INTO assets
               (id, asset_code, name, category_id, branch_id, acquisition_date,
                available_for_use_date, original_cost, transaction_currency,
                residual_value, useful_life_months, status, version)
               SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13
               WHERE EXISTS (SELECT 1 FROM asset_categories WHERE id = $4 AND is_active = TRUE)
                 AND EXISTS (SELECT 1 FROM branches WHERE id = $5 AND is_active = TRUE)"#,
        )
        .bind(asset.id)
        .bind(&asset.asset_code)
        .bind(&asset.name)
        .bind(asset.category_id)
        .bind(asset.branch_id)
        .bind(asset.acquisition_date)
        .bind(asset.available_for_use_date)
        .bind(asset.original_cost)
        .bind(&asset.transaction_currency)
        .bind(asset.residual_value)
        .bind(useful_life)
        .bind(status_to_db(asset.status))
        .bind(asset.version)
        .execute(&self.pool)
        .await;

        match result {
            Ok(query_result) if query_result.rows_affected() == 0 => {
                Err(RegisterAssetError::NotFound)
            }
            Ok(_) => Ok(()),
            Err(error) => {
                if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("23505") {
                    Err(RegisterAssetError::DuplicateCode)
                } else {
                    Err(RegisterAssetError::Persistence(error.to_string()))
                }
            }
        }
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Asset>, RegisterAssetError> {
        self.find_by_id_scoped(id, None).await
    }

    async fn list(&self, limit: i64, offset: i64) -> Result<Vec<Asset>, RegisterAssetError> {
        self.list_scoped(limit, offset, None).await
    }
}
