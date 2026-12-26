CREATE TABLE asset_depreciation_runs (
    id UUID PRIMARY KEY,
    asset_id UUID NOT NULL REFERENCES assets(id),
    depreciation_period_end DATE NOT NULL,
    depreciation_amount NUMERIC(20,4) NOT NULL CHECK (depreciation_amount > 0),
    journal_entry_id UUID NOT NULL UNIQUE REFERENCES gl_journal_entries(id),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (asset_id, depreciation_period_end)
);

CREATE INDEX idx_asset_depreciation_runs_asset_date
    ON asset_depreciation_runs(asset_id, depreciation_period_end);
