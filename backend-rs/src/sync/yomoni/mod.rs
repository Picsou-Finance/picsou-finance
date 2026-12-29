//! Native Yomoni connector (assurance-vie and managed PEA): Cognito authentication (refresh token
//! encrypted at rest) and JSON portfolio reads over HTTPS. A rotated grant is saved before reading
//! balances.
//! Only a complete, reconciled portfolio opens the financial import transaction.

mod client;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::Auth;
use crate::db::{self, AsDbHandle, DbFromRow, DbHandle};
use crate::error::{AppError, AppResult, Problem};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::bank_import::clip;
use crate::ledger::model::{
    AccountType, HoldingDraft, YOMONI_LIFE_EXTERNAL_ID_PREFIX, YOMONI_PEA_EXTERNAL_ID_PREFIX,
};
use crate::ledger::sidecar::{SourceSyncResult, SyncStatus};
use crate::ledger::{holdings, members, snapshots};
use crate::routes::Routes;

use client::{AuthFlow, CODE_REAUTH_REQUIRED, Envelope, Portfolio, Snapshot};

/// Source name in MemberSyncService and MCP sync status.
pub const SOURCE: &str = "yomoni";
/// Stamped on every imported Yomoni contract.
pub const PROVIDER: &str = "Yomoni";
pub const STATUS_CONNECTED: &str = "CONNECTED";
pub const STATUS_ERROR: &str = "ERROR";
pub const STATUS_REAUTH_REQUIRED: &str = "REAUTH_REQUIRED";

const ACCOUNT_NAME_MAX: usize = 100;
const ACCOUNT_COLOR: &str = "#0ea5e9";

impl Envelope {
    fn account_name(self) -> &'static str {
        match self {
            Self::Life => "Yomoni Assurance-Vie",
            Self::Pea => "Yomoni PEA",
        }
    }

    fn account_type(self) -> AccountType {
        match self {
            Self::Life => AccountType::AssuranceVie,
            Self::Pea => AccountType::Pea,
        }
    }

    fn external_id_prefix(self) -> &'static str {
        match self {
            Self::Life => YOMONI_LIFE_EXTERNAL_ID_PREFIX,
            Self::Pea => YOMONI_PEA_EXTERNAL_ID_PREFIX,
        }
    }
}

/// The Yomoni connector's shared HTTP client, held as `state.sync.yomoni`.
pub struct Hooks {
    http: reqwest::Client,
}

impl Hooks {
    pub fn new() -> Self {
        Self {
            http: client::http_client(),
        }
    }
}

impl Default for Hooks {
    fn default() -> Self {
        Self::new()
    }
}

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/yomoni/connect", connect)
        .post("/api/yomoni/sync", sync)
        .get("/api/yomoni/status", status)
        .delete("/api/yomoni/connection", disconnect);
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}

