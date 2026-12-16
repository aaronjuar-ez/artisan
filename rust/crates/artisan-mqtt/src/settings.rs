//! Configuration mirroring the attributes `mqttport.py` sets on its instance.

use std::time::Duration;

/// Number of MQTT input channels (`mqttport.CHANNELS`).
pub const CHANNELS: usize = 12;

/// Temperature scale of a channel or of the application (`''`, `'C'`, `'F'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempMode {
    /// No scale (`''`): the value is taken as is.
    Unset,
    /// Celsius (`'C'`).
    C,
    /// Fahrenheit (`'F'`).
    F,
}

impl TempMode {
    /// Parses the Python string form. Unknown strings give `None`.
    pub fn from_py_str(s: &str) -> Option<Self> {
        match s {
            "" => Some(TempMode::Unset),
            "C" => Some(TempMode::C),
            "F" => Some(TempMode::F),
            _ => None,
        }
    }
}

/// MQTT protocol version (`protocol_version`: 0 = 3.1, 1 = 3.1.1, 2 = 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolVersion {
    V31,
    V311,
    V5,
}

/// Transport (`transport`: 0 = TCP, 1 = WebSockets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    Tcp,
    WebSockets,
}

/// One input channel: optional topic, JMESPath selector and temperature scale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSettings {
    /// Individual topic; empty means "use the main topic" for this channel.
    pub topic: String,
    /// JMESPath selector; empty means the payload is a bare number.
    pub node: String,
    pub mode: TempMode,
}

impl Default for ChannelSettings {
    fn default() -> Self {
        ChannelSettings { topic: String::new(), node: String::new(), mode: TempMode::C }
    }
}

/// MQTT input device settings.
#[derive(Debug, Clone, PartialEq)]
pub struct MqttSettings {
    pub protocol_version: ProtocolVersion,
    pub transport: TransportKind,
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// Empty means a generated client id.
    pub client_id: String,
    /// Seconds. Stored for parity with Python; the sync rumqttc client does not expose a connect timeout.
    pub connect_timeout: f64,
    /// Seconds between keep-alive pings.
    pub keepalive: u16,
    /// Main subscription topic; empty disables it.
    pub topic: String,
    pub channels: [ChannelSettings; CHANNELS],
    /// Delay before reconnecting after the connection drops.
    pub reconnect_delay: Duration,
}

impl Default for MqttSettings {
    fn default() -> Self {
        MqttSettings {
            protocol_version: ProtocolVersion::V311,
            transport: TransportKind::Tcp,
            tls: false,
            host: "127.0.0.1".to_string(),
            port: 1883,
            user: String::new(),
            password: String::new(),
            client_id: String::new(),
            connect_timeout: 3.0,
            keepalive: 2,
            topic: "/#".to_string(),
            channels: std::array::from_fn(|_| ChannelSettings::default()),
            reconnect_delay: Duration::from_secs(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_mqttport_init() {
        let s = MqttSettings::default();
        assert_eq!(s.protocol_version, ProtocolVersion::V311);
        assert_eq!(s.transport, TransportKind::Tcp);
        assert!(!s.tls);
        assert_eq!(s.host, "127.0.0.1");
        assert_eq!(s.port, 1883);
        assert_eq!(s.connect_timeout, 3.0);
        assert_eq!(s.keepalive, 2);
        assert_eq!(s.topic, "/#");
        assert_eq!(s.channels.len(), CHANNELS);
        assert!(s.channels.iter().all(|c| c.topic.is_empty() && c.node.is_empty() && c.mode == TempMode::C));
    }

    #[test]
    fn temp_mode_parses_python_strings() {
        assert_eq!(TempMode::from_py_str(""), Some(TempMode::Unset));
        assert_eq!(TempMode::from_py_str("C"), Some(TempMode::C));
        assert_eq!(TempMode::from_py_str("F"), Some(TempMode::F));
        assert_eq!(TempMode::from_py_str("K"), None);
    }
}
