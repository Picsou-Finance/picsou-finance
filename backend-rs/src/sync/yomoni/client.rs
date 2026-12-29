use std::collections::HashSet;
use std::time::Duration;

use chrono::NaiveDate;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, StatusCode};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::ledger::bank_import::{clip, fits_ledger_amount};
use crate::ledger::instrument::normalize_isin;
use crate::ledger::model::RecurringCadence;
use crate::ledger::sync_values::lines_close;
use crate::native_sidecars::common::read_capped_bytes;

const CLIENT_ID: &str = "3j13mdv6j1hilb53thbf2bbk58";
const COGNITO_CONTENT_TYPE: &str = "application/x-amz-json-1.1";
const COGNITO_INITIATE_TARGET: &str = "AWSCognitoIdentityProviderService.InitiateAuth";
const HOLDING_NAME_MAX: usize = 255;

pub(super) const CODE_INVALID_CREDENTIALS: &str = "INVALID_CREDENTIALS";
pub(super) const CODE_REAUTH_REQUIRED: &str = "REAUTH_REQUIRED";
pub(super) const CODE_AUTH_CHALLENGE: &str = "AUTH_CHALLENGE";
pub(super) const CODE_RATE_LIMITED: &str = "RATE_LIMITED";
pub(super) const CODE_PORTFOLIO_INCOMPLETE: &str = "PORTFOLIO_INCOMPLETE";
pub(super) const CODE_UNSUPPORTED_CONTRACT: &str = "UNSUPPORTED_CONTRACT";

pub(super) fn http_client() -> Client {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .expect("Yomoni HTTP client")
}

fn unavailable() -> AppError {
    AppError::status(
        StatusCode::BAD_GATEWAY,
        "Yomoni could not complete the request.",
    )
}

fn rate_limited() -> AppError {
    AppError::coded(
        StatusCode::TOO_MANY_REQUESTS,
        CODE_RATE_LIMITED,
        "Yomoni rate-limited the request. Try again in a moment.",
    )
}

fn incomplete() -> AppError {
    AppError::coded(
        StatusCode::BAD_GATEWAY,
        CODE_PORTFOLIO_INCOMPLETE,
        "Yomoni returned an incomplete portfolio.",
    )
}

pub(super) fn unsupported() -> AppError {
    AppError::coded(
        StatusCode::UNPROCESSABLE_ENTITY,
        CODE_UNSUPPORTED_CONTRACT,
        "This Yomoni contract type is not supported yet.",
    )
}

pub(super) enum AuthFlow<'a> {
    Login {
        username: &'a str,
        password: &'a str,
    },
    Refresh {
        refresh_token: &'a str,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Tokens {
    pub id_token: String,
    pub refresh_token: Option<String>,
}

