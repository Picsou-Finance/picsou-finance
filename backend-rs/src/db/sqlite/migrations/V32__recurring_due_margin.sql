-- PostgreSQL V185__recurring_due_margin: how many days after its due date a recurring payment may still
-- come before it is late, from how much the recent ones moved. NULL until a detection measured it.
ALTER TABLE recurring_series ADD COLUMN due_margin_days INTEGER;
