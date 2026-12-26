CREATE TABLE asset_lifecycle_events (
    id UUID PRIMARY KEY,
    asset_id UUID NOT NULL REFERENCES assets(id),
    actor_user_id UUID NOT NULL REFERENCES users(id),
    action VARCHAR(40) NOT NULL CHECK (action IN ('activate', 'start_maintenance', 'complete_maintenance')),
    from_status VARCHAR(32) NOT NULL,
    to_status VARCHAR(32) NOT NULL,
    effective_date DATE NOT NULL,
    reason VARCHAR(500) NOT NULL,
    asset_version BIGINT NOT NULL CHECK (asset_version > 1),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_asset_lifecycle_events_asset
    ON asset_lifecycle_events(asset_id, effective_date DESC, created_at DESC);

CREATE FUNCTION prevent_asset_lifecycle_event_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'asset_lifecycle_events is append-only';
END;
$$;

CREATE TRIGGER trg_asset_lifecycle_events_immutable
BEFORE UPDATE OR DELETE ON asset_lifecycle_events
FOR EACH ROW EXECUTE FUNCTION prevent_asset_lifecycle_event_mutation();
