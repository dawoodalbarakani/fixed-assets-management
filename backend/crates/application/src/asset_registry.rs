//! Application ports and use cases. Adapters must enforce branch scope.
use async_trait::async_trait;
use efam_domain::{Asset, AssetValidationError, RegisterAsset};
use uuid::Uuid;

#[derive(Debug)]
pub enum RegisterAssetError {
    Validation(AssetValidationError),
    DuplicateCode,
    NotFound,
    Conflict,
    InvalidEffectiveDate,
    Persistence(String),
}

#[async_trait]
pub trait AssetRepository: Send + Sync {
    async fn save(&self, asset: &Asset) -> Result<(), RegisterAssetError>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Asset>, RegisterAssetError>;
    async fn list(&self, limit: i64, offset: i64) -> Result<Vec<Asset>, RegisterAssetError>;
}

pub struct RegisterAssetUseCase<R> {
    repository: R,
}

impl<R: AssetRepository> RegisterAssetUseCase<R> {
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub async fn execute(&self, input: RegisterAsset) -> Result<Asset, RegisterAssetError> {
        let asset = Asset::register(input).map_err(RegisterAssetError::Validation)?;
        self.repository.save(&asset).await?;
        Ok(asset)
    }
}
