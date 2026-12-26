//! Double-entry accounting primitives shared by the application and adapters.
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountType {
    Asset,
    Liability,
    Equity,
    Revenue,
    Expense,
}

impl AccountType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Liability => "liability",
            Self::Equity => "equity",
            Self::Revenue => "revenue",
            Self::Expense => "expense",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalValidationError {
    EmptyReference,
    EmptyDescription,
    TooManyLines,
    TooFewLines,
    InvalidCurrency,
    NegativeAmount,
    BothDebitAndCredit,
    ZeroLine,
    Unbalanced,
    DuplicateAccountLine,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalLine {
    pub account_id: Uuid,
    pub description: Option<String>,
    pub debit: Decimal,
    pub credit: Decimal,
    pub currency: String,
    pub transaction_debit: Decimal,
    pub transaction_credit: Decimal,
    pub exchange_rate: Decimal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalDraft {
    pub reference: String,
    pub description: String,
    pub currency: String,
    pub lines: Vec<JournalLine>,
}

impl JournalDraft {
    pub fn validate(&self) -> Result<(), JournalValidationError> {
        if self.reference.trim().is_empty() {
            return Err(JournalValidationError::EmptyReference);
        }
        if self.description.trim().is_empty() {
            return Err(JournalValidationError::EmptyDescription);
        }
        if self.lines.len() < 2 {
            return Err(JournalValidationError::TooFewLines);
        }
        if self.lines.len() > 500 {
            return Err(JournalValidationError::TooManyLines);
        }

        let mut debit_total = Decimal::ZERO;
        let mut credit_total = Decimal::ZERO;
        for line in &self.lines {
            if line.currency.len() != 3
                || !line.currency.bytes().all(|byte| byte.is_ascii_uppercase())
            {
                return Err(JournalValidationError::InvalidCurrency);
            }
            if line.debit < Decimal::ZERO
                || line.credit < Decimal::ZERO
                || line.transaction_debit < Decimal::ZERO
                || line.transaction_credit < Decimal::ZERO
                || line.exchange_rate <= Decimal::ZERO
            {
                return Err(JournalValidationError::NegativeAmount);
            }
            if line.debit > Decimal::ZERO && line.credit > Decimal::ZERO {
                return Err(JournalValidationError::BothDebitAndCredit);
            }
            if (line.debit == Decimal::ZERO) == (line.credit == Decimal::ZERO) {
                return Err(JournalValidationError::ZeroLine);
            }
            if (line.transaction_debit > Decimal::ZERO)
                == (line.transaction_credit > Decimal::ZERO)
            {
                return Err(JournalValidationError::ZeroLine);
            }
            debit_total += line.debit;
            credit_total += line.credit;
        }
        if debit_total != credit_total {
            return Err(JournalValidationError::Unbalanced);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(account_id: Uuid, debit: Decimal, credit: Decimal) -> JournalLine {
        JournalLine {
            account_id,
            description: None,
            debit,
            credit,
            currency: "YER".into(),
            transaction_debit: debit,
            transaction_credit: credit,
            exchange_rate: Decimal::ONE,
        }
    }

    fn balanced_draft() -> JournalDraft {
        JournalDraft {
            reference: "OPEN-001".into(),
            description: "Opening journal".into(),
            currency: "YER".into(),
            lines: vec![
                line(Uuid::new_v4(), Decimal::new(1000, 0), Decimal::ZERO),
                line(Uuid::new_v4(), Decimal::ZERO, Decimal::new(1000, 0)),
            ],
        }
    }

    #[test]
    fn accepts_balanced_double_entry_journal() {
        assert_eq!(balanced_draft().validate(), Ok(()));
    }

    #[test]
    fn rejects_unbalanced_journal() {
        let mut draft = balanced_draft();
        draft.lines[0].debit = Decimal::new(999, 0);
        assert_eq!(draft.validate(), Err(JournalValidationError::Unbalanced));
    }

    #[test]
    fn rejects_lines_with_both_debit_and_credit() {
        let mut draft = balanced_draft();
        draft.lines[0].credit = Decimal::ONE;
        assert_eq!(
            draft.validate(),
            Err(JournalValidationError::BothDebitAndCredit)
        );
    }

    #[test]
    fn rejects_non_positive_exchange_rate() {
        let mut draft = balanced_draft();
        draft.lines[0].exchange_rate = Decimal::ZERO;
        assert_eq!(
            draft.validate(),
            Err(JournalValidationError::NegativeAmount)
        );
    }
}
