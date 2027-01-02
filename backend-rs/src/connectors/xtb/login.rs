//! The XTB sign-in. The sidecar types the member's login on XTB's own page in a Firefox no one
//! sees, then waits for the one-time code when XTB sends one. With `remember` the login is stored
//! encrypted and this Firefox joins the member's trusted browsers at XTB, so a sync that finds its
//! session expired signs in again by itself.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::sync::{BANK, client, http, template};
use crate::AppState;
use crate::connectors::sidecar::flow::non_blank;
use crate::connectors::sidecar::pending::{Pending, PendingLogins};
use crate::connectors::sidecar::session;
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::web::{SidecarInitiate, SidecarSessionState};
use crate::connectors::sidecar::{
    AuthInitResponse, CallError, JobResult, SessionStatusResponse, SyncError, SyncJob,
};
use crate::error::{AppError, AppResult};
use crate::http::json::{Errors, Validate, null_as_false};
use crate::http::rate_limit::policies;
use crate::ledger::members;
use crate::ledger::sidecar::SidecarErrorCode;
use crate::native_sidecars::is_native_url;

/// Firefox starts, then XTB answers each step: above the sidecar's own waits.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(150);
const REMOTE_TIMEOUT: Duration = Duration::from_secs(30);
/// The sidecar keeps a sign-in 10 minutes.
const ATTEMPT_SECONDS: i64 = 600;

static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9]{4,8}$").expect("regex"));
/// The sidecar types the login as key presses, where a tab or a newline is not text.
static TYPEABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\P{Cc}*$").expect("regex"));

/// `remember` (false when absent) stores the login for the unattended sign-in.
#[derive(Deserialize)]
pub struct InitiateRequest {
    login: Option<String>,
    password: Option<String>,
    #[serde(default, deserialize_with = "null_as_false")]
    remember: bool,
}