pub(super) async fn authenticate(
    client: &Client,
    cognito_url: &str,
    flow: AuthFlow<'_>,
) -> AppResult<Tokens> {
    let (auth_flow, parameters, is_login) = match flow {
        AuthFlow::Login { username, password } => (
            "USER_PASSWORD_AUTH",
            json!({ "USERNAME": username, "PASSWORD": password }),
            true,
        ),
        AuthFlow::Refresh { refresh_token } => (
            "REFRESH_TOKEN_AUTH",
            json!({ "REFRESH_TOKEN": refresh_token }),
            false,
        ),
    };
    let payload = serde_json::to_vec(&json!({
        "AuthFlow": auth_flow,
        "ClientId": CLIENT_ID,
        "AuthParameters": parameters,
    }))
    .map_err(|_| unavailable())?;

    let reply = client
        .post(cognito_url)
        .header(CONTENT_TYPE, COGNITO_CONTENT_TYPE)
        .header("X-Amz-Target", COGNITO_INITIATE_TARGET)
        .body(payload)
        .send()
        .await
        .map_err(|_| unavailable())?;
    let status = reply.status();
    let body = read_capped_bytes(reply, 64 * 1024)
        .await
        .map_err(|_| unavailable())?;
    let data: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);

    if !status.is_success() {
        let kind = data
            .get("__type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .rsplit('#')
            .next();
        if status == StatusCode::TOO_MANY_REQUESTS
            || matches!(
                kind,
                Some("TooManyRequestsException" | "LimitExceededException")
            )
        {
            return Err(rate_limited());
        }
        if matches!(
            kind,
            Some(
                "NotAuthorizedException"
                    | "UserNotFoundException"
                    | "PasswordResetRequiredException"
                    | "UserNotConfirmedException"
            )
        ) {
            return Err(if is_login {
                AppError::coded(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    CODE_INVALID_CREDENTIALS,
                    "Yomoni refused the email or password.",
                )
            } else {
                AppError::coded(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    CODE_REAUTH_REQUIRED,
                    "Yomoni refused the stored session. Sign in again.",
                )
            });
        }
        return Err(unavailable());
    }

    if data
        .get("ChallengeName")
        .and_then(Value::as_str)
        .is_some_and(|name| !name.is_empty())
    {
        return Err(AppError::coded(
            StatusCode::UNPROCESSABLE_ENTITY,
            CODE_AUTH_CHALLENGE,
            "This Yomoni authentication challenge is not supported yet.",
        ));
    }

    serde_json::from_value::<Tokens>(data["AuthenticationResult"].clone())
        .ok()
        .filter(|t| !t.id_token.is_empty())
        .ok_or_else(unavailable)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractKind {
    id: Uuid,
    #[serde(default)]
    fiscal_envelope: Option<String>,
    #[serde(default)]
    partner: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contract {
    id: Uuid,
    amount_euros: Decimal,
    #[serde(default)]
    deposits: Option<Decimal>,
    #[serde(default)]
    opening_date: Option<NaiveDate>,
    #[serde(default)]
    scheduled_payment: Option<ScheduledPayment>,
    #[serde(default)]
    project: Option<ContractProject>,
    #[serde(default)]
    pea_transfer: Option<PeaTransfer>,
}

/// A PEA moved to Yomoni keeps the tax age it had at its former bank.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PeaTransfer {
    #[serde(default)]
    date_anteriorite_fiscale: Option<NaiveDate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScheduledPayment {
    #[serde(default)]
    montant_euros: Option<Decimal>,
    #[serde(default)]
    periodicite: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractProject {
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compartment {
    id: Uuid,
    outstanding: Decimal,
    contribution_withdrawal: Decimal,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Support {
    pub isin: String,
    pub label: String,
    pub date: NaiveDate,
    /// Null on the listed lines of a managed PEA, with `share_price`.
    #[serde(default)]
    pub number_of_shares: Option<Decimal>,
    #[serde(default)]
    pub share_price: Option<Decimal>,
    pub outstanding: Decimal,
}

/// The kinds of contract whose payload an account holder has verified.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Envelope {
    Life,
    Pea,
}

impl Envelope {
    fn of(kind: &ContractKind) -> Option<Self> {
        match (kind.fiscal_envelope.as_deref()?, kind.partner.as_deref()?) {
            ("ASSURANCE_VIE", "SURAVENIR") => Some(Self::Life),
            ("PEA", "CA_TITRES") => Some(Self::Pea),
            _ => None,
        }
    }
}

pub(super) struct Portfolio {
    pub contracts: Vec<Snapshot>,
    /// Contracts of a kind not supported yet, left out of the import.
    pub skipped: Vec<Uuid>,
}

pub(super) struct Snapshot {
    pub id: Uuid,
    pub envelope: Envelope,
    pub label: Option<String>,
    pub total: Decimal,
    pub invested: Decimal,
    pub paid_in: Option<Decimal>,
    pub opened_at: Option<NaiveDate>,
    pub scheduled_payment_eur: Option<Decimal>,
    pub scheduled_payment_cadence: Option<RecurringCadence>,
    pub supports: Vec<Support>,
    /// What the lines of a PEA leave of `total`: Yomoni states no cash line.
    pub cash: Decimal,
    /// Unlisted securities Yomoni lists without counting them in `total`.
    pub unlisted: usize,
}

/// Codes starting with QS stand for unlisted French securities.
const UNLISTED_ISIN_PREFIX: &str = "QS";
/// The largest share of a PEA its lines may leave to idle cash, which Yomoni does not list. A
/// wider gap is taken for a missing line.
const PEA_MAX_CASH_PERCENT: Decimal = Decimal::TEN;

/// Whether the lines account for the compartment: to the cent for life insurance; for a PEA, up
/// to its idle cash.
fn supports_reconcile(envelope: Envelope, sum: Decimal, outstanding: Decimal, lines: i32) -> bool {
    lines_close(sum, outstanding, lines)
        || (envelope == Envelope::Pea
            && sum < outstanding
            && (outstanding - sum) * Decimal::ONE_HUNDRED <= outstanding * PEA_MAX_CASH_PERCENT)
}

fn parse_scheduled_payment(
    payment: Option<&ScheduledPayment>,
) -> (Option<Decimal>, Option<RecurringCadence>) {
    let Some(payment) = payment else {
        return (None, None);
    };
    let (Some(amount), Some(frequency)) = (payment.montant_euros, payment.periodicite.as_deref())
    else {
        return (None, None);
    };
    if amount <= Decimal::ZERO || !fits_ledger_amount(amount) {
        return (None, None);
    }
    let cadence = match frequency.trim().to_ascii_uppercase().as_str() {
        "MENSUEL" | "MONTHLY" => Some(RecurringCadence::Monthly),
        "TRIMESTRIEL" | "QUARTERLY" => Some(RecurringCadence::Quarterly),
        "ANNUEL" | "ANNUAL" | "YEARLY" => Some(RecurringCadence::Yearly),
        _ => None,
    };
    match cadence {
        Some(cadence) => (Some(amount), Some(cadence)),
        None => (None, None),
    }
}

async fn get_json<T: DeserializeOwned>(client: &Client, url: &str, token: &str) -> AppResult<T> {
    let res = client
        .get(url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if res.status() == StatusCode::TOO_MANY_REQUESTS {
        return Err(rate_limited());
    }
    if !res.status().is_success() {
        return Err(unavailable());
    }
    let bytes = read_capped_bytes(res, 4 * 1024 * 1024)
        .await
        .map_err(|_| unavailable())?;
    serde_json::from_slice(&bytes).map_err(|_| incomplete())
}

fn assemble(
    envelope: Envelope,
    contract: Contract,
    compartment: Compartment,
    mut supports: Vec<Support>,
) -> AppResult<Snapshot> {
    let listed_and_unlisted = supports.len();
    if envelope == Envelope::Pea {
        supports.retain(|s| !s.isin.trim().starts_with(UNLISTED_ISIN_PREFIX));
    }
    let unlisted = listed_and_unlisted - supports.len();

    let mut isins = HashSet::new();
    let mut sum = Decimal::ZERO;
    for s in &mut supports {
        s.isin = normalize_isin(&s.isin).ok_or_else(incomplete)?;
        let trimmed = s.label.trim();
        let units_read = match (s.number_of_shares, s.share_price) {
            (Some(units), Some(price)) => [units, price]
                .iter()
                .all(|n| *n >= Decimal::ZERO && fits_ledger_amount(*n)),
            (None, None) => envelope == Envelope::Pea,
            _ => false,
        };
        if !isins.insert(s.isin.clone())
            || trimmed.is_empty()
            || !units_read
            || s.outstanding < Decimal::ZERO
            || !fits_ledger_amount(s.outstanding)
        {
            return Err(incomplete());
        }
        s.label = clip(trimmed, HOLDING_NAME_MAX);
        sum = sum.checked_add(s.outstanding).ok_or_else(incomplete)?;
    }

    if contract.amount_euros < Decimal::ZERO
        || compartment.outstanding < Decimal::ZERO
        || !fits_ledger_amount(contract.amount_euros)
        || !fits_ledger_amount(compartment.outstanding)
        || !fits_ledger_amount(compartment.contribution_withdrawal)
        || (supports.is_empty()
            && (!contract.amount_euros.is_zero() || !compartment.outstanding.is_zero()))
        || !supports_reconcile(
            envelope,
            sum,
            compartment.outstanding,
            supports.len() as i32,
        )
        || !lines_close(compartment.outstanding, contract.amount_euros, 1)
    {
        return Err(incomplete());
    }

    let paid_in = contract
        .deposits
        // Yomoni can state 0 on a funded contract: less than the net invested is no gross total.
        .filter(|d| {
            *d >= Decimal::ZERO
                && *d >= compartment.contribution_withdrawal
                && fits_ledger_amount(*d)
        });
    let (scheduled_payment_eur, scheduled_payment_cadence) =
        parse_scheduled_payment(contract.scheduled_payment.as_ref());
    let label = contract
        .project
        .and_then(|p| p.label)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let min_opened_at = NaiveDate::from_ymd_opt(1900, 1, 1).expect("valid date");
    let opened_at = contract
        .pea_transfer
        .and_then(|t| t.date_anteriorite_fiscale)
        .into_iter()
        .chain(contract.opening_date)
        .filter(|d| *d > min_opened_at)
        .min();

    Ok(Snapshot {
        id: contract.id,
        envelope,
        label,
        total: contract.amount_euros,
        invested: compartment.contribution_withdrawal,
        paid_in,
        opened_at,
        scheduled_payment_eur,
        scheduled_payment_cadence,
        cash: match envelope {
            Envelope::Life => Decimal::ZERO,
            Envelope::Pea => (contract.amount_euros - sum).max(Decimal::ZERO),
        },
        supports,
        unlisted,
    })
}

pub(super) async fn fetch(client: &Client, api_base: &str, token: &str) -> AppResult<Portfolio> {
    let base = api_base.trim_end_matches('/');
    // Read in full only once its kind is known: nothing is verified about the shape of the others.
    let contracts: Vec<Value> = get_json(client, &format!("{base}/v2/contracts"), token).await?;
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(contracts.len());
    let mut skipped = Vec::new();
    for contract in contracts {
        let kind = ContractKind::deserialize(&contract).map_err(|_| incomplete())?;
        let id = kind.id;
        if !seen.insert(id) {
            return Err(incomplete());
        }
        let Some(envelope) = Envelope::of(&kind) else {
            skipped.push(id);
            continue;
        };
        let contract: Contract = serde_json::from_value(contract).map_err(|_| incomplete())?;
        let compartments: Vec<Value> = get_json(
            client,
            &format!("{base}/v2/contracts/{id}/compartments"),
            token,
        )
        .await?;
        let compartment = match <[Value; 1]>::try_from(compartments) {
            Ok([only]) if only["type"] == "DISCRETIONARY" && only["status"] == "USED" => only,
            _ => {
                skipped.push(id);
                continue;
            }
        };
        let compartment: Compartment =
            serde_json::from_value(compartment).map_err(|_| incomplete())?;
        let supports: Vec<Support> = get_json(
            client,
            &format!(
                "{base}/contracts/{id}/compartments/{}/supports",
                compartment.id
            ),
            token,
        )
        .await?;
        result.push(assemble(envelope, contract, compartment, supports)?);
    }
    if result.is_empty() {
        return Err(if skipped.is_empty() {
            incomplete()
        } else {
            unsupported()
        });
    }
    Ok(Portfolio {
        contracts: result,
        skipped,
    })
}

#[cfg(test)]
mod tests;
