//! Transfer pairing after each Enable Banking path that stores transactions outside the member sync.

use picsou::sync::enable_banking::requisitions::RequisitionStatus;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::recurring_detection::{INSTITUTION, complete};
use super::support::{Bank, bank, empty_catalog, requisition, session};
use crate::connectors::support::{OLD_TRANSFER, d, old_month, store_old_credit};

/// Session `sess-1`, whose account sent the old transfer the member's savings account received.
async fn bank_with_the_debit() -> Bank {
    let b = bank().await;
    store_old_credit(&b.app, b.member_id).await;
    let iban = "FR7630006000011234567890189";
    session(&b.server, "sess-1", "uid-1", iban, "100.00").await;
    let debit = json!({
        "entry_reference": "out-1", "status": "BOOK", "booking_date": OLD_TRANSFER,
        "transaction_amount": {"amount": "-500.00", "currency": "EUR"},
        "credit_debit_indicator": "DBIT", "remittance_information": ["VIR LIVRET"],
    });
    Mock::given(method("GET"))
        .and(path("/accounts/uid-1/transactions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"transactions": [debit]})))
        .mount(&b.server)
        .await;
    empty_catalog(&b.server).await;
    b
}

#[tokio::test]
async fn a_first_connection_pairs_its_transfers() {
    let b = bank_with_the_debit().await;
    let exchanged = json!({"session_id": "sess-1"});
    complete(&b, ResponseTemplate::new(200).set_body_json(exchanged)).await;
    assert_eq!(old_month(&b.admin).await, (d("0"), d("0")));
}

#[tokio::test]
async fn a_replayed_callback_pairs_its_transfers() {
    let b = bank_with_the_debit().await;
    let linked = RequisitionStatus::Linked;
    requisition(&b.app, b.member_id, "sess-1", INSTITUTION, linked, None).await;
    let spent = "{\"error\":\"ALREADY_AUTHORIZED\"}";
    complete(&b, ResponseTemplate::new(422).set_body_string(spent)).await;
    assert_eq!(old_month(&b.admin).await, (d("0"), d("0")));
}

#[tokio::test]
async fn a_manual_retry_pairs_its_transfers() {
    let b = bank_with_the_debit().await;
    let failed = RequisitionStatus::Failed;
    let id = requisition(&b.app, b.member_id, "sess-1", INSTITUTION, failed, None).await;
    let retried = b.admin.post(&format!("/api/sync/{id}/retry")).send().await;
    assert_eq!(retried.status, 200, "{}", retried.text());
    assert_eq!(old_month(&b.admin).await, (d("0"), d("0")));
}
