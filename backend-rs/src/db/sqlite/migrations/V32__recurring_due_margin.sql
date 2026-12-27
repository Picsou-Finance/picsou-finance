-- PostgreSQL V185__recurring_due_margin: how many days after its due date a recurring payment may still
-- come before it is late, from how late the recent ones came. NULL while the date is the one the member
-- typed: nothing was measured around it.
ALTER TABLE recurring_series ADD COLUMN due_margin_days INTEGER;
-- The date of a detected series is the detection's own: 0 lets the next one compute it again.
UPDATE recurring_series SET due_margin_days = 0 WHERE confidence IS NOT NULL AND NOT edited;
