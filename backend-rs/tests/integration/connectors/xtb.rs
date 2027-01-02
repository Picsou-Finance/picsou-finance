//! The XTB connector over HTTP, the sidecar stubbed. Every value here is synthetic.

use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, Response, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, check_kept_by_hand, count, d, fail, member, session_of,
    settle, store_session, sync_stored,
};

const URL: &str = "XTB_AUTH_URL";
const BASE: &str = "/api/xtb";
const BANK: SidecarBank = SidecarBank::Xtb;

/// The sidecar spells amounts as strings.
fn account(id: &str, kind: &str, total: &str, cash: &str, positions: Vec<Value>) -> Value {
    json!({
        "externalId": id, "kind": kind, "currency": "EUR", "totalValue": total, "cash": cash,
        "positions": positions, "leveragedPositions": 0, "snapshotComplete": true
    })
}

fn position(symbol: &str, quantity: &str, open: &str, price: &str, value: &str) -> Value {
    json!({
        "symbol": symbol, "name": format!("{symbol} name"), "currency": "EUR",
        "quantity": quantity, "averageOpenPrice": open, "price": price, "marketValue": value
    })
}

fn pea() -> Value {
    account(
        "xtb_2002",
        "PEA",
        "1250.00",
        "250.00",
        vec![position("ABC.FR", "10", "80", "100", "1000.00")],
    )
}

fn empty_trading() -> Value {
    account("xtb_1001", "TRADING", "0", "0", vec![])
}

/// The sidecar's answer to one body posted to `route`.
async fn answer_to(sidecar: &MockServer, route: &str, body: Value, status: u16, answer: Value) {
    Mock::given(method("POST"))
        .and(path(route))
        .and(body_partial_json(body))
        .respond_with(ResponseTemplate::new(status).set_body_json(answer))
        .mount(sidecar)
        .await;
}

async fn sign_in(client: &Client, remember: bool) -> Response {
    client
        .post("/api/xtb/auth/initiate")
        .json(&json!({ "login": " a@example.com ", "password": "secret", "remember": remember }))
        .send()
        .await
}

async fn give_code(client: &Client, process_id: &str, code: &str) -> Response {
    client
        .post("/api/xtb/auth/complete")
        .json(&json!({ "processId": process_id, "code": code }))
        .send()
        .await
}

/// XTB asks for a code, and `p-1` waits for it.
async fn asks_for_a_code(sidecar: &MockServer) {
    answer(
        sidecar,
        "/remote/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "SMS" }),
    )
    .await;
}

/// The login stored for the member, decrypted.
async fn stored_login(app: &TestApp, member_id: i64) -> Option<Value> {
    let row = session_of(app, BANK, member_id).await.expect("session");
    let encrypted = row.encrypted_credentials?;
    assert!(!encrypted.contains("secret"));
    Some(serde_json::from_str(&app.state.crypto.decrypt(&encrypted).unwrap()).unwrap())
}

/// `state-1` is expired; `state-2`, which a second sign-in gives, reads the PEA.
async fn expired_ticket(sidecar: &MockServer) {
    let expired = json!({ "detail": "SESSION_EXPIRED" });
    let ticket = |state: &str| json!({ "sessionState": state });
    answer_to(sidecar, "/accounts", ticket("state-1"), 401, expired).await;
    answer_to(sidecar, "/accounts", ticket("state-2"), 200, json!([pea()])).await;
}

/// A stored session whose ticket is `state-1`, with this plain text as its stored login.
async fn store_login(app: &TestApp, member_id: i64, plain: &str) {
    store_session(app, BANK, member_id, "state-1").await;
    picsou::db::query("UPDATE sidecar_session SET encrypted_credentials = $1")
        .bind(app.state.crypto.encrypt(plain).unwrap())
        .execute(&app.state.db)
        .await
        .unwrap();
}

const LOGIN: &str = r#"{"login":"a@example.com","password":"secret"}"#;

async fn sync(app: &TestApp, client: &Client) -> Value {
    client.post("/api/xtb/sync").send().await;
    settle(app).await;
    client.get("/api/xtb/status").send().await.json()
}

async fn sign_ins(sidecar: &MockServer) -> usize {
    let requests = sidecar.received_requests().await.unwrap();
    requests
        .iter()
        .filter(|r| r.url.path() == "/remote/initiate")
        .count()
}

