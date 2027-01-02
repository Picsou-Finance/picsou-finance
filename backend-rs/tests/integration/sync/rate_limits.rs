//! Each request that signs in to a provider, calls it or parses a file spends its caller's budget.
//! The fixed clock never refills it, so the request after the last permitted one is refused.

use picsou::testing::{Client, Response, TestApp};
use serde_json::{Value, json};

use crate::transfer::support::file;

/// Sends `body` as JSON, or an empty file where there is none.
async fn post(client: &Client, path: &str, body: Option<&Value>) -> Response {
    let request = client.post(path);
    match body {
        Some(body) => request.json(body).send().await,
        None => {
            let (content_type, form) = file("empty.csv", "text/csv", b"");
            request.body(&content_type, form).send().await
        }
    }
}

#[tokio::test]
async fn every_provider_request_and_file_import_has_a_budget() {
    let none = json!({});
    let finary = json!({ "email": "member@example.com", "password": "synthetic" });
    let code = json!({ "processId": "p-1", "tan": "1234" });
    let import = json!({ "fileToken": "unknown", "mappings": [] });
    for (path, body, permitted) in [
        ("/api/degiro/sync", Some(&none), 6),
        ("/api/fortuneo/sync", Some(&none), 10),
        ("/api/bourse-direct/sync", Some(&none), 10),
        ("/api/tr/auth/complete", Some(&code), 10),
        ("/api/tr/import", None, 10),
        ("/api/tr/accounts/1/transactions/import-csv", None, 10),
        ("/api/finary/login", Some(&finary), 5),
        ("/api/finary/check-totp", Some(&none), 10),
        ("/api/finary/api-sync/preview", Some(&none), 10),
        ("/api/finary/api-sync/auto", Some(&none), 10),
        ("/api/finary/preview", None, 10),
        ("/api/finary/import", Some(&import), 10),
        ("/api/crypto/wallet/1/sync", Some(&none), 30),
        ("/api/crypto/exchange/1/sync", Some(&none), 30),
        ("/api/sync/1/retry", Some(&none), 10),
        ("/api/accounts/1/valuation/refresh", Some(&none), 20),
    ] {
        let app = TestApp::with_admin().await;
        let client = app.login_admin().await;
        for sent in 1..=permitted {
            let answer = post(&client, path, body).await;
            assert_ne!(answer.status, 429, "{path}: request {sent}");
        }

        let limited = post(&client, path, body).await;

        assert_eq!(limited.status, 429, "{path}: {}", limited.text());
    }
}

#[tokio::test]
async fn the_bank_search_has_a_budget() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let search = || client.get("/api/sync/institutions?query=bank").send();
    for sent in 1..=60 {
        assert_ne!(search().await.status, 429, "search {sent}");
    }
    assert_eq!(search().await.status, 429);
}

/// Adding one signs in to the exchange or scans the chain, as a sync does.
#[tokio::test]
async fn adding_a_wallet_or_an_exchange_spends_the_budget_of_its_syncs() {
    for (source, body) in [
        ("wallet", json!({ "chain": "BITCOIN", "address": "" })),
        ("exchange", json!({ "type": "BINANCE", "apiKey": "" })),
    ] {
        let app = TestApp::with_admin().await;
        let client = app.login_admin().await;
        let add = format!("/api/crypto/{source}");
        for _ in 0..30 {
            assert_eq!(
                post(&client, &add, Some(&body)).await.status,
                400,
                "{source}"
            );
        }

        let added = post(&client, &add, Some(&body)).await;
        let synced = post(&client, &format!("{add}/1/sync"), Some(&json!({}))).await;

        assert_eq!(
            (added.status.as_u16(), synced.status.as_u16()),
            (429, 429),
            "{source}"
        );
    }
}
