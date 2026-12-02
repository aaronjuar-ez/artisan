//! Port of Artisan's MQTT input device (`artisanlib/mqttport.py`) and
//! WebSocket device (`artisanlib/wsport.py`).
//!
//! - [`settings`]: configuration (Python attribute names are kept in the docs).
//! - [`topic`], [`jmespath`], [`pyjson`], [`readings`]: pure logic.
//! - [`mqtt::MqttPort`]: rumqttc-backed MQTT client.
//! - [`ws_protocol`]: pure WebSocket message handling (request/response, push messages).
//! - [`ws::WsPort`]: tungstenite-backed WebSocket client.

pub mod jmespath;
pub mod mqtt;
pub mod pyjson;
pub mod readings;
pub mod settings;
pub mod topic;
pub mod ws;
pub mod ws_protocol;

pub use mqtt::{MqttError, MqttPort};
pub use settings::{ChannelSettings, MqttSettings, ProtocolVersion, TempMode, TransportKind, CHANNELS};
pub use ws::{WsPort, WsSettings};
pub use ws_protocol::{ProtocolSettings, PushAction, PushMessage, RecorderState};
