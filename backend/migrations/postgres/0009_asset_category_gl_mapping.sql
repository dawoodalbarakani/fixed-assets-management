-- Category-level posting policy for the financial asset book.
ALTER TABLE gl_accounts
    ADD COLUMN is_contra BOOLEAN NOT NULL DEFAULT FALSE,
    ADD CONSTRAINT chk_gl_contra_asset
        CHECK (NOT is_contra OR account_type = 'asset');

ALTER TABLE asset_categories
    ADD COLUMN asset_account_id UUID REFERENCES gl_accounts(id),
    ADD COLUMN accumulated_depreciation_account_id UUID REFERENCES gl_accounts(id),
    ADD COLUMN depreciation_expense_account_id UUID REFERENCES gl_accounts(id),
    ADD COLUMN disposal_gain_account_id UUID REFERENCES gl_accounts(id),
    ADD COLUMN disposal_loss_account_id UUID REFERENCES gl_accounts(id),
    ADD CONSTRAINT chk_asset_category_gl_mapping_complete CHECK (
        (asset_account_id IS NULL
         AND accumulated_depreciation_account_id IS NULL
         AND depreciation_expense_account_id IS NULL
         AND disposal_gain_account_id IS NULL
         AND disposal_loss_account_id IS NULL)
        OR
        (asset_account_id IS NOT NULL
         AND accumulated_depreciation_account_id IS NOT NULL
         AND depreciation_expense_account_id IS NOT NULL
         AND disposal_gain_account_id IS NOT NULL
         AND disposal_loss_account_id IS NOT NULL)
    ),
    ADD CONSTRAINT chk_asset_category_gl_mapping_distinct CHECK (
        num_nonnulls(asset_account_id, accumulated_depreciation_account_id,
                     depreciation_expense_account_id, disposal_gain_account_id,
                     disposal_loss_account_id) IN (0, 5)
        AND (
            asset_account_id IS NULL OR
            (asset_account_id <> accumulated_depreciation_account_id
             AND asset_account_id <> depreciation_expense_account_id
             AND asset_account_id <> disposal_gain_account_id
             AND asset_account_id <> disposal_loss_account_id
             AND accumulated_depreciation_account_id <> depreciation_expense_account_id
             AND accumulated_depreciation_account_id <> disposal_gain_account_id
             AND accumulated_depreciation_account_id <> disposal_loss_account_id
             AND depreciation_expense_account_id <> disposal_gain_account_id
             AND depreciation_expense_account_id <> disposal_loss_account_id
             AND disposal_gain_account_id <> disposal_loss_account_id)
        )
    );

CREATE FUNCTION validate_asset_category_gl_mapping() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.asset_account_id IS NULL THEN
        RETURN NEW;
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM gl_accounts
        WHERE id = NEW.asset_account_id AND account_type = 'asset'
          AND is_contra = FALSE AND is_active = TRUE
    ) THEN
        RAISE EXCEPTION 'asset posting account must be an active non-contra asset account';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM gl_accounts
        WHERE id = NEW.accumulated_depreciation_account_id
          AND account_type = 'asset' AND is_contra = TRUE AND is_active = TRUE
    ) THEN
        RAISE EXCEPTION 'accumulated depreciation account must be an active contra-asset account';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM gl_accounts
        WHERE id = NEW.depreciation_expense_account_id
          AND account_type = 'expense' AND is_active = TRUE
    ) THEN
        RAISE EXCEPTION 'depreciation account must be an active expense account';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM gl_accounts
        WHERE id = NEW.disposal_gain_account_id
          AND account_type = 'revenue' AND is_active = TRUE
    ) THEN
        RAISE EXCEPTION 'disposal gain account must be an active revenue account';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM gl_accounts
        WHERE id = NEW.disposal_loss_account_id
          AND account_type = 'expense' AND is_active = TRUE
    ) THEN
        RAISE EXCEPTION 'disposal loss account must be an active expense account';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_validate_asset_category_gl_mapping
BEFORE INSERT OR UPDATE OF asset_account_id, accumulated_depreciation_account_id,
    depreciation_expense_account_id, disposal_gain_account_id, disposal_loss_account_id
ON asset_categories
FOR EACH ROW EXECUTE FUNCTION validate_asset_category_gl_mapping();
