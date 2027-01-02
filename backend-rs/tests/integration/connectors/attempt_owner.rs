//! A sign-in that waits for its code belongs to the member who started it. The sidecars only know its
//! process id, so the backend checks the owner before it asks them.

use serde_json::json;
use wiremock::MockServer;

use super::support::{admin, answer, app_with_sidecar, count, member};

#[tokio::test]
async fn only_the_member_who_started_a_sign_in_completes_it() {
    let credentials = || json!({ "login": "12345678", "password": "secret" });
    for (source, url, body) in [
        (
            "bourso",
            "BOURSO_AUTH_URL",
            json!({ "customerId": "12345678", "password": "246810" }),
        ),
        ("bourse-direct", "BOURSE_DIRECT_AUTH_URL", credentials()),
        ("amundi", "AMUNDI_AUTH_URL", credentials()),
        ("fortuneo", "FORTUNEO_AUTH_URL", credentials()),
        (
            "bricks",
            "BRICKS_AUTH_URL",
            json!({ "email": "member@example.com", "password": "secret" }),
        ),
        (
            "degiro",
            "DEGIRO_AUTH_URL",
            json!({ "username": "member", "password": "secret" }),
        ),
        (
            "tr",
            "TR_AUTH_URL",
            json!({ "phoneNumber": "+33600000000", "pin": "1234" }),
        ),
    ] {
        let sidecar = MockServer::start().await;
        answer(
            &sidecar,
            "/initiate",
            json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "SMS", "totpRequired": true }),
        )
        .await;
        answer(
            &sidecar,
            "/complete",
            json!({ "sessionState": "fresh-state", "sessionBlob": "fresh-state" }),
        )
        .await;
        let app = app_with_sidecar(url, &sidecar).await;
        let (owner, _) = admin(&app).await;
        let (other, _) = member(&app, "bob").await;
        let complete = format!("/api/{source}/auth/complete");
        let code = |process_id: &str| json!({ "processId": process_id, "code": "123456" });

        let initiate = format!("/api/{source}/auth/initiate");
        let started = owner.post(&initiate).json(&body).send().await;
        assert_eq!(started.status, 200, "{source}: {}", started.text());
        let taken = other.post(&complete).json(&code("p-1")).send().await;
        let unknown = owner.post(&complete).json(&code("p-2")).send().await;

        for refused in [&taken, &unknown] {
            assert_eq!(refused.status, 422, "{source}: {}", refused.text());
            if source == "degiro" {
                let expired =
                    "The verification code is invalid or has expired. Please request a new one.";
                assert_eq!(refused.json()["detail"], expired);
            } else {
                assert_eq!(refused.json()["code"], "AUTH_ATTEMPT_EXPIRED", "{source}");
            }
        }
        let asked = sidecar.received_requests().await.unwrap();
        let completions = asked.iter().filter(|r| r.url.path() == "/complete").count();
        assert_eq!(completions, 0, "{source}: the sidecar was asked");
        for table in ["sidecar_session", "degiro_session"] {
            let sessions = format!("SELECT count(*) FROM {table}");
            assert_eq!(count(&app, &sessions).await, 0, "{source}");
        }

        let finished = owner.post(&complete).json(&code("p-1")).send().await;
        assert_eq!(finished.status, 200, "{source}: {}", finished.text());
    }
}
