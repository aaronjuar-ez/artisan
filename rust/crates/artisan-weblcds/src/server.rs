//! The WebLCD HTTP and WebSocket server.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::extract::State;
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

use crate::message::LcdValues;
use crate::page::render_page;

const BROADCAST_CAPACITY: usize = 256;
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// Appearance and routing of the served page. Mirrors the constructor
/// arguments of the Python `WebLCDs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LcdStyle {
    /// Path of the page, without the leading slash (`artisan`).
    pub index_path: String,
    /// Path of the WebSocket endpoint, without the leading slash (`websocket`).
    pub websocket_path: String,
    /// Shown in place of a value before any reading arrives. This is an HTML
    /// fragment inserted unescaped, as in the Python original (`&nbsp;--`).
    pub none_symbol: String,
    pub time_color: String,
    pub time_background: String,
    pub bt_color: String,
    pub bt_background: String,
    pub et_color: String,
    pub et_background: String,
    pub show_et: bool,
    pub show_bt: bool,
}

impl Default for LcdStyle {
    fn default() -> Self {
        Self {
            index_path: "artisan".into(),
            websocket_path: "websocket".into(),
            none_symbol: "&nbsp;--".into(),
            // Follows the page theme (light/dark) unless the caller sets a colour.
            time_color: "var(--text)".into(),
            time_background: "transparent".into(),
            bt_color: "#1F4FD6".into(),
            bt_background: "transparent".into(),
            et_color: "#D9361E".into(),
            et_background: "transparent".into(),
            show_et: true,
            show_bt: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WebLcdError {
    #[error("invalid value for `{field}`: {value:?}")]
    InvalidStyle { field: &'static str, value: String },
    #[error("WebLCDs server is already running")]
    AlreadyRunning,
    #[error("could not bind WebLCDs server: {0}")]
    Bind(#[from] std::io::Error),
}

/// Serves the WebLCD page and broadcasts [`LcdValues`] to connected clients.
///
/// Must be started inside a Tokio runtime. [`push`](Self::push) is synchronous
/// and can be called from any thread.
pub struct WebLcdServer {
    index_path: String,
    websocket_path: String,
    page: Arc<String>,
    last_message: Arc<Mutex<Option<String>>>,
    messages: broadcast::Sender<String>,
    running: Option<Running>,
}

struct Running {
    local_addr: SocketAddr,
    shutdown: watch::Sender<bool>,
    task: JoinHandle<()>,
}

#[derive(Clone)]
struct AppState {
    page: Arc<String>,
    last_message: Arc<Mutex<Option<String>>>,
    messages: broadcast::Sender<String>,
    shutdown: watch::Receiver<bool>,
}

impl WebLcdServer {
    /// Validates `style` and prepares a server that is not yet listening.
    pub fn new(style: LcdStyle) -> Result<Self, WebLcdError> {
        check_path("index_path", &style.index_path)?;
        check_path("websocket_path", &style.websocket_path)?;
        for (field, value) in [
            ("time_color", &style.time_color),
            ("time_background", &style.time_background),
            ("bt_color", &style.bt_color),
            ("bt_background", &style.bt_background),
            ("et_color", &style.et_color),
            ("et_background", &style.et_background),
        ] {
            check_css_value(field, value)?;
        }
        let (messages, _) = broadcast::channel(BROADCAST_CAPACITY);
        Ok(Self {
            index_path: style.index_path.clone(),
            websocket_path: style.websocket_path.clone(),
            page: Arc::new(render_page(&style)),
            last_message: Arc::new(Mutex::new(None)),
            messages,
            running: None,
        })
    }

    /// Listens on all interfaces at `port` (port 0 picks a free port).
    /// Returns the bound address.
    pub async fn start(&mut self, port: u16) -> Result<SocketAddr, WebLcdError> {
        self.start_on(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))).await
    }

    /// Listens on `addr`. Returns the bound address.
    pub async fn start_on(&mut self, addr: SocketAddr) -> Result<SocketAddr, WebLcdError> {
        if self.running.is_some() {
            return Err(WebLcdError::AlreadyRunning);
        }
        let listener = TcpListener::bind(addr).await?;
        let local_addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let state = AppState {
            page: Arc::clone(&self.page),
            last_message: Arc::clone(&self.last_message),
            messages: self.messages.clone(),
            shutdown: shutdown_rx.clone(),
        };
        let router = Router::new()
            .route(&format!("/{}", self.index_path), get(index_route))
            .route(&format!("/{}", self.websocket_path), get(websocket_route))
            .with_state(state);

        let mut graceful = shutdown_rx;
        let task = tokio::spawn(async move {
            let serve = axum::serve(listener, router).with_graceful_shutdown(async move {
                let _ = graceful.changed().await;
            });
            let _ = serve.await;
        });

        self.running = Some(Running { local_addr, shutdown: shutdown_tx, task });
        Ok(local_addr)
    }

    /// Address the server is listening on, while running.
    #[must_use]
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.running.as_ref().map(|r| r.local_addr)
    }

    /// Stops the server. Connected clients receive a close frame (1001,
    /// "Server shutdown"). Does nothing if the server is not running.
    pub async fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        let _ = running.shutdown.send(true);
        let abort = running.task.abort_handle();
        if tokio::time::timeout(SHUTDOWN_GRACE, running.task).await.is_err() {
            abort.abort();
        }
    }

    /// Records `values` as the latest state and sends it to every connected
    /// client. The latest state is replayed to clients that connect later.
    pub fn push(&self, values: &LcdValues) {
        let message = values.to_json();
        *lock(&self.last_message) = Some(message.clone());
        // An error only means that no client is connected right now.
        let _ = self.messages.send(message);
    }
}

fn check_path(field: &'static str, value: &str) -> Result<(), WebLcdError> {
    let valid = !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if valid {
        Ok(())
    } else {
        Err(WebLcdError::InvalidStyle { field, value: value.to_owned() })
    }
}

/// Colours are interpolated into a `style` attribute, so only characters that
/// cannot end the attribute or start a new declaration are allowed.
fn check_css_value(field: &'static str, value: &str) -> Result<(), WebLcdError> {
    let valid = !value.is_empty()
        && value.len() <= 40
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'#' | b'(' | b')' | b',' | b'.' | b'%' | b'-' | b' '));
    if valid {
        Ok(())
    } else {
        Err(WebLcdError::InvalidStyle { field, value: value.to_owned() })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn index_route(State(state): State<AppState>) -> impl IntoResponse {
    Html(state.page.as_str().to_owned())
}

async fn websocket_route(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    // Subscribe before the upgrade completes so no update can slip between
    // the handshake and the client's first message.
    let client = Client {
        messages: state.messages.subscribe(),
        last_message: state.last_message,
        shutdown: state.shutdown,
    };
    ws.on_upgrade(move |socket| run_client(socket, client))
}

struct Client {
    messages: broadcast::Receiver<String>,
    last_message: Arc<Mutex<Option<String>>>,
    shutdown: watch::Receiver<bool>,
}

async fn run_client(mut socket: WebSocket, mut client: Client) {
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                // An empty text frame asks for the latest state, as the page does on open.
                Some(Ok(Message::Text(text))) if text.is_empty() => {
                    if !send_last(&mut socket, &client.last_message).await {
                        break;
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            outgoing = client.messages.recv() => match outgoing {
                Ok(text) => {
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                // The client fell behind; resend the latest state so it converges.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if !send_last(&mut socket, &client.last_message).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = client.shutdown.changed() => {
                let _ = socket
                    .send(Message::Close(Some(CloseFrame {
                        code: close_code::AWAY,
                        reason: "Server shutdown".into(),
                    })))
                    .await;
                break;
            }
        }
    }
}

async fn send_last(socket: &mut WebSocket, last_message: &Mutex<Option<String>>) -> bool {
    let last = lock(last_message).clone();
    match last {
        Some(text) => socket.send(Message::Text(text.into())).await.is_ok(),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_with_slash_or_space() {
        let style = LcdStyle { index_path: "a/b".into(), ..LcdStyle::default() };
        assert!(matches!(WebLcdServer::new(style), Err(WebLcdError::InvalidStyle { field: "index_path", .. })));
        let style = LcdStyle { websocket_path: "ws socket".into(), ..LcdStyle::default() };
        assert!(matches!(WebLcdServer::new(style), Err(WebLcdError::InvalidStyle { field: "websocket_path", .. })));
    }

    #[test]
    fn rejects_css_injection_in_colour() {
        let style = LcdStyle { bt_color: "red;}</style><script>".into(), ..LcdStyle::default() };
        assert!(matches!(WebLcdServer::new(style), Err(WebLcdError::InvalidStyle { field: "bt_color", .. })));
    }

    #[test]
    fn accepts_default_style() {
        assert!(WebLcdServer::new(LcdStyle::default()).is_ok());
    }
}
