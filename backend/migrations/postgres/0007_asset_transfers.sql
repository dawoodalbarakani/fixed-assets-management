CREATE TABLE asset_transfer_events (
    id UUID PRIMARY KEY,
    asset_id UUID NOT NULL REFERENCES assets(id),
    actor_user_id UUID NOT NULL REFERENCES users(id),
    from_branch_id UUID NOT NULL REFERENCES branches(id),
    to_branch_id UUID NOT NULL REFERENCES branches(id),
    effective_date DATE NOT NULL,
    reason VARCHAR(500) NOT NULL,
    asset_version BIGINT NOT NULL CHECK (asset_version > 1),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (from_branch_id <> to_branch_id)
);

CREATE INDEX idx_asset_transfer_events_asset
    ON asset_transfer_events(asset_id, effective_date DESC, created_at DESC);

CREATE FUNCTION prevent_asset_transfer_event_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'asset_transfer_events is append-only';
END;
$$;

CREATE TRIGGER trg_asset_transfer_events_immutable
BEFORE UPDATE OR DELETE ON asset_transfer_events
FOR EACH ROW EXECUTE FUNCTION prevent_asset_transfer_event_mutation();
