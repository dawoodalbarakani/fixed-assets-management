//! Core fixed-asset invariants. This crate has no HTTP or database dependencies.
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetStatus {
    Draft,
    Active,
    UnderMaintenance,
    Disposed,
    WrittenOff,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetValidationError {
    EmptyCode,
    EmptyName,
    EmptyCurrency,
    NonPositiveCost,
    NegativeResidualValue,
    ResidualValueNotBelowCost,
    ZeroUsefulLife,
    AvailableBeforeAcquisition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub id: Uuid,
    pub asset_code: String,
    pub name: String,
    pub category_id: Uuid,
    pub branch_id: Uuid,
    pub acquisition_date: NaiveDate,
    pub available_for_use_date: NaiveDate,
    pub original_cost: Decimal,
    pub transaction_currency: String,
    pub residual_value: Decimal,
    pub useful_life_months: u32,
    pub status: AssetStatus,
    pub version: i64,
}

pub struct RegisterAsset {
    pub asset_code: String,
    pub name: String,
    pub category_id: Uuid,
    pub branch_id: Uuid,
    pub acquisition_date: NaiveDate,
    pub available_for_use_date: NaiveDate,
    pub original_cost: Decimal,
    pub transaction_currency: String,
    pub residual_value: Decimal,
    pub useful_life_months: u32,
}

impl Asset {
    pub fn register(input: RegisterAsset) -> Result<Self, AssetValidationError> {
        let asset_code = input.asset_code.trim().to_owned();
        let name = input.name.trim().to_owned();
        let currency = input.transaction_currency.trim().to_ascii_uppercase();
        if asset_code.is_empty() {
            return Err(AssetValidationError::EmptyCode);
        }
        if name.is_empty() {
            return Err(AssetValidationError::EmptyName);
        }
        if currency.is_empty() {
            return Err(AssetValidationError::EmptyCurrency);
        }
        if input.original_cost <= Decimal::ZERO {
            return Err(AssetValidationError::NonPositiveCost);
        }
        if input.residual_value < Decimal::ZERO {
            return Err(AssetValidationError::NegativeResidualValue);
        }
        if input.residual_value >= input.original_cost {
            return Err(AssetValidationError::ResidualValueNotBelowCost);
        }
        if input.useful_life_months == 0 {
            return Err(AssetValidationError::ZeroUsefulLife);
        }
        if input.available_for_use_date < input.acquisition_date {
            return Err(AssetValidationError::AvailableBeforeAcquisition);
        }
        Ok(Self {
            id: Uuid::new_v4(),
            asset_code,
            name,
            category_id: input.category_id,
            branch_id: input.branch_id,
            acquisition_date: input.acquisition_date,
            available_for_use_date: input.available_for_use_date,
            original_cost: input.original_cost,
            transaction_currency: currency,
            residual_value: input.residual_value,
            useful_life_months: input.useful_life_months,
            status: AssetStatus::Draft,
            version: 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn valid_input() -> RegisterAsset {
        RegisterAsset {
            asset_code: " FA-0001 ".into(),
            name: " Office Laptop ".into(),
            category_id: Uuid::nil(),
            branch_id: Uuid::nil(),
            acquisition_date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            available_for_use_date: NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(),
            original_cost: Decimal::from_str("1000.00").unwrap(),
            transaction_currency: " yer ".into(),
            residual_value: Decimal::from_str("100.00").unwrap(),
            useful_life_months: 48,
        }
    }

    #[test]
    fn registers_asset_with_normalized_values_and_draft_status() {
        let asset = Asset::register(valid_input()).unwrap();
        assert_eq!(asset.asset_code, "FA-0001");
        assert_eq!(asset.name, "Office Laptop");
        assert_eq!(asset.transaction_currency, "YER");
        assert_eq!(asset.status, AssetStatus::Draft);
        assert_eq!(asset.version, 1);
    }

    #[test]
    fn rejects_non_positive_cost() {
        let mut input = valid_input();
        input.original_cost = Decimal::ZERO;
        assert_eq!(
            Asset::register(input).unwrap_err(),
            AssetValidationError::NonPositiveCost
        );
    }

    #[test]
    fn rejects_residual_value_equal_to_cost() {
        let mut input = valid_input();
        input.residual_value = input.original_cost;
        assert_eq!(
            Asset::register(input).unwrap_err(),
            AssetValidationError::ResidualValueNotBelowCost
        );
    }

    #[test]
    fn rejects_available_for_use_date_before_acquisition() {
        let mut input = valid_input();
        input.available_for_use_date = NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
        assert_eq!(
            Asset::register(input).unwrap_err(),
            AssetValidationError::AvailableBeforeAcquisition
        );
    }
}
