use super::*;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn cognito_login_refresh_revocation_rate_limit_and_challenge() {
    let mock = MockServer::start().await;
    let client = http_client();

    // Login sends application/x-amz-json-1.1 (never overwritten to application/json).
    Mock::given(method("POST"))
        .and(header("content-type", COGNITO_CONTENT_TYPE))
        .and(header("x-amz-target", COGNITO_INITIATE_TARGET))
        .and(body_partial_json(json!({
            "AuthFlow": "USER_PASSWORD_AUTH",
            "ClientId": CLIENT_ID,
            "AuthParameters": {"USERNAME": "fixture@example.com", "PASSWORD": "fixture-password"},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AuthenticationResult": {"IdToken": "id-1", "RefreshToken": "refresh-1"}
        })))
        .expect(1)
        .mount(&mock)
        .await;
    let login = authenticate(
        &client,
        &mock.uri(),
        AuthFlow::Login {
            username: "fixture@example.com",
            password: "fixture-password",
        },
    )
    .await
    .unwrap();
    assert_eq!(login.id_token, "id-1");
    assert_eq!(login.refresh_token.as_deref(), Some("refresh-1"));

    // Refresh preserves exact Cognito Content-Type and handles non-rotating refresh tokens.
    mock.reset().await;
    Mock::given(method("POST"))
        .and(header("content-type", COGNITO_CONTENT_TYPE))
        .and(header("x-amz-target", COGNITO_INITIATE_TARGET))
        .and(body_partial_json(json!({
            "AuthFlow": "REFRESH_TOKEN_AUTH",
            "ClientId": CLIENT_ID,
            "AuthParameters": {"REFRESH_TOKEN": "refresh-1"},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AuthenticationResult": {"IdToken": "id-2"}
        })))
        .expect(1)
        .mount(&mock)
        .await;
    let refreshed = authenticate(
        &client,
        &mock.uri(),
        AuthFlow::Refresh {
            refresh_token: "refresh-1",
        },
    )
    .await
    .unwrap();
    assert_eq!(refreshed.id_token, "id-2");
    assert!(refreshed.refresh_token.is_none());

    // Wrong credentials on login -> INVALID_CREDENTIALS (422); on refresh -> REAUTH_REQUIRED (422).
    mock.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "__type": "NotAuthorizedException"
        })))
        .mount(&mock)
        .await;
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Login {
                username: "fixture@example.com",
                password: "wrong",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_INVALID_CREDENTIALS
    ));
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Refresh {
                refresh_token: "revoked",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_REAUTH_REQUIRED
    ));

    // Cognito throttling -> RATE_LIMITED (429), not REAUTH_REQUIRED.
    mock.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "__type": "TooManyRequestsException"
        })))
        .mount(&mock)
        .await;
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Refresh {
                refresh_token: "refresh-1",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::TOO_MANY_REQUESTS,
            code,
            ..
        }) if code == CODE_RATE_LIMITED
    ));

    // Unsupported Cognito MFA/challenge -> AUTH_CHALLENGE (422).
    mock.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ChallengeName": "SMS_MFA"
        })))
        .mount(&mock)
        .await;
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Login {
                username: "fixture@example.com",
                password: "fixture-password",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_AUTH_CHALLENGE
    ));
}

async fn stub_get(server: &MockServer, route: &str, data: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .and(header("authorization", "Bearer fixture"))
        .respond_with(ResponseTemplate::new(200).set_body_json(data))
        .mount(server)
        .await;
}

