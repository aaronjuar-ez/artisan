//! WebSocket device (`wsport.py`) on tungstenite's sync API.
//!
//! A background thread owns the socket. It reconnects when the link drops,
//! flushes queued requests, and forwards replies and push messages through
//! [`crate::ws_protocol`].

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

use crate::sleep_interruptible;
use crate::ws_protocol::{consume_text, encode_request, PendingRequests, ProtocolSettings, PushMessage};

/// Read timeout used to poll the outbox while the socket is idle.
const POLL: Duration = Duration::from_millis(20);

/// Transport settings (`wsport.py` attributes).
#[derive(Debug, Clone, PartialEq)]
pub struct WsSettings {
    pub host: String,
    pub port: u16,
    pub path: String,
    /// Sent as `roasterID` in each request.
    pub machine_id: i64,
    /// Stored for parity. The tungstenite build used here has no permessage-deflate, so it is not applied.
    pub compression: bool,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub reconnect_interval: Duration,
    /// `None` disables keep-alive pings.
    pub ping_interval: Option<Duration>,
    pub ping_timeout: Option<Duration>,
    pub user_agent: String,
    pub origin: Option<String>,
    pub protocol: ProtocolSettings,
}

impl Default for WsSettings {
    fn default() -> Self {
        WsSettings {
            host: "127.0.0.1".to_string(),
            port: 80,
            path: "WebSocket".to_string(),
            machine_id: 0,
            compression: true,
            connect_timeout: Duration::from_secs(4),
            request_timeout: Duration::from_millis(500),
            reconnect_interval: Duration::from_millis(200),
            ping_interval: Some(Duration::from_secs(20)),
            ping_timeout: Some(Duration::from_secs(20)),
            user_agent: "Artisan websockets".to_string(),
            origin: None,
            protocol: ProtocolSettings::default(),
        }
    }
}