impl Validate for Credentials {
    fn validate(&self, errors: &mut Errors) {
        errors.not_blank("username", Some(&self.username)).size(
            "username",
            Some(&self.username),
            1,
            320,
        );
        errors.not_blank("password", Some(&self.password)).size(
            "password",
            Some(&self.password),
            1,
            1024,
        );
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionStatusResponse {
    connected: bool,
    status: Option<String>,
    last_synced_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncResponse {
    contracts: usize,
    /// Contracts of a kind not supported yet, left out.
    skipped_contracts: usize,
    /// Unlisted securities Yomoni lists outside the value of the imported contracts, left out.
    unlisted_lines: usize,
}

#[derive(DbFromRow)]
struct Session {
    refresh_token: String,
    revision: String,
    status: String,
}

async fn load_session(db: &db::Db, member_id: i64) -> AppResult<Option<Session>> {
    Ok(db::query_as(
        "SELECT refresh_token, revision, status FROM yomoni_connection WHERE member_id = $1",
    )
    .bind(member_id)
    .fetch_optional(db)
    .await?)
}

fn check_rate_limit(state: &AppState, ip: &ClientIp) -> AppResult<()> {
    if state
        .limits
        .try_consume(&policies::YOMONI_REQUEST, &ip.as_java_string())
    {
        return Ok(());
    }
    Err(AppError::Problem(Problem::with_detail(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many Yomoni requests. Please wait a moment before trying again.",
    )))
}

async fn mark_status(
    db: &db::Db,
    member_id: i64,
    revision: &str,
    status: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let res = db::query(
        "UPDATE yomoni_connection SET status = $3, updated_at = $4, \
         revision = CASE WHEN $3 = 'REAUTH_REQUIRED' THEN $5 ELSE revision END \
         WHERE member_id = $1 AND revision = $2",
    )
    .bind(member_id)
    .bind(revision)
    .bind(status)
    .bind(now)
    .bind(uuid::Uuid::new_v4().to_string())
    .execute(db)
    .await?;
    if res.rows_affected() != 1 {
        return Err(superseded_sync());
    }
    Ok(())
}

fn superseded_sync() -> AppError {
    AppError::status(
        StatusCode::CONFLICT,
        "The Yomoni connection changed during the sync. Retry the sync.",
    )
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<axum::Json<ConnectionStatusResponse>> {
    let row: Option<(String, Option<DateTime<Utc>>)> =
        db::query_as("SELECT status, last_synced_at FROM yomoni_connection WHERE member_id = $1")
            .bind(auth.member_id)
            .fetch_optional(&state.db)
            .await?;
    Ok(axum::Json(match row {
        Some((status, last_synced_at)) => ConnectionStatusResponse {
            connected: true,
            status: Some(status),
            last_synced_at,
        },
        None => ConnectionStatusResponse {
            connected: false,
            status: None,
            last_synced_at: None,
        },
    }))
}

/// Authenticates with Cognito, validates and reads the portfolio, then stores the encrypted
/// refresh token and writes the accounts in one transaction. An explicit connect always
/// supersedes any previous session revision for the member.
async fn connect(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(body): Json<Credentials>,
) -> AppResult<axum::Json<SyncResponse>> {
    check_rate_limit(&state, &ip)?;
    let attempt = uuid::Uuid::new_v4().to_string();
    db::query("INSERT INTO yomoni_connect_attempt (member_id, nonce) VALUES ($1, $2) ON CONFLICT (member_id) DO UPDATE SET nonce = EXCLUDED.nonce")
        .bind(auth.member_id).bind(&attempt).execute(&state.db).await?;
    let result = finish_connect(&state, auth.member_id, body, &attempt).await;
    if result.is_err() {
        db::query("DELETE FROM yomoni_connect_attempt WHERE member_id = $1 AND nonce = $2")
            .bind(auth.member_id)
            .bind(&attempt)
            .execute(&state.db)
            .await?;
    }
    result
}

async fn finish_connect(
    state: &AppState,
    member_id: i64,
    body: Credentials,
    attempt: &str,
) -> AppResult<axum::Json<SyncResponse>> {
    let cognito_url = state.config.sync_url("yomoni-cognito");
    let api_url = state.config.sync_url("yomoni-api");
    let tokens = client::authenticate(
        &state.sync.yomoni.http,
        cognito_url,
        AuthFlow::Login {
            username: body.username.trim(),
            password: &body.password,
        },
    )
    .await?;
    let refresh = tokens
        .refresh_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            AppError::status(
                StatusCode::BAD_GATEWAY,
                "Yomoni did not issue a refresh token.",
            )
        })?;
    let portfolio = client::fetch(&state.sync.yomoni.http, api_url, &tokens.id_token).await?;
    let encrypted = state.crypto.encrypt(&refresh)?;
    let response = commit_connect(state, member_id, attempt, &encrypted, &portfolio).await?;
    tracing::info!(
        "Yomoni connected for member {}: {} contract(s) synced",
        member_id,
        response.contracts
    );
    Ok(axum::Json(response))
}

async fn sync(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
) -> AppResult<axum::Json<SyncResponse>> {
    check_rate_limit(&state, &ip)?;
    Ok(axum::Json(resync(&state, auth.member_id).await?))
}

/// Scheduler and Sync All entry point: reports failures instead of returning HTTP errors.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    match resync(state, member_id).await {
        Ok(_) => SourceSyncResult {
            source: SOURCE.to_owned(),
            status: SyncStatus::Synced,
            message: String::new(),
        },
        Err(AppError::NotFound(_)) => SourceSyncResult {
            source: SOURCE.to_owned(),
            status: SyncStatus::SkippedNotConnected,
            message: "No Yomoni connection".to_owned(),
        },
        Err(AppError::Coded { code, detail, .. }) if code == CODE_REAUTH_REQUIRED => {
            SourceSyncResult {
                source: SOURCE.to_owned(),
                status: SyncStatus::NeedsReauth,
                message: detail,
            }
        }
        Err(AppError::Coded { code, .. }) => {
            tracing::warn!("Yomoni scheduled sync failed for member {member_id} (code={code})");
            SourceSyncResult {
                source: SOURCE.to_owned(),
                status: SyncStatus::Failed,
                message: "Yomoni sync failed".to_owned(),
            }
        }
        Err(_) => {
            tracing::warn!("Yomoni scheduled sync failed for member {member_id}");
            SourceSyncResult {
                source: SOURCE.to_owned(),
                status: SyncStatus::Failed,
                message: "Yomoni sync failed".to_owned(),
            }
        }
    }
}