#[tokio::test]
async fn reads_contract_metadata_and_rejects_incomplete_or_unsupported_portfolios() {
    let client = http_client();
    let contract = Uuid::from_u128(1);
    let pocket = Uuid::from_u128(2);

    // Complete Suravenir assurance-vie contract with metadata.
    let mock = MockServer::start().await;
    stub_get(
        &mock,
        "/v2/contracts",
        json!([{
            "id": contract,
            "partner": "SURAVENIR",
            "fiscalEnvelope": "ASSURANCE_VIE",
            "amountEuros": 12.5,
            "deposits": 10.0,
            "openingDate": "2024-03-15",
            "scheduledPayment": { "montantEuros": 50.0, "periodicite": "MENSUEL" },
            "project": { "label": "Epargne long terme" }
        }]),
    )
    .await;
    stub_get(
        &mock,
        &format!("/v2/contracts/{contract}/compartments"),
        json!([{
            "id": pocket,
            "type": "DISCRETIONARY",
            "status": "USED",
            "outstanding": 12.5,
            "contributionWithdrawal": 10.0
        }]),
    )
    .await;
    stub_get(
        &mock,
        &format!("/contracts/{contract}/compartments/{pocket}/supports"),
        json!([{
            "isin": " fr0000120271 ",
            "label": "  Synthetic support  ",
            "numberOfShares": 2,
            "sharePrice": 6.25,
            "outstanding": 12.5,
            "date": "2026-01-01"
        }]),
    )
    .await;

    let snapshots = fetch(&client, &mock.uri(), "fixture")
        .await
        .unwrap()
        .contracts;
    assert_eq!(snapshots.len(), 1);
    let snap = &snapshots[0];
    assert_eq!(snap.label.as_deref(), Some("Epargne long terme"));
    assert_eq!(snap.total, Decimal::new(125, 1));
    assert_eq!(snap.invested, Decimal::TEN);
    assert_eq!(snap.paid_in, Some(Decimal::TEN));
    assert_eq!(snap.opened_at, NaiveDate::from_ymd_opt(2024, 3, 15));
    assert_eq!(snap.scheduled_payment_eur, Some(Decimal::new(50, 0)));
    assert_eq!(
        snap.scheduled_payment_cadence,
        Some(RecurringCadence::Monthly)
    );
    assert_eq!(snap.supports[0].isin, "FR0000120271");
    assert_eq!(snap.supports[0].label, "Synthetic support");

    // Missing holdings with non-zero balance -> PORTFOLIO_INCOMPLETE.
    let incomplete_mock = MockServer::start().await;
    stub_get(
        &incomplete_mock,
        "/v2/contracts",
        json!([{"id": contract, "partner": "SURAVENIR", "fiscalEnvelope": "ASSURANCE_VIE", "amountEuros": 12.5}]),
    )
    .await;
    stub_get(
        &incomplete_mock,
        &format!("/v2/contracts/{contract}/compartments"),
        json!([{"id": pocket, "type": "DISCRETIONARY", "status": "USED", "outstanding": 12.5, "contributionWithdrawal": 10}]),
    )
    .await;
    stub_get(
        &incomplete_mock,
        &format!("/contracts/{contract}/compartments/{pocket}/supports"),
        json!([]),
    )
    .await;
    assert!(matches!(
        fetch(&client, &incomplete_mock.uri(), "fixture").await,
        Err(AppError::Coded { code, .. }) if code == CODE_PORTFOLIO_INCOMPLETE
    ));

    // Nothing but an unsupported contract -> UNSUPPORTED_CONTRACT (422).
    let unsupported_mock = MockServer::start().await;
    stub_get(
        &unsupported_mock,
        "/v2/contracts",
        json!([{"id": contract, "partner": "OTHER_BANK", "fiscalEnvelope": "PEA", "amountEuros": 12.5}]),
    )
    .await;
    assert!(matches!(
        fetch(&client, &unsupported_mock.uri(), "fixture").await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_UNSUPPORTED_CONTRACT
    ));

    // Sentinel openingDate <= 1900-01-01 is dropped instead of failing ck_account_opened_at.
    let sentinel_mock = MockServer::start().await;
    stub_get(
        &sentinel_mock,
        "/v2/contracts",
        json!([{
            "id": contract,
            "partner": "SURAVENIR",
            "fiscalEnvelope": "ASSURANCE_VIE",
            "amountEuros": 12.5,
            "openingDate": "1900-01-01"
        }]),
    )
    .await;
    stub_get(
        &sentinel_mock,
        &format!("/v2/contracts/{contract}/compartments"),
        json!([{
            "id": pocket,
            "type": "DISCRETIONARY",
            "status": "USED",
            "outstanding": 12.5,
            "contributionWithdrawal": 10.0
        }]),
    )
    .await;
    stub_get(
        &sentinel_mock,
        &format!("/contracts/{contract}/compartments/{pocket}/supports"),
        json!([{
            "isin": "FR0000120271",
            "label": "Synthetic support",
            "numberOfShares": 2,
            "sharePrice": 6.25,
            "outstanding": 12.5,
            "date": "2026-01-01"
        }]),
    )
    .await;
    let sentinel = fetch(&client, &sentinel_mock.uri(), "fixture")
        .await
        .unwrap()
        .contracts;
    assert_eq!(sentinel[0].opened_at, None);
}

/// A listed line as Yomoni gives it in a managed PEA: a value, neither units nor price.
fn pea_line(isin: &str, value: i64) -> Value {
    json!({ "isin": isin, "label": "Synthetic ETF", "numberOfShares": null, "sharePrice": null,
            "outstanding": value, "date": "2026-01-01" })
}

