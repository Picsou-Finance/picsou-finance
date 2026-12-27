//! What follows a sync or an import once its transactions are committed, whichever connector or
//! file they came from. Every path that stores imported transactions ends in `run` or in
//! `detect_recurring`: `tests/integration/foundation/after_import.rs` finds one that does not.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, NaiveDate, Utc};

use crate::AppState;
use crate::budget::{detection, repo};
use crate::connectors::sidecar::jobs::Pool;
use crate::error::AppResult;
use crate::ledger::transfers;

/// One worker: two detections of a member at once would each start the same series.
const EXECUTOR: &str = "recurring-detection";

/// The day of each member's last successful detection and the rows it could read. The day counts
/// too: a series ends, and a missing exchange rate comes back, without a new row. Lost on a restart,
/// so the first import that follows always detects, which makes up for a detection it cut short.
type Detected = Mutex<HashMap<i64, (NaiveDate, repo::DetectableRows)>>;

/// Dividends, PayPal copies and transfer pairing, then recurring detection, which leaves the paired
/// transfers out. `started` is read before the first row is written. Never fails the import.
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
    detect_recurring(state, member_id);
}

/// Queues a detection of the member's recurring payments and returns at once: the caller neither
/// waits for it nor learns that it failed. The job does nothing when no transaction was added since
/// the last one of the day, so a sync may call this whatever it stored.
pub fn detect_recurring(state: &AppState, member_id: i64) {
    let job = {
        let state = state.clone();
        async move {
            if let Err(e) = detect_added(&state, member_id).await {
                tracing::warn!("Recurring detection skipped for member {member_id}: {e}");
            }
        }
    };
    let jobs = &state.connectors.jobs;
    if let Err(e) = jobs.submit(EXECUTOR, Pool::SINGLE_WORKER, job) {
        tracing::warn!("Recurring detection skipped for member {member_id}: {e}");
    }
}

async fn detect_added(state: &AppState, member_id: i64) -> AppResult<()> {
    let detected = state.connectors.jobs.local::<Detected>(EXECUTOR);
    let today = state.clock.today();
    // Read first: a row committed while the detection runs is then new to the next one.
    let current = (today, repo::detectable_rows(&state.db, member_id).await?);
    let known = detected
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&member_id)
        .copied();
    if known == Some(current) {
        return Ok(());
    }
    detection::detect(state, member_id, today).await?;
    detected
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(member_id, current);
    Ok(())
}
