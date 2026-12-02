//! Dev bridge: exposes the Studio router over a localhost WebSocket so the UI
//! can run in an ordinary browser (for automated UI testing) against the real
//! core. Bound to 127.0.0.1 and protected by a random token. Never started in
//! release builds of the desktop app.
//!
//! Protocol (JSON text frames):
//!   client -> {"id": n, "method": "...", "args": [...]}
//!   server -> {"id": n, "ok": true, "result": ...} | {"id": n, "ok": false, "error": {...}}
//!   server -> {"channel": "...", "items": [...]}          (push batches)

use std::net::SocketAddr;
use std::sync::Arc;

use futures::{SinkExt, StreamExt};
use mas_core::{PushSink, Studio};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::Message;

#[derive(Deserialize)]
struct Call {
    id: u64,
    method: String,
    #[serde(default)]
    args: Vec<Value>,
}

struct WsSink(mpsc::UnboundedSender<Message>);
impl PushSink for WsSink {
    fn push(&self, channel: &str, items: &[Value]) {
        let _ = self.0.send(Message::text(json!({ "channel": channel, "items": items }).to_string()));
    }
}

pub struct BridgeInfo {
    pub addr: SocketAddr,
    pub token: String,
}

impl BridgeInfo {
    pub fn url(&self) -> String {
        format!("ws://{}/?token={}", self.addr, self.token)
    }
}

/// Start listening; returns once bound. Connections are served in the background.
pub async fn start(studio: Arc<Studio>, port: u16, token: Option<String>) -> std::io::Result<BridgeInfo> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    let token = token.unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    let info = BridgeInfo { addr, token: token.clone() };
    let _ = std::fs::write(
        studio.ctx.paths.sub("dev-bridge.json"),
        json!({ "url": info.url() }).to_string(),
    );
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(serve(stream, studio.clone(), token.clone()));
                }
                Err(e) => tracing::warn!("bridge accept failed: {e}"),
            }
        }
    });
    Ok(info)
}

async fn serve(stream: TcpStream, studio: Arc<Studio>, token: String) {
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        let ok = req
            .uri()
            .query()
            .map(|q| q.split('&').any(|kv| kv == format!("token={token}")))
            .unwrap_or(false);
        if ok {
            Ok(resp)
        } else {
            let mut r = ErrorResponse::new(Some("bad token".into()));
            *r.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
            Err(r)
        }
    };
    let ws = match tokio_tungstenite::accept_hdr_async(stream, check).await {
        Ok(ws) => ws,
        Err(e) => {
            tracing::debug!("bridge handshake rejected: {e}");
            return;
        }
    };
    let (mut write, mut read) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Message>();
    let sink: Arc<dyn PushSink> = Arc::new(WsSink(tx.clone()));
    studio.ctx.events.add_sink(sink.clone());

    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if write.send(m).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = read.next().await {
        let Message::Text(text) = msg else { continue };
        let call: Call = match serde_json::from_str(&text) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("bridge: bad frame: {e}");
                continue;
            }
        };
        let studio = studio.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            let reply = match studio.router.call(&call.method, call.args).await {
                Ok(result) => json!({ "id": call.id, "ok": true, "result": result }),
                Err(err) => json!({ "id": call.id, "ok": false, "error": err }),
            };
            let _ = tx.send(Message::text(reply.to_string()));
        });
    }
    studio.ctx.events.remove_sink(&sink);
    writer.abort();
}
