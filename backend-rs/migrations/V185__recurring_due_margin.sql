-- How many days after its due date a recurring payment may still come before it is late, from how much
-- the recent ones moved. NULL until a detection measured it. SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V32__recurring_due_margin.sql.
ALTER TABLE recurring_series ADD COLUMN due_margin_days INTEGER;
