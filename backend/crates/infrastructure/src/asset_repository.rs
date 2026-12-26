//! PostgreSQL implementation of application persistence ports.
use async_trait::async_trait;
use efam_application::asset_registry::{AssetRepository, RegisterAssetError};
use efam_domain::{Asset, AssetStatus};
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub struct PgAssetRepository {
    pool: PgPool,
}

impl PgAssetRepository {
    pub fn new(pool: PgPool) -> Self { Self { pool } }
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
        other => Err(RegisterAssetError::Persistence(format!("unknown asset status: {other}"))),
    }
}

#[async_trait]
impl AssetRepository for PgAssetRepository {
    async fn save(&self, asset: &Asset) -> Result<(), RegisterAssetError> {
        let result = sqlx::query(
            r#"INSERT INTO assets
               (id, asset_code, name, category_id, branch_id, acquisition_date,
                available_for_use_date, original_cost, transaction_currency,
                residual_value, useful_life_months, status, version)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)"#,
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
        .bind(asset.useful_life_months as i32)
        .bind(status_to_db(asset.status))
        .bind(asset.version)
        .execute(&self.pool)
        .await;

        result.map(|_| ()).map_err(|error| {
            if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("23505") {
                RegisterAssetError::DuplicateCode
            } else {
                RegisterAssetError::Persistence(error.to_string())
            }
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Asset>, RegisterAssetError> {
        let row = sqlx::query(
            r#"SELECT id, asset_code, name, category_id, branch_id, acquisition_date,
                      available_for_use_date, original_cost, transaction_currency,
                      residual_value, useful_life_months, status, version
               FROM assets WHERE id = $1"#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| RegisterAssetError::Persistence(e.to_string()))?;

        row.map(|row| {
            let status: String = row.try_get("status")
                .map_err(|e| RegisterAssetError::Persistence(e.to_string()))?;
            let useful_life: i32 = row.try_get("useful_life_months")
                .map_err(|e| RegisterAssetError::Persistence(e.to_string()))?;
            Ok(Asset {
                id: row.try_get("id").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                asset_code: row.try_get("asset_code").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                name: row.try_get("name").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                category_id: row.try_get("category_id").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                branch_id: row.try_get("branch_id").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                acquisition_date: row.try_get("acquisition_date").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                available_for_use_date: row.try_get("available_for_use_date").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                original_cost: row.try_get("original_cost").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                transaction_currency: row.try_get("transaction_currency").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                residual_value: row.try_get("residual_value").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                useful_life_months: u32::try_from(useful_life)
                    .map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
                status: status_from_db(&status)?,
                version: row.try_get("version").map_err(|e| RegisterAssetError::Persistence(e.to_string()))?,
            })
        }).transpose()
    }
}