async fn accounts(app: &TestApp) -> Vec<(String, String, String, Decimal, Option<Decimal>)> {
    picsou::db::query_as(
        "SELECT external_account_id, name, type::text, current_balance, cash_balance FROM account \
         WHERE deleted_at IS NULL ORDER BY external_account_id",
    )
    .fetch_all(&app.state.db)
    .await
    .expect("accounts")
}

#[tokio::test]
async fn a_code_stores_the_session_and_the_login_encrypted_and_imports_the_pea() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let (other, _) = member(&app, "other-xtb").await;
    Mock::given(method("POST"))
        .and(path("/remote/initiate"))
        .and(body_json(json!({
            "profileKey": format!("member-{member_id}"), "login": "a@example.com",
            "password": "secret", "trust": true, "unattended": false
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "SMS" }),
            ),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    let code = |code: &str| json!({ "processId": "p-1", "code": code });
    let refused = json!({ "detail": "INVALID_OTP" });
    let ticket = json!({ "sessionState": "plain-ticket" });
    answer_to(&sidecar, "/remote/complete", code("000000"), 401, refused).await;
    answer_to(&sidecar, "/remote/complete", code("123456"), 200, ticket).await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .and(body_json(json!({ "sessionState": "plain-ticket" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([empty_trading(), pea()])))
        .expect(1)
        .mount(&sidecar)
        .await;

    let asked = sign_in(&client, true).await;
    assert_eq!(asked.status, 200, "{}", asked.text());
    assert_eq!(
        asked.json(),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "SMS" })
    );
    // The attempt belongs to the member who started it.
    assert_eq!(
        give_code(&other, "p-1", "123456").await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    // A mistyped code leaves it open.
    assert_eq!(
        give_code(&client, "p-1", "000000").await.json()["code"],
        "INVALID_OTP"
    );
    assert!(session_of(&app, BANK, member_id).await.is_none());
    let done = give_code(&client, "p-1", "123456").await;
    settle(&app).await;

    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["credentialsRemembered"], true);
    assert!(!done.text().contains("plain-ticket") && !done.text().contains("secret"));
    let row = session_of(&app, BANK, member_id).await.expect("session");
    assert_eq!(
        app.state.crypto.decrypt(&row.session_state).unwrap(),
        "plain-ticket"
    );
    assert_eq!(
        stored_login(&app, member_id).await,
        Some(json!({ "login": "a@example.com", "password": "secret" }))
    );
    assert_eq!(
        give_code(&client, "p-1", "123456").await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    // The trading account XTB opens with a PEA never held anything: it is not imported.
    assert_eq!(
        accounts(&app).await,
        vec![(
            "xtb_2002".to_owned(),
            "PEA XTB".to_owned(),
            "PEA".to_owned(),
            d("1250"),
            Some(d("250"))
        )]
    );
    let holding: (
        String,
        Decimal,
        Option<Decimal>,
        Option<Decimal>,
        Option<Decimal>,
    ) = picsou::db::query_as(
        "SELECT ticker, quantity, average_buy_in, provider_value_eur, provider_pnl_eur \
             FROM account_holding",
    )
    .fetch_one(&app.state.db)
    .await
    .expect("holding");
    assert_eq!(
        holding,
        (
            "ABC.PA".to_owned(),
            d("10"),
            Some(d("80")),
            Some(d("1000")),
            Some(d("200"))
        )
    );
}

#[tokio::test]
async fn a_trading_account_is_imported_once_used_and_followed_down_to_zero() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!([account("xtb_1001", "TRADING", "500", "500", vec![])]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let stored = accounts(&app).await;
    assert_eq!(
        (stored[0].1.as_str(), stored[0].2.as_str(), stored[0].3),
        ("XTB", "COMPTE_TITRES", d("500"))
    );

    sidecar.reset().await;
    answer(&sidecar, "/accounts", json!([empty_trading()])).await;
    client.post("/api/xtb/sync").send().await;
    settle(&app).await;

    assert_eq!(accounts(&app).await[0].3, Decimal::ZERO);
}

#[tokio::test]
async fn a_partial_or_unreadable_answer_writes_nothing() {
    let mut partial = pea();
    partial["snapshotComplete"] = json!(false);
    let mut no_cash = pea();
    no_cash.as_object_mut().unwrap().remove("cash");
    let mut no_rate = pea();
    no_rate["currency"] = json!("ZZZ");
    for (body, code) in [
        (json!([partial]), "PORTFOLIO_INCOMPLETE"),
        (json!([]), "PORTFOLIO_INCOMPLETE"),
        (json!([pea(), pea()]), "INVALID_DATA"),
        (json!([no_rate]), "UPSTREAM_UNAVAILABLE"),
        (json!([no_cash]), "UPSTREAM_UNAVAILABLE"),
    ] {
        let sidecar = MockServer::start().await;
        answer(&sidecar, "/accounts", body.clone()).await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;

        let status = sync_stored(&app, &client, BANK, member_id, BASE).await;

        assert_eq!(status["syncStatus"], "FAILED", "{body}");
        assert_eq!(status["lastSyncError"], code, "{body}");
        assert!(accounts(&app).await.is_empty(), "{body}");
    }
}

#[tokio::test]
async fn without_remember_the_login_is_not_kept_and_an_expired_session_waits_for_the_member() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    answer_to(
        &sidecar,
        "/remote/initiate",
        json!({ "trust": false }),
        200,
        json!({ "mfaRequired": false, "sessionState": "state-1" }),
    )
    .await;
    expired_ticket(&sidecar).await;

    let done = sign_in(&client, false).await;
    settle(&app).await;

    assert_eq!(done.json(), json!({ "mfaRequired": false }));
    assert_eq!(stored_login(&app, member_id).await, None);
    let status = client.get("/api/xtb/status").send().await.json();
    assert_eq!(status["isActive"], false);
    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(status["credentialsRemembered"], false);
    assert_eq!(sign_ins(&sidecar).await, 1);
}

