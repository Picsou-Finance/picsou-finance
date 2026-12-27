//! La Première Brique builds an export after answering the request, then pushes its link over
//! ActionCable, Rails' WebSocket protocol, once and only to those already listening.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use http::{HeaderValue, StatusCode, header};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use url::Url;

use super::{expired, format_changed, unavailable};
use crate::native_sidecars::NativeSidecarError;

const PROTOCOL: &str = "actioncable-v1-json";
const CHANNEL: &str = "ExportChannel";
/// The messages are a few hundred bytes.
const MAX_MESSAGE_BYTES: usize = 256 * 1024;

/// What LPB answers to an export request.
#[derive(Debug, PartialEq, Eq)]
pub enum Export {
    /// The file's address, still to be checked.
    Ready(String),
    /// There is nothing to export yet.
    Empty,
}

/// A frame, as far as an export goes.
#[derive(Debug, PartialEq, Eq)]
enum Frame {
    Confirmed,
    Rejected,
    /// The server ends the connection; true when it did not recognise the member.
    Closing(bool),
    Export(Export),
    ExportFailed,
    Other,
}

impl Frame {
    fn read(text: &str) -> Self {
        let Ok(frame) = serde_json::from_str::<Value>(text) else {
            return Self::Other;
        };
        let kind = frame["type"].as_str();
        if kind == Some("disconnect") {
            return Self::Closing(frame["reason"].as_str() == Some("unauthorized"));
        }
        let on_exports = frame["identifier"]
            .as_str()
            .and_then(|id| serde_json::from_str::<Value>(id).ok())
            .is_some_and(|id| id["channel"].as_str() == Some(CHANNEL));
        if !on_exports {
            return Self::Other;
        }
        match kind {
            Some("confirm_subscription") => return Self::Confirmed,
            Some("reject_subscription") => return Self::Rejected,
            _ => {}
        }
        let message = &frame["message"];
        if let Some(url) = message["export_url"].as_str() {
            return Self::Export(Export::Ready(url.to_owned()));
        }
        match message["status"].as_str() {
            Some("empty") => Self::Export(Export::Empty),
            Some(_) => Self::ExportFailed,
            None => Self::Other,
        }
    }
}

/// A connection listening for the member's exports.
pub struct Listener {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

pub struct Handshake<'a> {
    pub url: &'a Url,
    pub origin: &'a str,
    pub user_agent: &'a str,
    pub cookies: Option<HeaderValue>,
}

impl Listener {
    /// Connects and subscribes; returns once LPB confirmed, so nothing it pushes next is missed.
    pub async fn subscribe(
        handshake: Handshake<'_>,
        profile_id: &str,
        timeout: Duration,
    ) -> Result<Self, NativeSidecarError> {
        tokio::time::timeout(timeout, Self::connect(handshake, profile_id))
            .await
            .map_err(|_| {
                tracing::warn!("La Première Brique export channel not confirmed in time");
                unavailable()
            })?
    }

    async fn connect(
        handshake: Handshake<'_>,
        profile_id: &str,
    ) -> Result<Self, NativeSidecarError> {
        let mut request = handshake
            .url
            .as_str()
            .into_client_request()
            .map_err(|_| unavailable())?;
        let headers = request.headers_mut();
        headers.insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            HeaderValue::from_static(PROTOCOL),
        );
        for (name, value) in [
            (header::ORIGIN, handshake.origin),
            (header::USER_AGENT, handshake.user_agent),
        ] {
            headers.insert(
                name,
                HeaderValue::from_str(value).map_err(|_| unavailable())?,
            );
        }
        if let Some(cookies) = handshake.cookies {
            headers.insert(header::COOKIE, cookies);
        }
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let (socket, _) =
            tokio_tungstenite::connect_async_with_config(request, Some(config), false)
                .await
                .map_err(|_| {
                    tracing::warn!("La Première Brique export channel refused the connection");
                    unavailable()
                })?;
        let mut listener = Self { socket };
        let subscribe = json!({ "command": "subscribe", "identifier": identifier(profile_id) });
        listener
            .socket
            .send(Message::Text(Utf8Bytes::from(subscribe.to_string())))
            .await
            .map_err(|_| unavailable())?;
        loop {
            match listener.next().await? {
                Frame::Confirmed => return Ok(listener),
                Frame::Rejected => {
                    tracing::warn!("La Première Brique refused the export subscription");
                    return Err(format_changed());
                }
                Frame::Closing(true) => return Err(expired()),
                Frame::Closing(false) => return Err(unavailable()),
                _ => {}
            }
        }
    }

    /// The answer to the export asked for since the subscription.
    pub async fn export(mut self, timeout: Duration) -> Result<Export, NativeSidecarError> {
        let answer = async {
            loop {
                match self.next().await? {
                    Frame::Export(export) => return Ok(export),
                    Frame::ExportFailed => {
                        tracing::warn!("La Première Brique could not build the export");
                        return Err(unavailable());
                    }
                    Frame::Closing(true) => return Err(expired()),
                    Frame::Closing(false) => return Err(unavailable()),
                    _ => {}
                }
            }
        };
        tokio::time::timeout(timeout, answer).await.map_err(|_| {
            tracing::warn!("La Première Brique export never arrived");
            NativeSidecarError::new(StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE")
        })?
    }

    async fn next(&mut self) -> Result<Frame, NativeSidecarError> {
        loop {
            match self.socket.next().await {
                Some(Ok(Message::Text(text))) => return Ok(Frame::read(&text)),
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(unavailable()),
                Some(Ok(_)) => {}
            }
        }
    }
}

/// The subscription the page's script asks for. jQuery's `data()` hands it a numeric id as a
/// number.
fn identifier(profile_id: &str) -> String {
    let id = match profile_id.parse::<u64>() {
        Ok(number) if number.to_string() == profile_id => json!(number),
        _ => json!(profile_id),
    };
    json!({ "channel": CHANNEL, "profile_id": id }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(value: Value) -> Frame {
        Frame::read(&value.to_string())
    }

    #[test]
    fn the_subscription_names_the_member_as_the_page_does() {
        assert_eq!(
            identifier("42"),
            r#"{"channel":"ExportChannel","profile_id":42}"#
        );
        assert_eq!(
            identifier("007"),
            r#"{"channel":"ExportChannel","profile_id":"007"}"#
        );
    }

    #[test]
    fn frames_are_told_apart() {
        let id = identifier("42");
        assert_eq!(
            frame(json!({ "type": "confirm_subscription", "identifier": id })),
            Frame::Confirmed
        );
        assert_eq!(
            frame(json!({ "type": "reject_subscription", "identifier": id })),
            Frame::Rejected
        );
        assert_eq!(frame(json!({ "type": "ping", "message": 1 })), Frame::Other);
        assert_eq!(
            frame(json!({ "type": "disconnect", "reason": "unauthorized" })),
            Frame::Closing(true)
        );
        assert_eq!(
            frame(
                json!({ "identifier": id, "message": { "status": "success", "export_url": "u" } })
            ),
            Frame::Export(Export::Ready("u".to_owned()))
        );
        assert_eq!(
            frame(json!({ "identifier": id, "message": { "status": "empty" } })),
            Frame::Export(Export::Empty)
        );
        assert_eq!(
            frame(json!({ "identifier": id, "message": { "status": "error" } })),
            Frame::ExportFailed
        );
        // Another channel's message is not an export's, whatever it holds.
        let other = json!({ "channel": "NotificationsChannel" }).to_string();
        assert_eq!(
            frame(json!({ "identifier": other, "message": { "status": "empty" } })),
            Frame::Other
        );
    }
}
