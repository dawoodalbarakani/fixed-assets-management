CREATE TABLE asset_depreciation_batches (
    id UUID PRIMARY KEY,
    depreciation_period_end DATE NOT NULL,
    item_count INTEGER NOT NULL CHECK (item_count BETWEEN 1 AND 100),
    total_depreciation_yer NUMERIC(20,4) NOT NULL CHECK (total_depreciation_yer > 0),
    status VARCHAR(12) NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'posted')),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    posted_by UUID REFERENCES users(id),
    posted_at TIMESTAMPTZ,
    CHECK (
        (status = 'draft' AND posted_by IS NULL AND posted_at IS NULL)
        OR (status = 'posted' AND posted_by IS NOT NULL AND posted_at IS NOT NULL)
    )
);

ALTER TABLE asset_depreciation_runs
    ADD COLUMN batch_id UUID REFERENCES asset_depreciation_batches(id);

CREATE INDEX idx_asset_depreciation_runs_batch
    ON asset_depreciation_runs(batch_id)
    WHERE batch_id IS NOT NULL;
