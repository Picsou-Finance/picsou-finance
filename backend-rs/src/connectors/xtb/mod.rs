//! XTB: the member gives Picsou their login and the code XTB sends, then a queued import reads the
//! PEA and the trading accounts with their share positions. Read-only.

mod login;
mod sync;

use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use self::login::{CompleteRequest, InitiateRequest};
pub use self::login::{
    close_logins, evict_expired_pending_logins, forget_member, reconcile_remote_profiles,
    write_lock_owned,
};
pub use self::sync::{recover_interrupted_syncs, resync_reporting};

use super::sidecar::AuthInitResponse;
use super::sidecar::web::{SessionStatusResponse, consume};
use crate::AppState;
use crate::auth::Auth;
use crate::error::AppResult;
use crate::http::client_ip::ClientIp;
use crate::http::json::Json;
use crate::http::rate_limit::policies;
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/xtb/auth/initiate", initiate)
        .post("/api/xtb/auth/complete", complete)
        .post("/api/xtb/sync", sync_now)
        .get("/api/xtb/status", status)
        .delete("/api/xtb/session", clear);
}

const AUTH_RATE_LIMITED: &str =
    "Too many XTB authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str =
    "Too many XTB synchronization requests. Please wait before retrying.";

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::XTB_AUTH, &ip, AUTH_RATE_LIMITED)?;
    Ok(AxumJson(
        login::initiate(&state, auth.member_id, req).await?,
    ))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    consume(&state, &policies::XTB_COMPLETE, &ip, AUTH_RATE_LIMITED)?;
    Ok(AxumJson(
        login::complete(&state, auth.member_id, req).await?,
    ))
}

async fn sync_now(State(state): State<AppState>, auth: Auth, ip: ClientIp) -> AppResult<Response> {
    consume(&state, &policies::SYNC, &ip, SYNC_RATE_LIMITED)?;
    let status = sync::queue_sync(&state, auth.member_id).await?;
    Ok((StatusCode::ACCEPTED, AxumJson(status)).into_response())
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    Ok(AxumJson(sync::get_status(&state, auth.member_id).await?))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    login::clear_session(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