async fn resync(state: &AppState, member_id: i64) -> AppResult<SyncResponse> {
    let mut current = load_session(&state.db, member_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Yomoni connection not found.".into()))?;
    if current.status == STATUS_REAUTH_REQUIRED {
        return Err(AppError::coded(
            StatusCode::UNPROCESSABLE_ENTITY,
            CODE_REAUTH_REQUIRED,
            "Yomoni refused the stored session. Sign in again.",
        ));
    }
    let result = refresh_and_import(state, member_id, &mut current).await;
    if let Err(err) = &result {
        let status = if matches!(err, AppError::Coded { code, .. } if code == CODE_REAUTH_REQUIRED)
        {
            STATUS_REAUTH_REQUIRED
        } else {
            STATUS_ERROR
        };
        mark_status(
            &state.db,
            member_id,
            &current.revision,
            status,
            state.clock.now(),
        )
        .await?;
    }
    result
}

async fn refresh_and_import(
    state: &AppState,
    member_id: i64,
    current: &mut Session,
) -> AppResult<SyncResponse> {
    let refresh = state.crypto.decrypt(&current.refresh_token).map_err(|_| {
        tracing::error!("Yomoni: stored refresh token unreadable for member {member_id}");
        AppError::coded(
            StatusCode::UNPROCESSABLE_ENTITY,
            CODE_REAUTH_REQUIRED,
            "Could not decrypt the stored Yomoni session. Sign in again.",
        )
    })?;
    let tokens = client::authenticate(
        &state.sync.yomoni.http,
        state.config.sync_url("yomoni-cognito"),
        AuthFlow::Refresh {
            refresh_token: &refresh,
        },
    )
    .await?;
    // The old token may already be invalid. Commit a changed grant before reading
    // balances so a failed read or a rolled-back snapshot cannot discard it.
    if let Some(next) = tokens
        .refresh_token
        .filter(|s| !s.trim().is_empty() && *s != refresh)
    {
        let encrypted = state.crypto.encrypt(&next)?;
        let revision = uuid::Uuid::new_v4().to_string();
        let saved = db::query(
            "UPDATE yomoni_connection SET refresh_token = $3, revision = $4, updated_at = $5 \
             WHERE member_id = $1 AND revision = $2",
        )
        .bind(member_id)
        .bind(&current.revision)
        .bind(&encrypted)
        .bind(&revision)
        .bind(state.clock.now())
        .execute(&state.db)
        .await?;
        if saved.rows_affected() != 1 {
            return Err(superseded_sync());
        }
        // Both failure reporting and import must now target this revision.
        current.revision = revision;
        current.refresh_token = encrypted;
    }
    let portfolio = client::fetch(
        &state.sync.yomoni.http,
        state.config.sync_url("yomoni-api"),
        &tokens.id_token,
    )
    .await?;
    let response = commit_resync(state, member_id, &current.revision, &portfolio).await?;
    tracing::info!(
        "Yomoni sync complete for member {member_id}: {} contract(s) updated, {} not supported, \
         {} unlisted line(s) left out",
        response.contracts,
        response.skipped_contracts,
        response.unlisted_lines
    );
    Ok(response)
}

async fn commit_connect(
    state: &AppState,
    member_id: i64,
    attempt: &str,
    encrypted: &str,
    portfolio: &Portfolio,
) -> AppResult<SyncResponse> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    let claimed =
        db::query("DELETE FROM yomoni_connect_attempt WHERE member_id = $1 AND nonce = $2")
            .bind(member_id)
            .bind(attempt)
            .execute(&mut tx)
            .await?;
    if claimed.rows_affected() != 1 {
        return Err(AppError::status(
            StatusCode::CONFLICT,
            "The Yomoni sign-in was cancelled or replaced.",
        ));
    }
    let now = state.clock.now();
    let imported = write_portfolio(state, &mut tx.as_handle(), member_id, portfolio, now).await?;
    if imported.contracts == 0 {
        return Err(AppError::coded(
            StatusCode::UNPROCESSABLE_ENTITY,
            "NO_IMPORTABLE_CONTRACT",
            "There are no Yomoni contracts available to import.",
        ));
    }
    let revision = uuid::Uuid::new_v4().to_string();
    db::query(
        "INSERT INTO yomoni_connection \
         (member_id, refresh_token, revision, status, last_synced_at, created_at, updated_at) \
         VALUES ($1, $2, $3, 'CONNECTED', $4, $4, $4) \
         ON CONFLICT (member_id) DO UPDATE SET \
         refresh_token = EXCLUDED.refresh_token, \
         revision = EXCLUDED.revision, \
         status = 'CONNECTED', \
         last_synced_at = EXCLUDED.last_synced_at, \
         updated_at = EXCLUDED.updated_at",
    )
    .bind(member_id)
    .bind(encrypted)
    .bind(&revision)
    .bind(now)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    Ok(imported)
}