fn unlisted_line(value: i64) -> Value {
    json!({ "isin": "QS0000000018", "label": "Synthetic company", "numberOfShares": 10,
            "sharePrice": value / 10, "outstanding": value, "date": "2026-01-01" })
}

async fn read_pea(lines: Value) -> AppResult<Portfolio> {
    let used = json!([{ "id": Uuid::from_u128(2), "type": "DISCRETIONARY", "status": "USED",
                        "outstanding": 1000, "contributionWithdrawal": 800 }]);
    read_pea_of(used, lines).await
}

/// The PEA next to a contract of an unknown kind, which leaves out everything but its id.
async fn read_pea_of(compartments: Value, lines: Value) -> AppResult<Portfolio> {
    let (contract, pocket) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let mock = MockServer::start().await;
    stub_get(
        &mock,
        "/v2/contracts",
        json!([{
            "id": contract, "partner": "CA_TITRES", "fiscalEnvelope": "PEA",
            "amountEuros": 1000, "deposits": 0, "openingDate": "2024-05-01",
            "peaTransfer": { "dateAnterioriteFiscale": "2015-02-01", "montantInitial": 1 }
        }, {
            "id": Uuid::from_u128(3), "partner": null, "fiscalEnvelope": "OTHER",
            "amountEuros": null, "openingDate": "soon"
        }]),
    )
    .await;
    stub_get(
        &mock,
        &format!("/v2/contracts/{contract}/compartments"),
        compartments,
    )
    .await;
    stub_get(
        &mock,
        &format!("/contracts/{contract}/compartments/{pocket}/supports"),
        lines,
    )
    .await;
    fetch(&http_client(), &mock.uri(), "fixture").await
}

#[tokio::test]
async fn a_managed_pea_is_read_without_units_nor_its_unlisted_securities() {
    let portfolio = read_pea(json!([
        pea_line("FR0000120271", 700),
        pea_line("LU1681043599", 290),
        unlisted_line(5000)
    ]))
    .await
    .unwrap();

    assert_eq!(portfolio.skipped, [Uuid::from_u128(3)]);
    let pea = &portfolio.contracts[0];
    assert_eq!(pea.envelope, Envelope::Pea);
    assert_eq!(pea.total, Decimal::from(1000));
    assert_eq!(pea.invested, Decimal::from(800));
    assert_eq!(pea.supports.len(), 2);
    assert_eq!(pea.supports[0].number_of_shares, None);
    assert_eq!(pea.unlisted, 1);
    assert_eq!(pea.cash, Decimal::TEN);
    // A total paid in below the net invested amount is not one.
    assert_eq!(pea.paid_in, None);
    // The tax age of a transferred PEA goes back to its first bank.
    assert_eq!(pea.opened_at, NaiveDate::from_ymd_opt(2015, 2, 1));
}

#[tokio::test]
async fn a_contract_without_a_single_active_discretionary_compartment_is_not_supported() {
    let pocket = |kind: &str, status: &str| {
        json!({ "id": Uuid::from_u128(2), "type": kind, "status": status, "outstanding": 1000,
                "contributionWithdrawal": 800 })
    };
    for compartments in [
        json!([]),
        json!([pocket("FREE", "USED")]),
        json!([pocket("DISCRETIONARY", "CLOSED")]),
        json!([{ "id": null, "type": "FREE", "status": null, "outstanding": null }]),
        json!([
            pocket("DISCRETIONARY", "USED"),
            pocket("DISCRETIONARY", "USED")
        ]),
    ] {
        let read = read_pea_of(
            compartments.clone(),
            json!([pea_line("FR0000120271", 1000)]),
        )
        .await;
        assert!(
            matches!(read, Err(AppError::Coded { code, .. }) if code == CODE_UNSUPPORTED_CONTRACT),
            "{compartments}"
        );
    }
}

#[tokio::test]
async fn a_pea_whose_lines_leave_more_than_idle_cash_is_incomplete() {
    for (case, lines) in [
        ("missing line", json!([pea_line("FR0000120271", 700)])),
        (
            "listed lines above the total",
            json!([pea_line("FR0000120271", 700), pea_line("LU1681043599", 400)]),
        ),
        ("unlisted lines only", json!([unlisted_line(1000)])),
        (
            "units without a price",
            json!([{ "isin": "FR0000120271", "label": "Synthetic ETF", "numberOfShares": 1,
                     "sharePrice": null, "outstanding": 1000, "date": "2026-01-01" }]),
        ),
    ] {
        assert!(
            matches!(read_pea(lines).await, Err(AppError::Coded { code, .. }) if code == CODE_PORTFOLIO_INCOMPLETE),
            "{case}"
        );
    }
}
