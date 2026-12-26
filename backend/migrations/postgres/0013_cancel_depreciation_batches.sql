ALTER TABLE asset_depreciation_batches
    DROP CONSTRAINT asset_depreciation_batches_status_check,
    ADD CONSTRAINT asset_depreciation_batches_status_check
        CHECK (status IN ('draft', 'posted', 'cancelled'));

ALTER TABLE asset_depreciation_batches
    ADD COLUMN cancelled_by UUID REFERENCES users(id),
    ADD COLUMN cancelled_at TIMESTAMPTZ,
    ADD COLUMN cancellation_reason VARCHAR(500),
    DROP CONSTRAINT asset_depreciation_batches_check,
    ADD CONSTRAINT asset_depreciation_batches_state_check
        CHECK (
            (status = 'draft' AND posted_by IS NULL AND posted_at IS NULL
                AND cancelled_by IS NULL AND cancelled_at IS NULL AND cancellation_reason IS NULL)
            OR
            (status = 'posted' AND posted_by IS NOT NULL AND posted_at IS NOT NULL
                AND cancelled_by IS NULL AND cancelled_at IS NULL AND cancellation_reason IS NULL)
            OR
            (status = 'cancelled' AND posted_by IS NULL AND posted_at IS NULL
                AND cancelled_by IS NOT NULL AND cancelled_at IS NOT NULL
                AND cancellation_reason IS NOT NULL AND length(btrim(cancellation_reason)) > 0)
        );
