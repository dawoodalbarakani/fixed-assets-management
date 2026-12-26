-- PostgreSQL reference migration for the Asset Registry foundation.
CREATE TABLE asset_categories (
    id UUID PRIMARY KEY,
    code VARCHAR(40) NOT NULL UNIQUE,
    name VARCHAR(160) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE branches (
    id UUID PRIMARY KEY,
    code VARCHAR(40) NOT NULL UNIQUE,
    name VARCHAR(160) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE assets (
    id UUID PRIMARY KEY,
    asset_code VARCHAR(80) NOT NULL UNIQUE,
    name VARCHAR(240) NOT NULL,
    category_id UUID NOT NULL REFERENCES asset_categories(id),
    branch_id UUID NOT NULL REFERENCES branches(id),
    acquisition_date DATE NOT NULL,
    available_for_use_date DATE NOT NULL,
    original_cost NUMERIC(20, 4) NOT NULL CHECK (original_cost > 0),
    transaction_currency CHAR(3) NOT NULL,
    residual_value NUMERIC(20, 4) NOT NULL DEFAULT 0 CHECK (residual_value >= 0),
    useful_life_months INTEGER NOT NULL CHECK (useful_life_months > 0),
    status VARCHAR(32) NOT NULL CHECK (status IN ('draft', 'active', 'under_maintenance', 'disposed', 'written_off')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (available_for_use_date >= acquisition_date),
    CHECK (residual_value < original_cost)
);

CREATE INDEX idx_assets_branch_status ON assets(branch_id, status);
CREATE INDEX idx_assets_category ON assets(category_id);
CREATE INDEX idx_assets_acquisition_date ON assets(acquisition_date);
