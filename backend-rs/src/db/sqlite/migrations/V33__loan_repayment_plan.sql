-- PostgreSQL V186__loan_repayment_plan: the repayment plan a member types for a loan, and what the
-- bank reports about it.
CREATE TABLE IF NOT EXISTS debt_step (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    debt_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('DEFERRED', 'INTEREST_ONLY', 'PAYMENT')),
    installments INTEGER NOT NULL CHECK (installments > 0),
    monthly_payment TEXT,
    CONSTRAINT uk_debt_step_debt_id_position UNIQUE (debt_id, position),
    CONSTRAINT ck_debt_step_payment CHECK ((kind = 'PAYMENT') = (monthly_payment IS NOT NULL)),
    CONSTRAINT debt_step_debt_id_fkey FOREIGN KEY (debt_id) REFERENCES debt(id) ON DELETE CASCADE
);

ALTER TABLE debt ADD COLUMN insurance_mode TEXT CHECK (insurance_mode IN ('INCLUDED', 'EXTERNAL'));
ALTER TABLE debt ADD COLUMN schedule_unavailable INTEGER CHECK (schedule_unavailable IN (0, 1));
ALTER TABLE debt ADD COLUMN bank_observed_on TEXT;
ALTER TABLE debt ADD COLUMN bank_next_due_date TEXT;
ALTER TABLE debt ADD COLUMN bank_next_payment TEXT;
ALTER TABLE debt ADD COLUMN bank_remaining_installments INTEGER;
ALTER TABLE debt ADD COLUMN bank_periodicity TEXT;
ALTER TABLE debt ADD COLUMN bank_outstanding_capital TEXT;
ALTER TABLE debt ADD COLUMN bank_loan_type TEXT;
ALTER TABLE debt ADD COLUMN bank_first_payout_date TEXT;
