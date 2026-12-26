-- Preserve abandoned depreciation drafts as voided journal records.
-- A cancelled run remains auditable but no longer blocks regeneration for the same period.
ALTER TABLE gl_journal_entries
    DROP CONSTRAINT gl_journal_entries_status_check,
    ADD CONSTRAINT gl_journal_entries_status_check
        CHECK (status IN ('draft', 'posted', 'reversed', 'voided'));

ALTER TABLE gl_journal_entries
    DROP CONSTRAINT gl_journal_entries_check,
    ADD CONSTRAINT gl_journal_entries_check
        CHECK (
            (status IN ('draft', 'voided') AND posted_at IS NULL AND posted_by IS NULL)
            OR (status IN ('posted', 'reversed') AND posted_at IS NOT NULL AND posted_by IS NOT NULL)
        );

ALTER TABLE asset_depreciation_runs
    ADD COLUMN cancelled_at TIMESTAMPTZ,
    ADD COLUMN cancelled_by UUID REFERENCES users(id),
    ADD COLUMN cancellation_reason VARCHAR(500),
    ADD CONSTRAINT asset_depreciation_runs_cancellation_check
        CHECK (
            (cancelled_at IS NULL AND cancelled_by IS NULL AND cancellation_reason IS NULL)
            OR (cancelled_at IS NOT NULL AND cancelled_by IS NOT NULL
                AND cancellation_reason IS NOT NULL AND length(btrim(cancellation_reason)) > 0)
        );

ALTER TABLE asset_depreciation_runs
    DROP CONSTRAINT asset_depreciation_runs_asset_id_depreciation_period_end_key;

CREATE UNIQUE INDEX uq_asset_depreciation_active_period
    ON asset_depreciation_runs(asset_id, depreciation_period_end)
    WHERE cancelled_at IS NULL;