#[tokio::test]
async fn an_expired_session_signs_in_again_with_the_stored_login() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_login(&app, member_id, LOGIN).await;
    expired_ticket(&sidecar).await;
    answer_to(
        &sidecar,
        "/remote/initiate",
        json!({ "login": "a@example.com", "password": "secret", "trust": true, "unattended": true }),
        200,
        json!({ "mfaRequired": false, "sessionState": "state-2" }),
    )
    .await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert_eq!(accounts(&app).await[0].3, d("1250"));
    let row = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&row.session_state).unwrap(),
        "state-2"
    );
    assert!(stored_login(&app, member_id).await.is_some());
}

/// The refusal, whether the session and the stored login survive it, and the sign-ins made.
#[tokio::test]
async fn an_unattended_sign_in_that_fails_never_loops() {
    let asked = json!({ "processId": "p-9", "mfaRequired": true });
    for (status, body, code, active, remembered) in [
        (
            401,
            json!({ "detail": "INVALID_CREDENTIALS" }),
            "INVALID_CREDENTIALS",
            false,
            false,
        ),
        (
            401,
            json!({ "detail": "SESSION_EXPIRED" }),
            "SESSION_EXPIRED",
            false,
            true,
        ),
        (200, asked, "SESSION_EXPIRED", false, true),
        (
            503,
            json!({ "detail": "UPSTREAM_UNAVAILABLE" }),
            "UPSTREAM_UNAVAILABLE",
            true,
            true,
        ),
    ] {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        store_login(&app, member_id, LOGIN).await;
        expired_ticket(&sidecar).await;
        answer_to(&sidecar, "/remote/initiate", json!({}), status, body).await;

        let after = sync(&app, &client).await;

        assert_eq!(after["lastSyncError"], code, "{after}");
        assert_eq!(after["isActive"], active, "{code}");
        assert_eq!(after["credentialsRemembered"], remembered, "{code}");
        assert_eq!(sign_ins(&sidecar).await, 1, "{code}");
        assert!(accounts(&app).await.is_empty(), "{code}");
    }
}

#[tokio::test]
async fn an_unreadable_stored_login_is_cleared_and_never_typed() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_login(&app, member_id, r#"{"login":"a@example.com"}"#).await;
    expired_ticket(&sidecar).await;

    let after = sync(&app, &client).await;

    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(after["credentialsRemembered"], false);
    assert_eq!(sign_ins(&sidecar).await, 0);
}

#[tokio::test]
async fn a_sync_neither_closes_an_open_sign_in_nor_exceeds_the_member_budget() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_login(&app, member_id, LOGIN).await;
    expired_ticket(&sidecar).await;
    asks_for_a_code(&sidecar).await;
    sign_in(&client, true).await;

    let during = sync(&app, &client).await;

    assert_eq!(during["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{during}");
    assert_eq!(during["isActive"], true);
    assert_eq!(sign_ins(&sidecar).await, 1, "only the member's own");

    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_login(&app, member_id, LOGIN).await;
    expired_ticket(&sidecar).await;
    fail(
        &sidecar,
        "/remote/initiate",
        503,
        json!({ "detail": "UPSTREAM_UNAVAILABLE" }),
    )
    .await;
    for _ in 0..4 {
        let after = sync(&app, &client).await;
        assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
        assert_eq!(after["credentialsRemembered"], true);
    }
    assert_eq!(sign_ins(&sidecar).await, 3);
}

