//! chess-pluss online server.
//!
//! One process does everything: it serves the web build (the `dist/` folder that
//! `trunk build --release` makes) and runs online rooms over a WebSocket at `/ws`.
//! Rooms live in memory, so a restart ends the games in progress.
//!
//! Configuration (environment variables):
//! - `PORT`: port to listen on (default 3000; DigitalOcean App Platform sets this).
//! - `DIST_DIR`: folder with the web build (default `dist`).

mod rooms;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use rooms::{ConnId, Lobby, Outbox};
use session::net::{ClientMsg, ServerMsg};
use tokio::sync::mpsc;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};

/// Largest message a client may send (moves and joins are tiny).
const MAX_MESSAGE_BYTES: usize = 4 * 1024;

#[derive(Default)]
struct AppState {
    lobby: Mutex<Lobby>,
    conns: Mutex<HashMap<ConnId, mpsc::UnboundedSender<String>>>,
    next_conn: AtomicU64,
}

impl AppState {
    fn deliver(&self, out: Outbox) {
        let conns = self.conns.lock().unwrap();
        for (conn, msg) in out {
            if let Some(tx) = conns.get(&conn) {
                let _ = tx.send(msg.to_json());
            }
        }
    }

    fn handle(&self, conn: ConnId, msg: ClientMsg) -> Outbox {
        let mut lobby = self.lobby.lock().unwrap();
        let now = Instant::now();
        match msg {
            ClientMsg::Create { version, army, color, setup, time_control } => {
                lobby.create(conn, &version, &army, color, setup, time_control, now)
            }
            ClientMsg::Join { version, code, army, token } => lobby.join(conn, &version, &code, &army, token.as_deref(), now),
            ClientMsg::Move { ply, uci } => lobby.play(conn, ply, &uci, now),
            ClientMsg::Resign => lobby.resign(conn, now),
            ClientMsg::OfferDraw => lobby.offer_draw(conn, now),
            ClientMsg::DeclineDraw => lobby.decline_draw(conn, now),
            ClientMsg::Takeback => lobby.takeback(conn, now),
            ClientMsg::DeclineTakeback => lobby.decline_takeback(conn, now),
            ClientMsg::Chat { text } => lobby.chat(conn, &text, now),
            ClientMsg::Rematch => lobby.rematch(conn, now),
            ClientMsg::Leave => lobby.leave(conn, now),
            ClientMsg::Ping => vec![(conn, ServerMsg::Pong)],
        }
    }
}

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3000);
    let dist = std::env::var("DIST_DIR").unwrap_or_else(|_| "dist".into());
    if !std::path::Path::new(&dist).join("index.html").exists() {
        eprintln!("warning: {dist}/index.html not found; run `trunk build --release` first (only /ws will work)");
    }
    let state = Arc::new(AppState::default());

    // Forget rooms nobody has been connected to for a while.
    let sweeper = Arc::clone(&state);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            sweeper.lobby.lock().unwrap().sweep(Instant::now());
        }
    });

    // Flag games whose clock has run out.
    let ticker = Arc::clone(&state);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tick.tick().await;
            let out = ticker.lobby.lock().unwrap().tick(Instant::now());
            ticker.deliver(out);
        }
    });

    // Pre-compressed `.gz` files (made by the Dockerfile) are served when present;
    // anything else is gzipped on the fly. The wasm shrinks to about a third.
    let static_files = ServeDir::new(&dist)
        .precompressed_gzip()
        .fallback(ServeFile::new(format!("{dist}/index.html")).precompressed_gzip());
    let app = Router::new()
        .route("/ws", get(ws_handler))
        .route("/healthz", get(health))
        .fallback_service(static_files)
        .layer(CompressionLayer::new())
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr).await.expect("bind port");
    println!("chess-pluss server v{} on http://{addr} (web build: {dist})", session::net::PROTOCOL_VERSION);
    axum::serve(listener, app).with_graceful_shutdown(shutdown_signal()).await.expect("server");
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

async fn health(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    format!("ok, {} rooms", state.lobby.lock().unwrap().room_count())
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<Arc<AppState>>) -> impl IntoResponse {
    ws.max_message_size(MAX_MESSAGE_BYTES).on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(socket: WebSocket, state: Arc<AppState>) {
    let conn = state.next_conn.fetch_add(1, Ordering::Relaxed) + 1;
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    state.conns.lock().unwrap().insert(conn, tx);
    let (mut sink, mut stream) = socket.split();

    let writer = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(text) => {
                let out = match ClientMsg::from_json(text.as_str()) {
                    Ok(m) => state.handle(conn, m),
                    Err(_) => vec![(conn, ServerMsg::Error { message: "Unreadable message.".into() })],
                };
                state.deliver(out);
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    let out = state.lobby.lock().unwrap().disconnect(conn, Instant::now());
    state.conns.lock().unwrap().remove(&conn);
    state.deliver(out);
    writer.abort();
}