impl Validate for InitiateRequest {
    fn validate(&self, e: &mut Errors) {
        for (field, value, max) in [
            ("login", self.login.as_deref(), 100),
            ("password", self.password.as_deref(), 200),
        ] {
            e.not_blank(field, value).size(field, value, 0, max);
            e.pattern_default(field, value, &TYPEABLE, r"\P{Cc}*");
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteRequest {
    process_id: Option<String>,
    code: Option<String>,
}

impl Validate for CompleteRequest {
    fn validate(&self, e: &mut Errors) {
        let (process_id, code) = (self.process_id.as_deref(), self.code.as_deref());
        e.not_blank("processId", process_id)
            .size("processId", process_id, 0, 100);
        e.not_blank("code", code);
        e.pattern_default("code", code, &CODE, "[0-9]{4,8}");
    }
}

/// The sign-in runs in the sidecar's own Firefox, which Picsou Desktop does not ship.
fn supported(state: &AppState) -> bool {
    let base = state.connectors.base_url(BANK.service_name());
    !state.config.desktop.eq_ignore_ascii_case("true") && !base.is_empty() && !is_native_url(base)
}

/// One Firefox profile per member, so the browser XTB trusts stays known.
fn profile_key(member_id: i64) -> String {
    format!("member-{member_id}")
}

fn logins(state: &AppState) -> Arc<PendingLogins> {
    state.connectors.jobs.local::<PendingLogins>("xtb-logins")
}

fn attempt_expired() -> SyncError {
    error(
        SidecarErrorCode::AuthAttemptExpired,
        "XTB sign-in attempt expired",
    )
}

fn require_generation(
    logins: &PendingLogins,
    member_id: i64,
    generation: u64,
) -> Result<(), SyncError> {
    if logins.generation(member_id) == generation {
        Ok(())
    } else {
        Err(attempt_expired())
    }
}

/// The scheduled sweep of abandoned sign-ins.
pub fn evict_expired_pending_logins(state: &AppState) -> usize {
    logins(state).evict_expired(state.clock.now())
}

/// Held while a removal runs, so no sign-in stores its session in between.
pub async fn write_lock_owned(state: &AppState) -> tokio::sync::OwnedMutexGuard<()> {
    logins(state).write_lock_owned().await
}

/// Voids the member's sign-ins in flight; the caller holds the write lock. Returns the browsers
/// they left open, for [`close_logins`].
pub fn forget_member(state: &AppState, member_id: i64) -> Vec<String> {
    let logins = logins(state);
    let open = logins.member_process_ids(member_id);
    logins.forget_member(member_id);
    open
}

/// Once the connection is removed: closes its browsers, then deletes the member's Firefox profile.
pub async fn close_logins(state: &AppState, member_id: i64, process_ids: Vec<String>) {
    for process_id in process_ids {
        cancel_remote(state, &process_id).await;
    }
    // Best effort: `reconcile_remote_profiles` retries it later.
    remote_post(
        state,
        "/remote/forget",
        &json!({ "profileKey": profile_key(member_id) }),
    )
    .await;
}

pub async fn clear_session(state: &AppState, member_id: i64) -> AppResult<()> {
    let open = {
        let _write = write_lock_owned(state).await;
        let open = forget_member(state, member_id);
        template().clear(state, member_id).await?;
        open
    };
    close_logins(state, member_id, open).await;
    Ok(())
}

/// A call whose failure changes nothing for the member: logged without the sidecar's text.
async fn remote_post(state: &AppState, path: &str, body: &Value) -> Option<Value> {
    if !supported(state) {
        return None;
    }
    let sent = http(state)
        .send(http::Method::POST, path, Some(body), REMOTE_TIMEOUT)
        .await;
    let problem = match sent {
        Ok(response) if response.is_success() => {
            return Some(response.json().unwrap_or_default());
        }
        Ok(response) => response.status.as_str().to_owned(),
        Err(CallError::Unauthorized(_)) => "key refused".to_owned(),
        Err(CallError::Timeout) => "timeout".to_owned(),
        Err(CallError::Unreachable | CallError::Transport(_)) => "unreachable".to_owned(),
    };
    tracing::warn!("XTB remote browser call failed ({problem})");
    None
}

async fn cancel_remote(state: &AppState, process_id: &str) {
    remote_post(state, &format!("/remote/cancel/{process_id}"), &json!({})).await;
}

/// Deletes the Firefox profiles of members without an XTB session, the ones a failed
/// [`close_logins`] left. The keep list comes from the database only: when that query fails
/// nothing is sent, because an empty list would delete every profile.
pub async fn reconcile_remote_profiles(state: &AppState) -> Option<u64> {
    if !supported(state) {
        return None;
    }
    let members: Vec<i64> =
        crate::db::query_scalar("SELECT member_id FROM sidecar_session WHERE bank = $1")
            .bind(BANK.as_str())
            .fetch_all(&state.db)
            .await
            .inspect_err(|e| tracing::warn!("XTB profile reconcile skipped: {e}"))
            .ok()?;
    let keep: Vec<String> = members.into_iter().map(profile_key).collect();
    let answer = remote_post(state, "/remote/reconcile", &json!({ "keep": keep })).await?;
    answer.get("deleted").and_then(Value::as_u64)
}

async fn post_initiate(
    state: &AppState,
    member_id: i64,
    (login, password): (&str, &str),
    trust: bool,
    unattended: bool,
) -> Result<SidecarInitiate, SyncError> {
    client(state)
        .post(
            "/remote/initiate",
            &json!({
                "profileKey": profile_key(member_id), "login": login, "password": password,
                "trust": trust, "unattended": unattended
            }),
            LOGIN_TIMEOUT,
            "Could not sign in to XTB",
            None,
        )
        .await
}

/// Types the login. The session is stored at once when XTB asks for no code.
pub async fn initiate(
    state: &AppState,
    member_id: i64,
    request: InitiateRequest,
) -> AppResult<AuthInitResponse> {
    if !supported(state) {
        return Err(AppError::NotFound(
            "XTB sign-in is not available: no sidecar is configured".to_owned(),
        ));
    }
    let remember = request.remember;
    let mut pending = Pending {
        login: request.login.unwrap_or_default().trim().to_owned(),
        password: request.password.unwrap_or_default(),
        site: None,
        expires_at: state.clock.now(),
        member_id,
        generation: logins(state).generation(member_id),
    };
    let typed = (pending.login.as_str(), pending.password.as_str());
    let answer = post_initiate(state, member_id, typed, remember, false).await?;
    if !remember {
        // An empty login is how `store` knows that nothing is to be kept.
        pending.login.clear();
        pending.password.clear();
    }
    if !answer.mfa_required {
        store(state, answer.session_state, &pending, None).await?;
        return Ok(AuthInitResponse {
            process_id: None,
            mfa_required: false,
            mfa_type: None,
        });
    }
    let process_id = answer
        .process_id
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| {
            error(
                SidecarErrorCode::UpstreamFormatChanged,
                "The XTB sidecar did not return a process identifier",
            )
        })?;
    let registered = {
        let logins = logins(state);
        let _write = logins.write_lock().await;
        let now = state.clock.now();
        logins.evict_expired(now);
        pending.expires_at = now + chrono::Duration::seconds(ATTEMPT_SECONDS);
        require_generation(&logins, member_id, pending.generation)
            .map(|()| logins.put(process_id.clone(), pending))
    };
    if let Err(disconnected) = registered {
        cancel_remote(state, &process_id).await;
        return Err(disconnected.into());
    }
    Ok(AuthInitResponse {
        process_id: Some(process_id),
        mfa_required: true,
        mfa_type: answer.mfa_type,
    })
}

/// Types the code. A refused one leaves the attempt open for another.
pub async fn complete(
    state: &AppState,
    member_id: i64,
    request: CompleteRequest,
) -> AppResult<SessionStatusResponse> {
    let process_id = request.process_id.unwrap_or_default();
    let pending = logins(state)
        .get(&process_id)
        .filter(|p| p.member_id == member_id && p.expires_at > state.clock.now())
        .ok_or_else(attempt_expired)?;
    let answer: SidecarSessionState = client(state)
        .post(
            "/remote/complete",
            &json!({ "processId": process_id, "code": request.code }),
            LOGIN_TIMEOUT,
            "Could not complete the XTB sign-in",
            None,
        )
        .await?;
    store(state, answer.session_state, &pending, Some(&process_id)).await
}

/// Stores the session with the login to remember, and queues the first import. A connection
/// removed since the sign-in started stays removed.
async fn store(
    state: &AppState,
    session_state: Option<String>,
    pending: &Pending,
    process_id: Option<&str>,
) -> AppResult<SessionStatusResponse> {
    let plain_state = non_blank(session_state, "The XTB sign-in did not return a session")?;
    let credentials = if pending.login.is_empty() {
        None
    } else {
        let plain = credentials_json(&pending.login, &pending.password);
        Some(state.crypto.encrypt(&plain)?)
    };
    let logins = logins(state);
    let _write = logins.write_lock().await;
    require_generation(&logins, pending.member_id, pending.generation)?;
    if let Some(process_id) = process_id {
        logins.remove(process_id);
    }
    let sign_in = template().sign_in(state, pending.member_id);
    let stored = template()
        .replace_and_queue(
            state,
            pending.member_id,
            sign_in,
            plain_state,
            false,
            |session| {
                session.encrypted_credentials = credentials;
                Ok(())
            },
        )
        .await?;
    Ok(super::sync::status_of(&stored))
}

fn credentials_json(login: &str, password: &str) -> String {
    json!({ "login": login, "password": password }).to_string()
}

/// None for a damaged value: it is never typed as if it were a login.
fn parse_credentials(plain: &str) -> Option<(String, String)> {
    let node: Value = serde_json::from_str(plain).ok()?;
    let text = |key: &str| {
        let value = node.get(key)?.as_str()?;
        (!value.trim().is_empty()).then(|| value.to_owned())
    };
    Some((text("login")?, text("password")?))
}

/// Signs in again, once, with the stored login; the new ticket replaces the expired one. Without a
/// stored login, or when XTB asks for a code, the run ends as SESSION_EXPIRED and waits for the
/// member. Any other failure keeps the session and the login for a later run.
pub async fn sign_in_again(state: &AppState, job: &SyncJob) -> JobResult<String> {
    let expired = || error(SidecarErrorCode::SessionExpired, "XTB session expired");
    let unavailable = |message: &str| error(SidecarErrorCode::UpstreamUnavailable, message);
    let stored = {
        let mut tx = state.db.begin().await?;
        let found = session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?;
        tx.commit().await?;
        found
            .filter(|s| s.active && s.is_running())
            .and_then(|s| s.encrypted_credentials)
    };
    if !supported(state) {
        return Err(expired().into());
    }
    let Some(encrypted) = stored else {
        return Err(expired().into());
    };
    let plain = state.crypto.decrypt(&encrypted).ok();
    let Some((login, password)) = plain.as_deref().and_then(parse_credentials) else {
        tracing::warn!(
            "XTB stored login is unreadable and was cleared (member={})",
            job.member_id
        );
        clear_stored_login(state, job).await?;
        return Err(expired().into());
    };
    let logins = logins(state);
    logins.evict_expired(state.clock.now());
    // One Firefox per member: this sign-in would close the one that waits for their code.
    if !logins.member_process_ids(job.member_id).is_empty() {
        return Err(unavailable("An XTB sign-in is in progress").into());
    }
    if !state
        .limits
        .try_consume(&policies::XTB_RELOGIN, &job.member_id.to_string())
    {
        tracing::warn!("XTB sign-in throttled (member={})", job.member_id);
        return Err(unavailable("Too many XTB sign-ins. Please try again later.").into());
    }
    let answer = post_initiate(state, job.member_id, (&login, &password), true, true).await?;
    let ticket = answer
        .session_state
        .filter(|s| !answer.mfa_required && !s.trim().is_empty())
        .ok_or_else(expired)?;
    template().save_renewal(state, job, &ticket).await?;
    tracing::info!(
        "XTB signed in again with the stored login (member={})",
        job.member_id
    );
    Ok(ticket)
}

async fn clear_stored_login(state: &AppState, job: &SyncJob) -> JobResult<()> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, job.member_id).await?;
    if let Some(mut current) =
        session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?
        && current.is_sync_in_flight()
    {
        current.encrypted_credentials = None;
        session::save(&mut tx, &current, state.clock.now()).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_login_round_trips_and_a_damaged_one_is_refused() {
        assert_eq!(
            parse_credentials(&credentials_json("a@example.com", "pa\"ss")),
            Some(("a@example.com".to_owned(), "pa\"ss".to_owned()))
        );
        for damaged in [
            "not json",
            r#"{"login":"a@example.com"}"#,
            r#"{"login":"a@example.com","password":" "}"#,
            r#"{"login":1,"password":"x"}"#,
        ] {
            assert_eq!(parse_credentials(damaged), None, "{damaged}");
        }
    }
}
