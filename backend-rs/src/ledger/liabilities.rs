//! DebtRepository, PeerLoanTermsRepository and PeerLoanRepaymentRepository: the rows the
//! valuation of LOAN and PEER_LOAN accounts reads.

use super::model::{Debt, DebtStep, PeerLoanRepayment, PeerLoanTerms};
use crate::db::{DbExec, DbHandle};

const DEBT_COLUMNS: &str = "id, member_id, account_id, linked_account_id, borrowed_amount, interest_rate, \
    monthly_payment, lender_name, start_date, end_date, insurance_monthly, file_fees, \
    insurance_mode, schedule_unavailable, bank_observed_on, bank_next_due_date, bank_next_payment, bank_remaining_installments, \
    bank_periodicity, bank_outstanding_capital, bank_loan_type, bank_first_payout_date";
const TERMS_COLUMNS: &str = "t.id, t.account_id, t.counterparty_id, t.principal, t.lent_at, t.expected_back, \
    t.annual_rate, t.rate_period, t.planned_monthly_amount, t.planned_months, t.linked_account_id, \
    t.lending_transaction_id, t.note, t.closed_at";
const REPAYMENT_COLUMNS: &str = "r.id, r.account_id, r.paid_on, r.amount, r.kind, r.note, r.cash_transaction_id, r.cash_leg_owned";

pub async fn debt_of_account(
    conn: &mut DbHandle<'_>,
    account_id: i64,
) -> sqlx::Result<Option<Debt>> {
    let debts = debts_where(conn, "account_id = $1", account_id).await?;
    Ok(debts.into_iter().next())
}

pub async fn debts_of_accounts(
    conn: &mut DbHandle<'_>,
    account_ids: &[i64],
) -> sqlx::Result<Vec<Debt>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    let debts = crate::db::query_as(&format!(
        "SELECT {DEBT_COLUMNS} FROM debt WHERE account_id = ANY($1) ORDER BY id"
    ))
    .bind(account_ids)
    .fetch_all(&mut *conn)
    .await?;
    with_steps(conn, debts).await
}

pub async fn debts_of_member(conn: &mut DbHandle<'_>, member_id: i64) -> sqlx::Result<Vec<Debt>> {
    debts_where(conn, "member_id = $1", member_id).await
}

/// Debts whose repayments are debited from the account.
pub async fn debts_linked_to(conn: &mut DbHandle<'_>, account_id: i64) -> sqlx::Result<Vec<Debt>> {
    debts_where(conn, "linked_account_id = $1", account_id).await
}

async fn debts_where(conn: &mut DbHandle<'_>, condition: &str, id: i64) -> sqlx::Result<Vec<Debt>> {
    let debts = crate::db::query_as(&format!(
        "SELECT {DEBT_COLUMNS} FROM debt WHERE {condition} ORDER BY id"
    ))
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    with_steps(conn, debts).await
}

/// Every debt is read with its repayment plan: without it, a schedule would silently be level.
async fn with_steps(conn: &mut DbHandle<'_>, mut debts: Vec<Debt>) -> sqlx::Result<Vec<Debt>> {
    if debts.is_empty() {
        return Ok(debts);
    }
    let ids: Vec<i64> = debts.iter().map(|d| d.id).collect();
    let steps: Vec<DebtStep> = crate::db::query_as(
        "SELECT debt_id, kind, installments, monthly_payment FROM debt_step \
         WHERE debt_id = ANY($1) ORDER BY debt_id, position",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    for step in steps {
        if let Some(debt) = debts.iter_mut().find(|d| d.id == step.debt_id) {
            debt.steps.push(step);
        }
    }
    Ok(debts)
}

/// Replaces the repayment plan of a debt, in the caller's transaction.
pub async fn replace_steps(
    conn: &mut DbHandle<'_>,
    debt_id: i64,
    steps: &[DebtStep],
) -> sqlx::Result<()> {
    crate::db::query("DELETE FROM debt_step WHERE debt_id = $1")
        .bind(debt_id)
        .execute(&mut *conn)
        .await?;
    for (position, step) in (1_i32..).zip(steps) {
        crate::db::query(
            "INSERT INTO debt_step (debt_id, position, kind, installments, monthly_payment) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(debt_id)
        .bind(position)
        .bind(step.kind)
        .bind(step.installments)
        .bind(step.monthly_payment)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

pub async fn peer_loan_terms_of_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Option<PeerLoanTerms>> {
    crate::db::query_as(&format!(
        "SELECT {TERMS_COLUMNS} FROM peer_loan_terms t WHERE t.account_id = $1"
    ))
    .bind(account_id)
    .fetch_optional(db)
    .await
}

/// The member's peer loans, oldest loan first.
pub async fn peer_loan_terms_of_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<Vec<PeerLoanTerms>> {
    crate::db::query_as(&format!(
        "SELECT {TERMS_COLUMNS} FROM peer_loan_terms t JOIN account a ON a.id = t.account_id \
         WHERE a.member_id = $1 AND a.deleted_at IS NULL ORDER BY t.lent_at, t.id"
    ))
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// Which of the transactions a peer loan is built on: the cash that left for a loan, or a
/// repayment that came back. Their amount and date are part of that loan's figures.
pub async fn linked_transaction_ids(
    conn: &mut DbHandle<'_>,
    ids: &[i64],
) -> sqlx::Result<std::collections::HashSet<i64>> {
    if ids.is_empty() {
        return Ok(Default::default());
    }
    let linked: Vec<i64> = crate::db::query_scalar(
        "SELECT lending_transaction_id FROM peer_loan_terms WHERE lending_transaction_id = ANY($1) \
         UNION SELECT cash_transaction_id FROM peer_loan_repayment WHERE cash_transaction_id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    Ok(linked.into_iter().collect())
}

/// The account's repayment ledger in the order the calculator replays it.
pub async fn peer_loan_repayments_of_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<PeerLoanRepayment>> {
    crate::db::query_as(&format!(
        "SELECT {REPAYMENT_COLUMNS} FROM peer_loan_repayment r WHERE r.account_id = $1 ORDER BY r.paid_on, r.id"
    ))
    .bind(account_id)
    .fetch_all(db)
    .await
}

pub async fn peer_loan_terms_of_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> sqlx::Result<Vec<PeerLoanTerms>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    crate::db::query_as(&format!(
        "SELECT {TERMS_COLUMNS} FROM peer_loan_terms t WHERE t.account_id = ANY($1) ORDER BY t.id"
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await
}

pub async fn peer_loan_repayments_of_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> sqlx::Result<Vec<PeerLoanRepayment>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    crate::db::query_as(&format!(
        "SELECT {REPAYMENT_COLUMNS} FROM peer_loan_repayment r WHERE r.account_id = ANY($1) ORDER BY r.paid_on, r.id"
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await
}