async fn commit_resync(
    state: &AppState,
    member_id: i64,
    expected_revision: &str,
    portfolio: &Portfolio,
) -> AppResult<SyncResponse> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    let now = state.clock.now();
    let next_revision = uuid::Uuid::new_v4().to_string();
    let claimed = db::query(
        "UPDATE yomoni_connection \
         SET revision = $2, status = 'CONNECTED', last_synced_at = $3, updated_at = $3 \
         WHERE member_id = $1 AND revision = $4",
    )
    .bind(member_id)
    .bind(&next_revision)
    .bind(now)
    .bind(expected_revision)
    .execute(&mut tx)
    .await?;
    if claimed.rows_affected() != 1 {
        return Err(superseded_sync());
    }
    let imported = write_portfolio(state, &mut tx.as_handle(), member_id, portfolio, now).await?;
    tx.commit().await?;
    Ok(imported)
}

async fn write_portfolio(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    portfolio: &Portfolio,
    now: DateTime<Utc>,
) -> AppResult<SyncResponse> {
    // An account already imported must not go stale in silence once Yomoni changes its contract
    // into one Picsou cannot read.
    for id in &portfolio.skipped {
        for envelope in [Envelope::Life, Envelope::Pea] {
            let external = format!("{}{id}", envelope.external_id_prefix());
            if let Some(account) =
                accounts::find_by_external_id_and_member(&mut *conn, &external, member_id).await?
                && !accounts::kept_by_hand(&account, PROVIDER)
            {
                return Err(client::unsupported());
            }
        }
    }
    let mut imported = SyncResponse {
        contracts: 0,
        skipped_contracts: portfolio.skipped.len(),
        unlisted_lines: 0,
    };
    for contract in &portfolio.contracts {
        let alike = portfolio
            .contracts
            .iter()
            .filter(|c| c.envelope == contract.envelope)
            .count();
        if write_contract(state, conn, member_id, contract, alike, now).await? {
            imported.contracts += 1;
            imported.unlisted_lines += contract.unlisted;
        }
    }
    Ok(imported)
}

