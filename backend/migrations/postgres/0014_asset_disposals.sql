CREATE TABLE asset_disposals (
    id UUID PRIMARY KEY,
    asset_id UUID NOT NULL REFERENCES assets(id),
    disposal_date DATE NOT NULL,
    proceeds_amount NUMERIC(20,4) NOT NULL CHECK (proceeds_amount >= 0),
    proceeds_account_id UUID REFERENCES gl_accounts(id),
    accumulated_depreciation_amount NUMERIC(20,4) NOT NULL CHECK (accumulated_depreciation_amount >= 0),
    carrying_amount NUMERIC(20,4) NOT NULL CHECK (carrying_amount >= 0),
    gain_amount NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (gain_amount >= 0),
    loss_amount NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (loss_amount >= 0),
    journal_entry_id UUID NOT NULL UNIQUE REFERENCES gl_journal_entries(id),
    reason VARCHAR(500) NOT NULL CHECK (length(btrim(reason)) > 0),
    status VARCHAR(12) NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft','posted','cancelled')),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    posted_by UUID REFERENCES users(id),
    posted_at TIMESTAMPTZ,
    cancelled_by UUID REFERENCES users(id),
    cancelled_at TIMESTAMPTZ,
    cancellation_reason VARCHAR(500),
    CHECK (NOT (gain_amount > 0 AND loss_amount > 0)),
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
    )
);

CREATE UNIQUE INDEX uq_asset_disposals_active_asset
    ON asset_disposals(asset_id) WHERE status IN ('draft','posted');
CREATE INDEX idx_asset_disposals_date ON asset_disposals(disposal_date);

-- Do not allow depreciation journals to be posted after a disposal draft exists.
-- This closes the race between preparing a disposal and posting an older depreciation draft.
CREATE FUNCTION guard_depreciation_post_after_disposal() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    target_asset_id UUID;
BEGIN
    IF NEW.status = 'posted' AND OLD.status = 'draft'
       AND NEW.source_type IN ('asset_depreciation', 'asset_depreciation_batch') THEN
        SELECT r.asset_id INTO target_asset_id
          FROM asset_depreciation_runs r
          JOIN assets a ON a.id = r.asset_id
         WHERE r.journal_entry_id = NEW.id
         FOR UPDATE OF a;
        IF target_asset_id IS NOT NULL AND EXISTS (
            SELECT 1 FROM asset_disposals
             WHERE asset_id = target_asset_id AND status IN ('draft', 'posted')
        ) THEN
            RAISE EXCEPTION 'depreciation cannot be posted after an asset disposal draft exists';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_guard_depreciation_post_after_disposal
BEFORE UPDATE OF status ON gl_journal_entries
FOR EACH ROW EXECUTE FUNCTION guard_depreciation_post_after_disposal();
