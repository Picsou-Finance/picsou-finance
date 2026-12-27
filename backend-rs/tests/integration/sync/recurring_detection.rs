//! Recurring detection after a sync or an import that added transactions (`sync::after_import`),
//! whichever connector wrote them. The file, Enable Banking and MCP paths have their own test
//! beside their fixtures.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use picsou::connectors::sidecar::jobs::Pool;
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{AccountType, NewTransaction};
use picsou::ledger::sidecar::SidecarBank;
use picsou::ledger::transactions;
use picsou::sync::member_sync;
use picsou::testing::{Client, TestApp};
use serde_json::{Value, json};
use tokio::sync::Notify;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::connectors::support::{
    MONTHLY, admin, answer, app_with_sidecar, d, member, n, series, settle, store_session,
};

/// The monthly payments of `label`, as the Boursorama sidecar sends them.
fn payments(label: &str) -> Vec<Value> {
    MONTHLY
        .iter()
        .map(|date| {
            json!({
                "externalId": format!("{label}-{date}"), "date": date,
                "description": label, "amount": n("-10.00"),
            })
        })
        .collect()
}

/// A checking account carrying `transactions`, replacing what the sidecar answered before.
async fn bourso_answers(sidecar: &MockServer, transactions: Vec<Value>) {
    sidecar.reset().await;
    answer(
        sidecar,
        "/accounts",
        json!([{
            "externalId": "chk-1", "name": "Compte courant", "type": "CHECKING",
            "balanceEur": n("100"), "positions": [], "snapshotComplete": true,
            "transactions": transactions,
        }]),
    )
    .await;
}

/// The admin with a Boursorama session, and the sidecar that has not answered anything yet.
async fn bourso() -> (TestApp, Client, i64, MockServer) {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar("BOURSO_AUTH_URL", &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, SidecarBank::Bourso, member_id, "plain-state").await;
    (app, client, member_id, sidecar)
}

async fn sync_bourso(app: &TestApp, client: &Client) {
    sync_bourso_alone(client).await;
    settle(app).await;
}

