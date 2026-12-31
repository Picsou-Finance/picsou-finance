-- Bills paid every two months (water, power, some subscriptions) get their own rhythm: until now
-- such a payee was not recognised as regular.
--
-- Kept alone in its own migration on purpose, like V163: PostgreSQL refuses to use a new enum value in
-- the transaction that added it. IF NOT EXISTS keeps the migration replayable if its version number has
-- to change before merge (SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V33__recurring_two_months.sql).
ALTER TYPE recurring_cadence ADD VALUE IF NOT EXISTS 'BIMONTHLY' BEFORE 'QUARTERLY';
