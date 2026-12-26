//! Core fixed-asset invariants. This crate has no HTTP or database dependencies.
pub mod ledger;
use chrono::{Duration, Months, NaiveDate};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetLifecycleAction {
    Activate,
    StartMaintenance,
    CompleteMaintenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepreciationError {
    InvalidStartDate,
    InvalidRoundingScale,
    InvalidAssetStatus,
    DateOverflow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DepreciationPeriod {
    pub period_number: u32,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub depreciation_amount: Decimal,
    pub accumulated_depreciation: Decimal,
    pub net_book_value: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetTransferError {
    SameBranch,
    TerminalStatus,
    EffectiveDateBeforeAvailable,
    ReasonRequired,
    ReasonTooLong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetTransitionError {
    InvalidTransition,
    EffectiveDateBeforeAvailable,
    ReasonRequired,
    ReasonTooLong,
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
    pub fn straight_line_schedule(
        &self,
        start_date: NaiveDate,
        rounding_scale: u32,
    ) -> Result<Vec<DepreciationPeriod>, DepreciationError> {
        if start_date < self.available_for_use_date {
            return Err(DepreciationError::InvalidStartDate);
        }
        if rounding_scale > 4 {
            return Err(DepreciationError::InvalidRoundingScale);
        }
        if !matches!(
            self.status,
            AssetStatus::Active | AssetStatus::UnderMaintenance
        ) {
            return Err(DepreciationError::InvalidAssetStatus);
        }

        let depreciable_base = self.original_cost - self.residual_value;
        let monthly_raw = depreciable_base / Decimal::from(self.useful_life_months);
        let monthly_amount = monthly_raw.round_dp_with_strategy(
            rounding_scale,
            rust_decimal::RoundingStrategy::MidpointNearestEven,
        );
        let mut remaining = depreciable_base;
        let mut accumulated = Decimal::ZERO;
        let mut schedule = Vec::new();

        for index in 0..self.useful_life_months {
            let next_index = index
                .checked_add(1)
                .ok_or(DepreciationError::DateOverflow)?;
            let period_start = start_date
                .checked_add_months(Months::new(index))
                .ok_or(DepreciationError::DateOverflow)?;
            let next_start = start_date
                .checked_add_months(Months::new(next_index))
                .ok_or(DepreciationError::DateOverflow)?;
            let period_end = next_start
                .checked_sub_signed(Duration::days(1))
                .ok_or(DepreciationError::DateOverflow)?;
            let amount = if next_index == self.useful_life_months {
                remaining
            } else {
                monthly_amount.min(remaining)
            };
            remaining -= amount;
            accumulated += amount;
            schedule.push(DepreciationPeriod {
                period_number: next_index,
                period_start,
                period_end,
                depreciation_amount: amount,
                accumulated_depreciation: accumulated,
                net_book_value: self.original_cost - accumulated,
            });
        }
        Ok(schedule)
    }

    pub fn validate_transfer(
        &self,
        destination_branch_id: Uuid,
        effective_date: NaiveDate,
        reason: &str,
    ) -> Result<(), AssetTransferError> {
        if effective_date < self.available_for_use_date {
            return Err(AssetTransferError::EffectiveDateBeforeAvailable);
        }
        if destination_branch_id == self.branch_id {
            return Err(AssetTransferError::SameBranch);
        }
        if matches!(self.status, AssetStatus::Disposed | AssetStatus::WrittenOff) {
            return Err(AssetTransferError::TerminalStatus);
        }
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(AssetTransferError::ReasonRequired);
        }
        if reason.len() > 500 {
            return Err(AssetTransferError::ReasonTooLong);
        }
        Ok(())
    }

    pub fn transition(
        &self,
        action: AssetLifecycleAction,
        effective_date: NaiveDate,
        reason: &str,
    ) -> Result<AssetStatus, AssetTransitionError> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(AssetTransitionError::ReasonRequired);
        }
        if reason.len() > 500 {
            return Err(AssetTransitionError::ReasonTooLong);
        }
        if effective_date < self.available_for_use_date {
            return Err(AssetTransitionError::EffectiveDateBeforeAvailable);
        }
        match (self.status, action) {
            (AssetStatus::Draft, AssetLifecycleAction::Activate) => Ok(AssetStatus::Active),
            (AssetStatus::Active, AssetLifecycleAction::StartMaintenance) => {
                Ok(AssetStatus::UnderMaintenance)
            }
            (AssetStatus::UnderMaintenance, AssetLifecycleAction::CompleteMaintenance) => {
                Ok(AssetStatus::Active)
            }
            _ => Err(AssetTransitionError::InvalidTransition),
        }
    }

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
    fn allows_draft_asset_activation_after_available_for_use_date() {
        let asset = Asset::register(valid_input()).unwrap();
        assert_eq!(
            asset.transition(
                AssetLifecycleAction::Activate,
                NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(),
                "Initial commissioning",
            ),
            Ok(AssetStatus::Active)
        );
    }

    #[test]
    fn rejects_activation_before_available_for_use_date() {
        let asset = Asset::register(valid_input()).unwrap();
        assert_eq!(
            asset.transition(
                AssetLifecycleAction::Activate,
                NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
                "Initial commissioning",
            ),
            Err(AssetTransitionError::EffectiveDateBeforeAvailable)
        );
    }

    #[test]
    fn allows_maintenance_start_and_completion_only_in_valid_states() {
        let mut asset = Asset::register(valid_input()).unwrap();
        asset.status = AssetStatus::Active;
        assert_eq!(
            asset.transition(
                AssetLifecycleAction::StartMaintenance,
                NaiveDate::from_ymd_opt(2026, 2, 1).unwrap(),
                "Scheduled service",
            ),
            Ok(AssetStatus::UnderMaintenance)
        );
        asset.status = AssetStatus::UnderMaintenance;
        assert_eq!(
            asset.transition(
                AssetLifecycleAction::CompleteMaintenance,
                NaiveDate::from_ymd_opt(2026, 2, 2).unwrap(),
                "Service completed",
            ),
            Ok(AssetStatus::Active)
        );
    }

    #[test]
    fn requires_a_reason_for_lifecycle_changes() {
        let asset = Asset::register(valid_input()).unwrap();
        assert_eq!(
            asset.transition(
                AssetLifecycleAction::Activate,
                NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(),
                "  ",
            ),
            Err(AssetTransitionError::ReasonRequired)
        );
    }

    #[test]
    fn straight_line_schedule_reconciles_to_residual_value() {
        let mut asset = Asset::register(valid_input()).unwrap();
        asset.status = AssetStatus::Active;
        let schedule = asset
            .straight_line_schedule(NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(), 2)
            .unwrap();
        assert_eq!(schedule.len(), 48);
        assert_eq!(
            schedule
                .iter()
                .map(|period| period.depreciation_amount)
                .sum::<Decimal>(),
            Decimal::from_str("900.00").unwrap()
        );
        assert_eq!(
            schedule.last().unwrap().net_book_value,
            Decimal::from_str("100.00").unwrap()
        );
    }

    #[test]
    fn depreciation_schedule_requires_active_asset_and_valid_start_date() {
        let asset = Asset::register(valid_input()).unwrap();
        assert_eq!(
            asset.straight_line_schedule(NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(), 2,),
            Err(DepreciationError::InvalidAssetStatus)
        );
    }

    #[test]
    fn validates_asset_transfer_rules() {
        let asset = Asset::register(valid_input()).unwrap();
        assert_eq!(
            asset.validate_transfer(
                Uuid::nil(),
                NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(),
                "Move to another site",
            ),
            Err(AssetTransferError::SameBranch)
        );
        assert_eq!(
            asset.validate_transfer(
                Uuid::new_v4(),
                NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
                "Move to another site",
            ),
            Err(AssetTransferError::EffectiveDateBeforeAvailable)
        );
        assert_eq!(
            asset.validate_transfer(
                Uuid::new_v4(),
                NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(),
                "  ",
            ),
            Err(AssetTransferError::ReasonRequired)
        );
        let destination = Uuid::new_v4();
        assert_eq!(
            asset.validate_transfer(
                destination,
                NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(),
                "Move to another site",
            ),
            Ok(())
        );
    }

    #[test]
    fn prevents_transfer_of_disposed_assets() {
        let mut asset = Asset::register(valid_input()).unwrap();
        asset.status = AssetStatus::Disposed;
        assert_eq!(
            asset.validate_transfer(
                Uuid::new_v4(),
                NaiveDate::from_ymd_opt(2026, 1, 3).unwrap(),
                "Disposal completed",
            ),
            Err(AssetTransferError::TerminalStatus)
        );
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