/// Returns once the sync ended, whatever still runs behind it.
async fn sync_bourso_alone(client: &Client) {
    let queued = client.post("/api/bourso/sync").send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    tokio::time::timeout(Duration::from_secs(30), async {
        while client.get("/api/bourso/status").send().await.json()["syncStatus"] != "SUCCESS" {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the sync succeeds");
}

/// Keeps `executor` busy until the answer is notified.
fn hold(app: &TestApp, executor: &'static str) -> Arc<Notify> {
    let release = Arc::new(Notify::new());
    let held = release.clone();
    let job = async move { held.notified().await };
    let jobs = &app.state.connectors.jobs;
    jobs.submit(executor, Pool::SINGLE_WORKER, job).unwrap();
    release
}

/// Monthly payments nobody imported: rows a sync would find already stored.
async fn store_payments(app: &TestApp, member_id: i64, label: &str, currency: &str) {
    let mut draft = NewAccount::new(member_id, "Checking", AccountType::Checking);
    draft.is_manual = false;
    let account = accounts::insert(&app.state.db, &draft, app.state.clock.now())
        .await
        .unwrap();
    for date in MONTHLY {
        let mut row = NewTransaction::new(account.id, date.parse().unwrap(), label, d("-10.00"));
        row.native_currency = currency.to_owned();
        transactions::insert(&app.state.db, &row, app.state.clock.now())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_sidecar_sync_finds_the_series_of_the_member_who_synced() {
    let (app, client, _, sidecar) = bourso().await;
    let (other, other_id) = member(&app, "alice").await;
    store_payments(&app, other_id, "GYM CLUB", "EUR").await;
    bourso_answers(&sidecar, payments("SPOTIFY")).await;

    sync_bourso(&app, &client).await;

    assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
    assert!(series(&app, &other).await.is_empty());
}

#[tokio::test]
async fn a_sync_detects_again_only_with_new_payments_or_on_another_day() {
    let (app, client, _, sidecar) = bourso().await;
    bourso_answers(&sidecar, payments("SPOTIFY")).await;
    sync_bourso(&app, &client).await;
    // A detection would find the deleted series again: it tells whether one ran.
    let delete_all = async |client: &Client| {
        for found in client
            .get("/api/recurring")
            .send()
            .await
            .json()
            .as_array()
            .unwrap()
        {
            let path = format!("/api/recurring/{}", found["id"]);
            assert_eq!(client.delete(&path).send().await.status, 204);
        }
    };

    delete_all(&client).await;
    sync_bourso(&app, &client).await;
    assert!(series(&app, &client).await.is_empty());

    let more = [payments("SPOTIFY"), payments("GYM CLUB")].concat();
    bourso_answers(&sidecar, more).await;
    sync_bourso(&app, &client).await;
    assert_eq!(series(&app, &client).await, ["GYM CLUB", "SPOTIFY"]);

    delete_all(&client).await;
    app.clock.advance(Duration::from_secs(86_400));
    let client = app.login_admin().await;
    sync_bourso(&app, &client).await;
    assert_eq!(series(&app, &client).await, ["GYM CLUB", "SPOTIFY"]);
}

#[tokio::test]
async fn a_failed_detection_leaves_the_sync_successful_and_runs_again_on_the_next_one() {
    let (app, client, _, sidecar) = bourso().await;
    bourso_answers(&sidecar, payments("SPOTIFY")).await;
    let rename = async |from: &str, to: &str| {
        picsou::db::query(&format!("ALTER TABLE {from} RENAME TO {to}"))
            .execute(&app.state.db)
            .await
            .unwrap();
    };

    rename("recurring_series", "recurring_series_away").await;
    sync_bourso(&app, &client).await;
    rename("recurring_series_away", "recurring_series").await;
    assert!(series(&app, &client).await.is_empty());

    sync_bourso(&app, &client).await;
    assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
}

#[tokio::test]
async fn a_sync_ends_while_a_detection_is_still_running() {
    let (app, client, _, sidecar) = bourso().await;
    bourso_answers(&sidecar, payments("SPOTIFY")).await;
    let release = hold(&app, "recurring-detection");

    sync_bourso_alone(&client).await;
    assert_eq!(client.get("/api/recurring").send().await.json(), json!([]));

    release.notify_one();
    assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
}

/// A checking account paying `amount` every month, replacing what the sidecar answered before.
async fn lbp_answers(sidecar: &MockServer, amount: &str) {
    let transactions: Vec<Value> = MONTHLY
        .iter()
        .map(|date| {
            json!({
                "externalId": date, "date": date, "amount": amount, "currency": "EUR",
                "label": "SPOTIFY",
            })
        })
        .collect();
    sidecar.reset().await;
    answer(
        sidecar,
        "/accounts",
        json!({
            "accounts": [{
                "externalId": "1001", "kind": "CURRENT_ACCOUNT", "name": "CCP",
                "balance": "100.00", "currency": "EUR", "transactions": transactions,
                "snapshotComplete": true,
            }],
            "unsupported": [],
        }),
    )
    .await;
}

/// This bank rewrites the rows it already stored, and adds none the second time.
#[tokio::test]
async fn a_banque_postale_sync_finds_the_series_then_follows_an_amount_the_bank_corrects() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar("LBP_AUTH_URL", &sidecar).await;
    let (client, member_id) = admin(&app).await;
    crate::connectors::lbp::store_lbp_session(&app, member_id, "plain-state").await;

    for amount in ["-10.00", "-12.00"] {
        lbp_answers(&sidecar, amount).await;
        let queued = client.post("/api/lbp/sync").send().await;
        assert_eq!(queued.status, 202, "{}", queued.text());
        assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
        let found = client.get("/api/recurring").send().await.json();
        assert_eq!(d(&found[0]["expectedAmount"].to_string()), d(amount));
    }
}

/// Detection leaves a payment without a rate out: it takes it as soon as the rate is back, not on
/// the next day.
#[tokio::test]
async fn a_sync_detects_again_once_a_missing_exchange_rate_is_back() {
    let (sidecar, yahoo) = (MockServer::start().await, MockServer::start().await);
    let app = TestApp::builder()
        .with_admin()
        .env("BOURSO_AUTH_URL", sidecar.uri())
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, SidecarBank::Bourso, member_id, "plain-state").await;
    store_payments(&app, member_id, "SPOTIFY", "USD").await;
    bourso_answers(&sidecar, vec![]).await;
    sync_bourso(&app, &client).await;
    assert!(series(&app, &client).await.is_empty());

    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": { "result": [{
                "meta": { "currency": "EUR", "regularMarketPrice": 0.9 },
                "timestamp": [1768471200],
                "indicators": { "quote": [{ "close": [0.9] }] },
            }], "error": null }
        })))
        .mount(&yahoo)
        .await;
    // Past the minute a missing rate is remembered.
    app.clock.advance(Duration::from_secs(120));
    sync_bourso(&app, &client).await;
    assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
}