#[tokio::test]
async fn a_failed_sign_in_says_why_and_stores_nothing() {
    for (status, code) in [
        (401, "INVALID_CREDENTIALS"),
        (503, "UPSTREAM_UNAVAILABLE"),
        (410, "AUTH_ATTEMPT_EXPIRED"),
    ] {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        fail(
            &sidecar,
            "/remote/initiate",
            status,
            json!({ "detail": code }),
        )
        .await;

        assert_eq!(sign_in(&client, true).await.json()["code"], code);
        assert!(session_of(&app, BANK, member_id).await.is_none());
    }
}

#[tokio::test]
async fn a_malformed_request_never_reaches_the_sidecar_and_the_sixth_sign_in_is_refused() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    for body in [
        json!({ "login": "", "password": "secret" }),
        json!({ "login": "a@example.com" }),
        json!({ "login": "a@example.com", "password": "sec\tret" }),
        json!({ "login": "a@example.com\n", "password": "secret" }),
    ] {
        let refused = client
            .post("/api/xtb/auth/initiate")
            .json(&body)
            .send()
            .await;
        assert_eq!(refused.status, 422, "{body}");
        assert!(!refused.text().contains("sec\\tret"), "{body}");
    }
    assert_eq!(give_code(&client, "p-1", "12 34").await.status, 422);
    assert!(sidecar.received_requests().await.unwrap().is_empty());

    fail(
        &sidecar,
        "/remote/initiate",
        401,
        json!({ "detail": "INVALID_CREDENTIALS" }),
    )
    .await;
    for _ in 0..5 {
        assert_eq!(
            sign_in(&client, false).await.json()["code"],
            "INVALID_CREDENTIALS"
        );
    }
    assert_eq!(sign_in(&client, false).await.status, 429);
}

#[tokio::test]
async fn disconnecting_voids_the_sign_in_and_deletes_the_firefox_profile() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;
    asks_for_a_code(&sidecar).await;
    sign_in(&client, true).await;
    Mock::given(method("POST"))
        .and(path("/remote/cancel/p-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "cancelled": true })))
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .and(body_json(
            json!({ "profileKey": format!("member-{member_id}") }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "forgotten": true })))
        .expect(1)
        .mount(&sidecar)
        .await;

    assert_eq!(client.delete("/api/xtb/session").send().await.status, 204);

    assert!(session_of(&app, BANK, member_id).await.is_none());
    assert_eq!(
        give_code(&client, "p-1", "123456").await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    sidecar.verify().await;
}

#[tokio::test]
async fn deleting_the_last_account_removes_the_connection() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/accounts", json!([pea()])).await;
    answer(&sidecar, "/remote/forget", json!({ "forgotten": true })).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    sync_stored(&app, &client, BANK, member_id, BASE).await;
    let id = count(&app, "SELECT id FROM account").await;

    let deleted = client
        .delete(&format!("/api/accounts/{id}?removeConnection=true"))
        .send()
        .await;

    assert!(deleted.status.as_u16() < 300, "{}", deleted.text());
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn reconcile_keeps_the_profiles_of_connected_members_only() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (_, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;
    Mock::given(method("POST"))
        .and(path("/remote/reconcile"))
        .and(body_json(
            json!({ "keep": [format!("member-{member_id}")] }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "deleted": 2 })))
        .mount(&sidecar)
        .await;

    assert_eq!(
        picsou::connectors::xtb::reconcile_remote_profiles(&app.state).await,
        Some(2)
    );
}

#[tokio::test]
async fn an_account_kept_by_hand_is_left_alone() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/accounts", json!([pea()])).await;
    check_kept_by_hand(BANK, URL, BASE, &sidecar, "xtb_2002").await;
}

#[tokio::test]
async fn the_desktop_app_offers_no_xtb_sign_in() {
    let sidecar = MockServer::start().await;
    let app = TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, _) = admin(&app).await;

    let started = sign_in(&client, true).await;

    assert_eq!(started.status, 404, "{}", started.text());
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}
