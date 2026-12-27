//! What follows a sync or an import once its transactions are committed, whichever connector or
//! file they came from.

use chrono::{DateTime, Utc};

use crate::AppState;
use crate::ledger::transfers;

/// Dividends, PayPal copies and transfer pairing. `started` is read before the first row is
/// written. Never fails the import.
pub async fn run(state: &AppState, member_id: i64, started: DateTime<Utc>) {
    transfers::after_import(
        &state.db,
        &*state.ledger.dividends,
        member_id,
        started,
        state.clock.today(),
        state.clock.now(),
    )
    .await;
}