/// Another bank may be rewriting the rows a detection links: on PostgreSQL, each would wait for the
/// other, and one of them would fail.
#[tokio::test]
async fn a_detection_waits_for_the_syncs_of_the_other_banks() {
    let (app, client, _, sidecar) = bourso().await;
    bourso_answers(&sidecar, payments("SPOTIFY")).await;
    let release = hold(&app, "another-bank");

    sync_bourso_alone(&client).await;
    // Long enough for a detection that would not wait.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(client.get("/api/recurring").send().await.json(), json!([]));

    release.notify_one();
    assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
}

#[tokio::test]
async fn a_simplefin_sync_finds_the_series() {
    let bridge = MockServer::start().await;
    let app = TestApp::with_admin().await;
    app.state.sync.simplefin.route_bridge_to(&bridge.uri());
    let (client, _) = admin(&app).await;
    let host = "beta-bridge.simplefin.org";
    let transactions: Vec<Value> = MONTHLY
        .iter()
        .map(|date| {
            let noon = format!("{date}T12:00:00Z");
            let posted = chrono::DateTime::parse_from_rfc3339(&noon).unwrap();
            json!({
                "id": date, "posted": posted.timestamp(), "amount": "-10.00",
                "description": "SPOTIFY",
            })
        })
        .collect();
    Mock::given(method("POST"))
        .and(path("/simplefin/claim/abc"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!("https://user:password@{host}/simplefin")),
        )
        .mount(&bridge)
        .await;
    Mock::given(method("GET"))
        .and(path("/simplefin/accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errors": [],
            "connections": [
                { "conn_id": "CONN1", "name": "Jane at Chase", "org_name": "Chase",
                  "org_url": "https://www.chase.com/" }
            ],
            "accounts": [{
                "id": "ACT-1", "conn_id": "CONN1", "name": "Checking", "currency": "EUR",
                "balance": "100.00", "transactions": transactions,
            }],
        })))
        .mount(&bridge)
        .await;
    let token = {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD
            .encode(format!("https://{host}/simplefin/claim/abc"))
    };
    let connected = client
        .post("/api/simplefin/connect")
        .json(&json!({ "token": token }))
        .send()
        .await;
    assert_eq!(connected.status, 204, "{}", connected.text());

    let synced = client.post("/api/simplefin/sync").send().await;
    assert_eq!(synced.status, 200, "{}", synced.text());

    assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
}

/// The scheduled cycle, for the sources that write their rows inside it (Finary, SimpleFIN).
#[tokio::test]
async fn the_member_sync_finds_the_series_once_its_sources_have_run() {
    let app = TestApp::with_admin().await;
    let (client, member_id) = admin(&app).await;
    store_payments(&app, member_id, "SPOTIFY", "EUR").await;

    let source: HashSet<String> = HashSet::from(["wise".to_owned()]);
    member_sync::resync_for_user(&app.state, member_id, Some(&source)).await;

    assert_eq!(series(&app, &client).await, ["SPOTIFY"]);
}