impl WsSettings {
    /// `ws://host[:port]/path`, omitting the port when it is 80 as Python does.
    pub fn url(&self) -> String {
        let hostport = if self.port == 80 {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };
        format!("ws://{}/{}", hostport, self.path)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// WebSocket device.
pub struct WsPort {
    settings: WsSettings,
    pending: Arc<Mutex<PendingRequests>>,
    connected: Arc<AtomicBool>,
    next_id: AtomicU64,
    outbox: Option<Sender<String>>,
    push_tx: Sender<PushMessage>,
    push_rx: Receiver<PushMessage>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WsPort {
    pub fn new(settings: WsSettings) -> Self {
        let (push_tx, push_rx) = channel();
        WsPort {
            settings,
            pending: Arc::new(Mutex::new(PendingRequests::new())),
            connected: Arc::new(AtomicBool::new(false)),
            next_id: AtomicU64::new(0),
            outbox: None,
            push_tx,
            push_rx,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    pub fn settings(&self) -> &WsSettings {
        &self.settings
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    /// Starts the background connection thread. Idempotent.
    pub fn start(&mut self) {
        if self.thread.is_some() {
            return;
        }
        let (outbox_tx, outbox_rx) = channel();
        self.outbox = Some(outbox_tx);
        self.stop = Arc::new(AtomicBool::new(false));

        let settings = self.settings.clone();
        let pending = Arc::clone(&self.pending);
        let connected = Arc::clone(&self.connected);
        let stop = Arc::clone(&self.stop);
        let push_tx = self.push_tx.clone();
        self.thread = Some(thread::spawn(move || {
            run(settings, outbox_rx, push_tx, pending, connected, stop);
        }));
    }

    /// Stops the connection thread and waits for it to finish.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.outbox = None;
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.connected.store(false, Ordering::SeqCst);
    }

    /// Sends a request. Sets `id` and, if configured, `roasterID`, then serialises it
    /// compactly with ASCII escapes.
    ///
    /// With `block`, waits up to `request_timeout` for the reply with the same id
    /// and returns it. Otherwise returns `None` once queued. `None` is also returned
    /// when the port is not started, when a blocking request is made while
    /// disconnected, or on timeout.
    pub fn send(&self, mut request: Value, block: bool) -> Option<Value> {
        let outbox = self.outbox.as_ref()?;
        if block && !self.is_connected() {
            return None;
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) % 99_999 + 1;
        let obj = request.as_object_mut()?;
        obj.insert(self.settings.protocol.id_node.clone(), json!(id));
        if !self.settings.protocol.machine_node.is_empty() {
            obj.insert(self.settings.protocol.machine_node.clone(), json!(self.settings.machine_id));
        }
        let encoded = encode_request(&request);
        if !block {
            outbox.send(encoded).ok()?;
            return None;
        }
        let rx = lock(&self.pending).register(id);
        if outbox.send(encoded).is_err() {
            lock(&self.pending).remove(id);
            return None;
        }
        let _ = rx.recv_timeout(self.settings.request_timeout);
        lock(&self.pending).get_response(id)
    }

    /// Push messages received since the last call.
    pub fn drain_push_messages(&self) -> Vec<PushMessage> {
        self.push_rx.try_iter().collect()
    }
}

impl Drop for WsPort {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    settings: WsSettings,
    outbox: Receiver<String>,
    push_tx: Sender<PushMessage>,
    pending: Arc<Mutex<PendingRequests>>,
    connected: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::SeqCst) {
        // Errors are dropped: the loop reconnects, as the Python connect loop does.
        let _ = serve_once(&settings, &outbox, &push_tx, &pending, &connected, &stop);
        connected.store(false, Ordering::SeqCst);
        if stop.load(Ordering::SeqCst) {
            break;
        }
        sleep_interruptible(settings.reconnect_interval, &stop);
    }
    connected.store(false, Ordering::SeqCst);
}

fn serve_once(
    settings: &WsSettings,
    outbox: &Receiver<String>,
    push_tx: &Sender<PushMessage>,
    pending: &Mutex<PendingRequests>,
    connected: &AtomicBool,
    stop: &AtomicBool,
) -> Result<(), String> {
    let addr = (settings.host.as_str(), settings.port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| "no address".to_string())?;
    let stream = TcpStream::connect_timeout(&addr, settings.connect_timeout).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(settings.connect_timeout)).map_err(|e| e.to_string())?;
    stream.set_nodelay(true).map_err(|e| e.to_string())?;

    let mut request = settings.url().into_client_request().map_err(|e| e.to_string())?;
    if let Ok(v) = HeaderValue::from_str(&settings.user_agent) {
        request.headers_mut().insert("User-Agent", v);
    }
    if let Some(origin) = settings.origin.as_deref() {
        if let Ok(v) = HeaderValue::from_str(origin) {
            request.headers_mut().insert("Origin", v);
        }
    }
    let (mut ws, _response): (WebSocket<TcpStream>, _) =
        tungstenite::client(request, stream).map_err(|e| e.to_string())?;
    ws.get_mut().set_read_timeout(Some(POLL)).map_err(|e| e.to_string())?;
    connected.store(true, Ordering::SeqCst);

    let mut last_rx = Instant::now();
    let mut last_ping = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            let _ = ws.close(None);
            return Ok(());
        }
        while let Ok(out) = outbox.try_recv() {
            ws.send(Message::Text(out.into())).map_err(|e| e.to_string())?;
        }
        if let Some(interval) = settings.ping_interval {
            if last_ping.elapsed() >= interval {
                ws.send(Message::Ping(Default::default())).map_err(|e| e.to_string())?;
                last_ping = Instant::now();
            }
            if let Some(timeout) = settings.ping_timeout {
                if last_rx.elapsed() > interval + timeout {
                    return Err("ping timeout".to_string());
                }
            }
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                last_rx = Instant::now();
                handle_text(settings, pending, push_tx, text.as_str());
            }
            Ok(Message::Binary(bytes)) => {
                last_rx = Instant::now();
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    handle_text(settings, pending, push_tx, text);
                }
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => last_rx = Instant::now(),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn handle_text(settings: &WsSettings, pending: &Mutex<PendingRequests>, push_tx: &Sender<PushMessage>, text: &str) {
    let (pushes, _bad) = consume_text(&settings.protocol, &mut lock(pending), text);
    for msg in pushes {
        let _ = push_tx.send(msg);
    }
}
