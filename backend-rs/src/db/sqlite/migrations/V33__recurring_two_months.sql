-- Accepts the BIMONTHLY rhythm (PostgreSQL V186__recurring_two_months). SQLite cannot alter a CHECK
-- constraint in place, so recurring_series is rebuilt with the same columns, constraints and indexes,
-- and only 'BIMONTHLY' added to the rhythms.
CREATE TABLE recurring_series_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    member_id INTEGER NOT NULL,
    label TEXT NOT NULL,
    counterparty TEXT,
    expected_amount TEXT NOT NULL,
    cadence TEXT NOT NULL CHECK (cadence IN ('WEEKLY', 'BIWEEKLY', 'MONTHLY', 'BIMONTHLY', 'QUARTERLY', 'YEARLY')),
    next_due_date TEXT,
    last_seen_date TEXT,
    category_id INTEGER,
    status TEXT NOT NULL DEFAULT 'SUGGESTED' CHECK (status IN ('SUGGESTED', 'CONFIRMED', 'IGNORED')),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    confidence TEXT,
    amount_min TEXT,
    amount_max TEXT,
    is_variable INTEGER NOT NULL DEFAULT 0 CHECK (is_variable IN (0, 1)),
    previous_amount TEXT,
    price_changed_at TEXT,
    auto_confirmed INTEGER NOT NULL DEFAULT 0 CHECK (auto_confirmed IN (0, 1)),
    edited INTEGER NOT NULL DEFAULT 0 CHECK (edited IN (0, 1)),
    amount_typed INTEGER NOT NULL DEFAULT 0 CHECK (amount_typed IN (0, 1)),
    due_margin_days INTEGER,
    CONSTRAINT recurring_series_category_id_fkey FOREIGN KEY (category_id) REFERENCES category(id) ON DELETE SET NULL,
    CONSTRAINT recurring_series_member_id_fkey FOREIGN KEY (member_id) REFERENCES family_member(id) ON DELETE CASCADE
);

INSERT INTO recurring_series_new (
    id,
    member_id,
    label,
    counterparty,
    expected_amount,
    cadence,
    next_due_date,
    last_seen_date,
    category_id,
    status,
    created_at,
    updated_at,
    confidence,
    amount_min,
    amount_max,
    is_variable,
    previous_amount,
    price_changed_at,
    auto_confirmed,
    edited,
    amount_typed,
    due_margin_days
)
SELECT
    id,
    member_id,
    label,
    counterparty,
    expected_amount,
    cadence,
    next_due_date,
    last_seen_date,
    category_id,
    status,
    created_at,
    updated_at,
    confidence,
    amount_min,
    amount_max,
    is_variable,
    previous_amount,
    price_changed_at,
    auto_confirmed,
    edited,
    amount_typed,
    due_margin_days
FROM recurring_series;

-- The number of a deleted series is not given again.
INSERT INTO sqlite_sequence (name, seq)
SELECT 'recurring_series_new', seq FROM sqlite_sequence WHERE name = 'recurring_series'
  AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'recurring_series_new');
UPDATE sqlite_sequence
SET seq = max(seq, coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'recurring_series'), 0))
WHERE name = 'recurring_series_new';

DROP TABLE recurring_series;
ALTER TABLE recurring_series_new RENAME TO recurring_series;

CREATE INDEX idx_recurring_member ON recurring_series (member_id);
CREATE UNIQUE INDEX idx_recurring_member_label ON recurring_series (member_id, lower(label));
