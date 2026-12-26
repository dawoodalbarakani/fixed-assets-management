-- General ledger foundation. Monetary values use fixed-precision decimals.
CREATE TABLE gl_accounts (
    id UUID PRIMARY KEY,
    code VARCHAR(30) NOT NULL UNIQUE,
    name VARCHAR(160) NOT NULL,
    account_type VARCHAR(20) NOT NULL
        CHECK (account_type IN ('asset','liability','equity','revenue','expense')),
    parent_account_id UUID REFERENCES gl_accounts(id),
    is_control_account BOOLEAN NOT NULL DEFAULT FALSE,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (parent_account_id IS NULL OR parent_account_id <> id)
);

CREATE INDEX idx_gl_accounts_parent ON gl_accounts(parent_account_id);

CREATE TABLE gl_fiscal_periods (
    id UUID PRIMARY KEY,
    code VARCHAR(20) NOT NULL UNIQUE,
    name VARCHAR(100) NOT NULL,
    start_date DATE NOT NULL,
    end_date DATE NOT NULL,
    status VARCHAR(12) NOT NULL DEFAULT 'open'
        CHECK (status IN ('open','closed')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (end_date >= start_date),
    EXCLUDE USING gist (daterange(start_date, end_date, '[]') WITH &&)
);

CREATE TABLE gl_journal_entries (
    id UUID PRIMARY KEY,
    journal_number BIGINT GENERATED ALWAYS AS IDENTITY UNIQUE,
    reference VARCHAR(80) NOT NULL,
    description VARCHAR(500) NOT NULL,
    journal_date DATE NOT NULL,
    fiscal_period_id UUID NOT NULL REFERENCES gl_fiscal_periods(id),
    currency CHAR(3) NOT NULL,
    status VARCHAR(12) NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft','posted','reversed')),
    source_type VARCHAR(40),
    source_id UUID,
    reversal_of UUID UNIQUE REFERENCES gl_journal_entries(id),
    created_by UUID NOT NULL REFERENCES users(id),
    posted_by UUID REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    posted_at TIMESTAMPTZ,
    CHECK ((status = 'draft' AND posted_at IS NULL AND posted_by IS NULL)
        OR (status IN ('posted','reversed') AND posted_at IS NOT NULL AND posted_by IS NOT NULL)),
    CHECK (reversal_of IS NULL OR reversal_of <> id)
);

CREATE INDEX idx_gl_journal_date ON gl_journal_entries(journal_date, journal_number);
CREATE INDEX idx_gl_journal_source ON gl_journal_entries(source_type, source_id);

CREATE TABLE gl_journal_lines (
    id UUID PRIMARY KEY,
    journal_entry_id UUID NOT NULL REFERENCES gl_journal_entries(id),
    line_number INTEGER NOT NULL CHECK (line_number > 0),
    account_id UUID NOT NULL REFERENCES gl_accounts(id),
    description VARCHAR(250),
    debit NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (debit >= 0),
    credit NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (credit >= 0),
    currency CHAR(3) NOT NULL,
    transaction_debit NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (transaction_debit >= 0),
    transaction_credit NUMERIC(20,4) NOT NULL DEFAULT 0 CHECK (transaction_credit >= 0),
    exchange_rate NUMERIC(20,8) NOT NULL CHECK (exchange_rate > 0),
    UNIQUE (journal_entry_id, line_number),
    CHECK ((debit > 0 AND credit = 0) OR (credit > 0 AND debit = 0)),
    CHECK ((transaction_debit > 0 AND transaction_credit = 0)
        OR (transaction_credit > 0 AND transaction_debit = 0))
);

CREATE INDEX idx_gl_journal_lines_account ON gl_journal_lines(account_id, journal_entry_id);

CREATE FUNCTION guard_gl_journal_entry_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.status <> 'draft' THEN
        RAISE EXCEPTION 'posted or reversed journal entries are immutable';
    END IF;
    IF TG_OP = 'UPDATE' AND (
        NEW.id <> OLD.id OR NEW.journal_number <> OLD.journal_number
        OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at
    ) THEN
        RAISE EXCEPTION 'journal identity fields are immutable';
    END IF;
    IF TG_OP = 'DELETE' AND OLD.status <> 'draft' THEN
        RAISE EXCEPTION 'only draft journal entries may be deleted';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_gl_journal_entry_guard
BEFORE UPDATE OR DELETE ON gl_journal_entries
FOR EACH ROW EXECUTE FUNCTION guard_gl_journal_entry_mutation();

CREATE FUNCTION guard_gl_journal_line_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    parent_status VARCHAR(12);
    entry_id UUID;
BEGIN
    entry_id := CASE WHEN TG_OP = 'DELETE' THEN OLD.journal_entry_id ELSE NEW.journal_entry_id END;
    SELECT status INTO parent_status FROM gl_journal_entries WHERE id = entry_id FOR UPDATE;
    IF parent_status IS DISTINCT FROM 'draft' THEN
        RAISE EXCEPTION 'lines of posted or missing journal entries cannot be changed';
    END IF;
    IF TG_OP = 'UPDATE' AND OLD.journal_entry_id <> NEW.journal_entry_id THEN
        RAISE EXCEPTION 'journal lines cannot be moved between entries';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_gl_journal_line_guard
BEFORE INSERT OR UPDATE OR DELETE ON gl_journal_lines
FOR EACH ROW EXECUTE FUNCTION guard_gl_journal_line_mutation();

CREATE FUNCTION post_gl_journal_entry(p_entry_id UUID, p_actor_id UUID)
RETURNS VOID
LANGUAGE plpgsql AS $$
DECLARE
    entry_row gl_journal_entries%ROWTYPE;
    line_count BIGINT;
    debit_total NUMERIC(20,4);
    credit_total NUMERIC(20,4);
    period_status VARCHAR(12);
BEGIN
    SELECT * INTO entry_row FROM gl_journal_entries WHERE id = p_entry_id FOR UPDATE;
    IF NOT FOUND OR entry_row.status <> 'draft' THEN
        RAISE EXCEPTION 'journal entry does not exist or is not draft';
    END IF;
    SELECT status INTO period_status FROM gl_fiscal_periods
      WHERE id = entry_row.fiscal_period_id FOR UPDATE;
    IF period_status IS DISTINCT FROM 'open' THEN
        RAISE EXCEPTION 'fiscal period is closed or missing';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM gl_fiscal_periods
         WHERE id = entry_row.fiscal_period_id
           AND entry_row.journal_date BETWEEN start_date AND end_date
    ) THEN
        RAISE EXCEPTION 'journal date is outside fiscal period';
    END IF;
    SELECT COUNT(*), COALESCE(SUM(debit),0), COALESCE(SUM(credit),0)
      INTO line_count, debit_total, credit_total
      FROM gl_journal_lines WHERE journal_entry_id = p_entry_id;
    IF line_count < 2 OR debit_total <= 0 OR debit_total <> credit_total THEN
        RAISE EXCEPTION 'journal entry must contain at least two balanced lines';
    END IF;
    IF EXISTS (
        SELECT 1 FROM gl_journal_lines l
        JOIN gl_accounts a ON a.id = l.account_id
        WHERE l.journal_entry_id = p_entry_id AND a.is_active = FALSE
    ) THEN
        RAISE EXCEPTION 'inactive accounts cannot be posted';
    END IF;
    IF EXISTS (
        SELECT 1 FROM gl_journal_lines l
        WHERE l.journal_entry_id = p_entry_id
          AND (
              l.debit <> ROUND(l.transaction_debit * l.exchange_rate, 4)
              OR l.credit <> ROUND(l.transaction_credit * l.exchange_rate, 4)
          )
    ) THEN
        RAISE EXCEPTION 'functional amounts do not reconcile to transaction amounts and exchange rates';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM users WHERE id = p_actor_id AND is_active = TRUE) THEN
        RAISE EXCEPTION 'active posting user is required';
    END IF;
    UPDATE gl_journal_entries
       SET status = 'posted', posted_by = p_actor_id, posted_at = NOW()
     WHERE id = p_entry_id;
END;
$$;
