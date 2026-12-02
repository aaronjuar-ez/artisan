//! MQTT input device: a background reader that keeps the latest channel
//! readings, plus a publish helper. Built on rumqttc's sync client.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rumqttc::{Client, ConnectReturnCode, Connection, Event, MqttOptions, Packet, QoS, Transport};
use serde_json::Value;

use crate::pyjson;
use crate::readings::ChannelMapper;
use crate::settings::{MqttSettings, ProtocolVersion, TempMode, TransportKind, CHANNELS};

/// Errors from the MQTT facade.
#[derive(Debug, thiserror::Error)]
pub enum MqttError {
    /// The setting is valid in Artisan but not supported by this port.
    #[error("unsupported MQTT setting: {0}")]
    Unsupported(&'static str),
    /// `publish` was called while the client is not connected.
    #[error("MQTT client is not connected")]
    NotConnected,
    #[error("MQTT client error: {0}")]
    Client(#[from] rumqttc::ClientError),
}

#[derive(Debug)]
struct Shared {
    readings: Vec<Option<f64>>,
    connected: bool,
    app_mode: TempMode,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // A panic in the reader thread must not take the UI thread down with it.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// MQTT input device.
///
/// `start` opens the connection and spawns the reader thread. `read` returns
/// the latest value per channel (`None` where nothing has arrived, which
/// corresponds to Python's `-1.0`). `stop` disconnects and joins the thread.
pub struct MqttPort {
    settings: MqttSettings,
    shared: Arc<Mutex<Shared>>,
    client: Option<Client>,
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

impl MqttPort {
    pub fn new(settings: MqttSettings) -> Self {
        MqttPort {
            settings,
            shared: Arc::new(Mutex::new(Shared {
                readings: vec![None; CHANNELS],
                connected: false,
                app_mode: TempMode::C,
            })),
            client: None,
            thread: None,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn settings(&self) -> &MqttSettings {
        &self.settings
    }

    /// Sets the application's temperature scale (Python's `qmc.mode`), used to convert channel values.
    pub fn set_app_mode(&self, mode: TempMode) {
        lock(&self.shared).app_mode = mode;
    }

    /// Latest reading per channel. Clears nothing; values persist until replaced.
    pub fn read(&self) -> Vec<Option<f64>> {
        lock(&self.shared).readings.clone()
    }

    /// Whether the broker connection is currently up.
    pub fn is_connected(&self) -> bool {
        lock(&self.shared).connected
    }

    /// Resets all channel readings to "no value" (Python's `reset_readings`).
    pub fn reset_readings(&self) {
        lock(&self.shared).readings = vec![None; CHANNELS];
    }

    /// Starts the client. Clears readings and recompiles the selectors.
    pub fn start(&mut self) -> Result<(), MqttError> {
        if self.thread.is_some() {
            return Ok(());
        }
        match self.settings.protocol_version {
            ProtocolVersion::V311 => {}
            ProtocolVersion::V31 => return Err(MqttError::Unsupported("MQTT v3.1 (rumqttc speaks v3.1.1 and v5 only)")),
            ProtocolVersion::V5 => return Err(MqttError::Unsupported("MQTT v5 (not ported; v3.1.1 only)")),
        }
        if self.settings.transport == TransportKind::WebSockets {
            return Err(MqttError::Unsupported("WebSockets transport"));
        }

        self.reset_readings();
        self.stop = Arc::new(AtomicBool::new(false));
        let mapper = Arc::new(ChannelMapper::new(&self.settings));

        let client_id = if self.settings.client_id.is_empty() {
            generated_client_id()
        } else {
            self.settings.client_id.clone()
        };
        let mut options = MqttOptions::new(client_id, self.settings.host.clone(), self.settings.port);
        options.set_keep_alive(Duration::from_secs(u64::from(self.settings.keepalive)));
        options.set_clean_session(true);
        if !self.settings.user.is_empty() {
            options.set_credentials(self.settings.user.clone(), self.settings.password.clone());
        }
        if self.settings.tls {
            options.set_transport(Transport::tls_with_default_config());
        }

        let (client, connection) = Client::new(options, 10);
        let subscriptions = subscription_topics(&self.settings);

        let thread_client = client.clone();
        let shared = Arc::clone(&self.shared);
        let stop = Arc::clone(&self.stop);
        let delay = self.settings.reconnect_delay;
        self.thread = Some(thread::spawn(move || {
            run_reader(connection, thread_client, subscriptions, mapper, shared, stop, delay);
        }));
        self.client = Some(client);
        Ok(())
    }

    /// Disconnects and joins the reader thread.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(client) = self.client.take() {
            let _ = client.disconnect();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        lock(&self.shared).connected = false;
    }

    /// Publishes `data` as JSON (Python's `json.dumps`, QoS 0, not retained).
    ///
    /// Python starts the client implicitly and silently drops the message when
    /// not connected. Here the caller must call `start` first, and a
    /// disconnected client returns `NotConnected`.
    pub fn publish(&self, topic: &str, data: &Value) -> Result<(), MqttError> {
        if !self.is_connected() {
            return Err(MqttError::NotConnected);
        }
        let client = self.client.as_ref().ok_or(MqttError::NotConnected)?;
        let payload = pyjson::dumps(data, false);
        client.publish(topic, QoS::AtMostOnce, false, payload.into_bytes())?;
        Ok(())
    }
}

impl Drop for MqttPort {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Topics to subscribe to, in Python's order: main topic, then non-empty channel topics.
pub fn subscription_topics(settings: &MqttSettings) -> Vec<String> {
    let mut topics = Vec::new();
    let main = settings.topic.trim();
    if !main.is_empty() {
        topics.push(main.to_string());
    }
    for channel in &settings.channels {
        let t = channel.topic.trim();
        if !t.is_empty() {
            topics.push(t.to_string());
        }
    }
    topics
}

fn generated_client_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("artisan-{}-{:x}", std::process::id(), nanos)
}

fn sleep_interruptible(total: Duration, stop: &AtomicBool) {
    let deadline = Instant::now() + total;
    while !stop.load(Ordering::SeqCst) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(20)));
    }
}

fn run_reader(
    mut connection: Connection,
    client: Client,
    subscriptions: Vec<String>,
    mapper: Arc<ChannelMapper>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    reconnect_delay: Duration,
) {
    for event in connection.iter() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match event {
            Ok(Event::Incoming(Packet::ConnAck(ack))) => {
                if ack.code == ConnectReturnCode::Success {
                    // Clean sessions drop subscriptions, so subscribe on every connect.
                    for topic in &subscriptions {
                        let _ = client.subscribe(topic.clone(), QoS::AtMostOnce);
                    }
                    lock(&shared).connected = true;
                } else {
                    lock(&shared).connected = false;
                }
            }
            Ok(Event::Incoming(Packet::Publish(publish))) => {
                // Non-JSON payloads are ignored, as in Python.
                if let Ok(payload) = serde_json::from_slice::<Value>(&publish.payload) {
                    let topic = publish.topic.clone();
                    let mut guard = lock(&shared);
                    let app_mode = guard.app_mode;
                    mapper.apply(&mut guard.readings, &payload, &topic, app_mode);
                }
            }
            Ok(_) => {}
            Err(_) => {
                lock(&shared).connected = false;
                sleep_interruptible(reconnect_delay, &stop);
            }
        }
    }
    lock(&shared).connected = false;
}
