-- The repayment plan a member types for a loan, and what the bank reports about it (SQLite
-- counterpart: V33__loan_repayment_plan.sql).
--
-- A debt without steps keeps one level instalment. With steps, they replace it, and the terms are
-- the member's: a bank sync no longer writes them. DEFERRED pays nothing and adds the interest to
-- the capital, INTEREST_ONLY pays the interest, PAYMENT pays monthly_payment.
CREATE TABLE IF NOT EXISTS debt_step (
    id              BIGSERIAL      PRIMARY KEY,
    debt_id         BIGINT         NOT NULL REFERENCES debt(id) ON DELETE CASCADE,
    position        INTEGER        NOT NULL,
    kind            VARCHAR(20)    NOT NULL CHECK (kind IN ('DEFERRED', 'INTEREST_ONLY', 'PAYMENT')),
    installments    INTEGER        NOT NULL CHECK (installments > 0),
    monthly_payment NUMERIC(20, 8),
    CONSTRAINT uk_debt_step_debt_id_position UNIQUE (debt_id, position),
    CONSTRAINT ck_debt_step_payment CHECK ((kind = 'PAYMENT') = (monthly_payment IS NOT NULL))
);

-- Whether the payments contain the insurance or it is paid on top. NULL: the member said nothing,
-- the payments contain it and a sync may write insurance_monthly.
ALTER TABLE debt ADD COLUMN IF NOT EXISTS insurance_mode VARCHAR(10)
    CHECK (insurance_mode IN ('INCLUDED', 'EXTERNAL'));

-- Whether the stored terms make no schedule without steps: the last bank sync said so (a deferral,
-- changing payments), or a plan was removed since. The loan then keeps the bank's balance, whatever
-- dates it has. NULL: no sync described the loan.
ALTER TABLE debt ADD COLUMN IF NOT EXISTS schedule_unavailable BOOLEAN;

-- The bank's own figures on the day it gave them. Shown as such, never used as a schedule.
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_observed_on DATE;
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_next_due_date DATE;
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_next_payment NUMERIC(20, 8);
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_remaining_installments INTEGER;
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_periodicity VARCHAR(100);
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_outstanding_capital NUMERIC(20, 8);
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_loan_type VARCHAR(100);
ALTER TABLE debt ADD COLUMN IF NOT EXISTS bank_first_payout_date DATE;