fn account_name(contract: &Snapshot, contract_count: usize) -> String {
    if let Some(label) = contract.label.as_deref() {
        return clip(label, ACCOUNT_NAME_MAX);
    }
    let name = contract.envelope.account_name();
    if contract_count == 1 {
        name.to_owned()
    } else {
        let short = &contract.id.simple().to_string()[..8];
        clip(&format!("{name} {short}"), ACCOUNT_NAME_MAX)
    }
}

async fn write_contract(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    c: &Snapshot,
    contract_count: usize,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let external = format!("{}{}", c.envelope.external_id_prefix(), c.id);
    let mut account = match accounts::find_by_external_id_and_member(
        &mut *conn, &external, member_id,
    )
    .await?
    {
        // Counted though nothing is written: a sign-in is refused only when no contract has an
        // account, and this one has.
        Some(existing) if accounts::kept_by_hand(&existing, PROVIDER) => return Ok(true),
        Some(existing) => existing,
        None => {
            if accounts::exists_soft_deleted_by_external_id(&mut *conn, &external, member_id)
                .await?
            {
                tracing::info!(
                    "Yomoni: skipping resurrection of soft-deleted contract for member {member_id}"
                );
                return Ok(false);
            }
            let mut draft = NewAccount::new(
                member_id,
                account_name(c, contract_count),
                c.envelope.account_type(),
            );
            draft.color = ACCOUNT_COLOR.to_owned();
            accounts::insert(&mut *conn, &draft, now).await?
        }
    };
    account.external_account_id = Some(external);
    account.provider = Some(PROVIDER.to_owned());
    account.is_manual = false;
    account.currency = "EUR".to_owned();
    account.current_balance = c.total;
    account.cash_balance = Some(c.cash);
    account.provider_invested_eur = Some(c.invested);
    account.provider_paid_in_eur = c.paid_in;
    account.scheduled_payment_eur = c.scheduled_payment_eur;
    account.scheduled_payment_cadence = c.scheduled_payment_cadence;
    if account.opened_at.is_none() {
        account.opened_at = c.opened_at;
    }
    account.last_synced_at = Some(now);
    let saved = accounts::update(&mut *conn, &account, now).await?;

    let lines: Vec<HoldingDraft> = c
        .supports
        .iter()
        .map(|s| HoldingDraft {
            ticker: s.isin.clone(),
            isin: Some(s.isin.clone()),
            name: Some(s.label.clone()),
            // Without its number of units, a line keeps the value Yomoni gives it.
            quantity: s.number_of_shares.unwrap_or_default(),
            current_price: s.share_price,
            quote_currency: Some("EUR".into()),
            provider_value_eur: Some(s.outstanding),
            provider_price_date: Some(s.date),
            last_synced_at: Some(now),
            ..Default::default()
        })
        .collect();
    holdings::replace_all(&mut *conn, saved.id, &lines, now).await?;
    snapshots::upsert(
        conn,
        saved.id,
        c.total,
        c.invested,
        state.clock.today(),
        now,
    )
    .await?;
    Ok(true)
}

/// Removes the member's stored Yomoni refresh token; imported accounts stay.
pub async fn delete_connection(db: &mut DbHandle<'_>, member_id: i64) -> sqlx::Result<bool> {
    db::query("DELETE FROM yomoni_connect_attempt WHERE member_id = $1")
        .bind(member_id)
        .execute(&mut *db)
        .await?;
    let deleted = db::query("DELETE FROM yomoni_connection WHERE member_id = $1")
        .bind(member_id)
        .execute(db)
        .await?
        .rows_affected()
        > 0;
    if deleted {
        tracing::info!("Yomoni connection cleared for member {member_id}");
    }
    Ok(deleted)
}

async fn disconnect(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, auth.member_id).await?;
    delete_connection(&mut tx.as_handle(), auth.member_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
