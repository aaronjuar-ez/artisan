//! End-to-end tests of `MqttPort` against an in-process rumqttd broker on 127.0.0.1.

use std::collections::HashMap;
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use artisan_mqtt::settings::{ChannelSettings, ProtocolVersion, TempMode};
use artisan_mqtt::{MqttError, MqttPort, MqttSettings};
use rumqttc::{Client, Event, MqttOptions, Packet, QoS};
use rumqttd::{Broker, Config, ConnectionSettings, RouterConfig, ServerSettings};
use serde_json::json;

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Starts a broker on a free port and returns the port. The broker thread lives for the test process.
fn start_broker() -> u16 {
    let port = free_port();
    let mut v4 = HashMap::new();
    v4.insert(
        "v4".to_string(),
        ServerSettings {
            name: "v4".to_string(),
            listen: format!("127.0.0.1:{port}").parse().unwrap(),
            tls: None,
            next_connection_delay_ms: 1,
            connections: ConnectionSettings {
                connection_timeout_ms: 5000,
                max_payload_size: 1024 * 1024,
                max_inflight_count: 100,
                auth: None,
                external_auth: None,
                dynamic_filters: false,
            },
        },
    );
    let config = Config {
        id: 0,
        router: RouterConfig {
            max_connections: 100,
            max_outgoing_packet_count: 200,
            max_segment_size: 1024 * 1024,
            max_segment_count: 10,
            custom_segment: None,
            initialized_filters: None,
            shared_subscriptions_strategy: Default::default(),
        },
        v4: Some(v4),
        v5: None,
        ws: None,
        cluster: None,
        console: None,
        bridge: None,
        prometheus: None,
        metrics: None,
    };
    let mut broker = Broker::new(config);
    thread::spawn(move || {
        let _ = broker.start();
    });
    // Wait until the listener accepts connections.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return port;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("broker did not start on port {port}");
}

fn settings(port: u16) -> MqttSettings {
    let mut s = MqttSettings {
        host: "127.0.0.1".into(),
        port,
        topic: "#".into(),
        reconnect_delay: Duration::from_millis(100),
        ..MqttSettings::default()
    };
    // Channel 0: selector "bt" on any topic (main subscription).
    s.channels[0] = ChannelSettings { topic: String::new(), node: "bt".into(), mode: TempMode::C };
    // Channel 1: bare number on "sensors/et".
    s.channels[1] = ChannelSettings { topic: "sensors/et".into(), node: String::new(), mode: TempMode::C };
    // Channel 2: nested selector with a negative index on a dedicated topic.
    s.channels[2] = ChannelSettings { topic: "roaster/temps".into(), node: "temps[-1].v".into(), mode: TempMode::C };
    s
}

fn wait_until<F: FnMut() -> bool>(mut f: F, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if f() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

/// A plain rumqttc client used to publish or subscribe from the test side.
struct Peer {
    client: Client,
}

impl Peer {
    fn new(port: u16, id: &str) -> (Peer, Receiver<(String, Vec<u8>)>) {
        let mut opts = MqttOptions::new(id, "127.0.0.1", port);
        opts.set_keep_alive(Duration::from_secs(5));
        let (client, mut connection) = Client::new(opts, 10);
        let (tx, rx) = channel();
        thread::spawn(move || {
            for event in connection.iter() {
                if let Ok(Event::Incoming(Packet::Publish(p))) = event {
                    if tx.send((p.topic.clone(), p.payload.to_vec())).is_err() {
                        break;
                    }
                }
            }
        });
        (Peer { client }, rx)
    }
}

fn publish_until_read(peer: &Peer, port: &MqttPort, topic: &str, payload: &str, channel: usize, expected: f64) -> bool {
    wait_until(
        || {
            let _ = peer.client.publish(topic, QoS::AtMostOnce, false, payload.as_bytes().to_vec());
            thread::sleep(Duration::from_millis(50));
            port.read()[channel] == Some(expected)
        },
        Duration::from_secs(10),
    )
}

fn started(port: u16) -> MqttPort {
    let mut p = MqttPort::new(settings(port));
    p.start().expect("start");
    assert!(wait_until(|| p.is_connected(), Duration::from_secs(10)), "client did not connect");
    p
}

#[test]
fn readings_arrive_through_selectors_and_bare_numbers() {
    let port = start_broker();
    let mut mqtt = started(port);
    let (peer, _rx) = Peer::new(port, "peer-readings");
    thread::sleep(Duration::from_millis(200));

    assert!(publish_until_read(&peer, &mqtt, "roaster/data", r#"{"bt": 180.5}"#, 0, 180.5), "selector channel");
    assert!(publish_until_read(&peer, &mqtt, "sensors/et", "95.25", 1, 95.25), "bare-number channel");
    assert!(
        publish_until_read(&peer, &mqtt, "roaster/temps", r#"{"temps": [{"v": 1}, {"v": 2.5}]}"#, 2, 2.5),
        "negative index channel"
    );

    let r = mqtt.read();
    assert_eq!(r.len(), 12);
    assert_eq!(r[3], None, "untouched channel stays unset");
    mqtt.stop();
}

#[test]
fn non_json_and_wrong_topic_messages_are_ignored() {
    let port = start_broker();
    let mut mqtt = started(port);
    let (peer, _rx) = Peer::new(port, "peer-ignored");
    thread::sleep(Duration::from_millis(200));

    // Establish a known value first.
    assert!(publish_until_read(&peer, &mqtt, "roaster/data", r#"{"bt": 100}"#, 0, 100.0));
    // Non-JSON payload and a payload missing the selector must not change channel 0.
    peer.client.publish("roaster/data", QoS::AtMostOnce, false, b"not json".to_vec()).unwrap();
    peer.client.publish("roaster/data", QoS::AtMostOnce, false, br#"{"other": 1}"#.to_vec()).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(mqtt.read()[0], Some(100.0));
    mqtt.stop();
}

#[test]
fn temperature_scale_conversion_uses_application_mode() {
    let port = start_broker();
    let mut mqtt = started(port);
    mqtt.set_app_mode(TempMode::F);
    let (peer, _rx) = Peer::new(port, "peer-scale");
    thread::sleep(Duration::from_millis(200));
    // Channel 0 is Celsius; app is Fahrenheit, so 100 C reads as 212 F.
    assert!(publish_until_read(&peer, &mqtt, "roaster/data", r#"{"bt": 100}"#, 0, 212.0));
    mqtt.stop();
}

#[test]
fn publish_reaches_subscriber_as_python_json() {
    let port = start_broker();
    let (sub, sub_rx) = Peer::new(port, "peer-subscriber");
    sub.client.subscribe("artisan/cmd", QoS::AtMostOnce).unwrap();
    thread::sleep(Duration::from_millis(300));

    let mut mqtt = started(port);
    let payload = json!({"command": "set", "value": 1.5, "tags": ["a", "é"]});
    let mut got: Option<(String, Vec<u8>)> = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while got.is_none() && Instant::now() < deadline {
        mqtt.publish("artisan/cmd", &payload).expect("publish while connected");
        got = sub_rx.recv_timeout(Duration::from_millis(200)).ok();
    }
    let (topic, bytes) = got.expect("subscriber received the publish");
    assert_eq!(topic, "artisan/cmd");
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        r#"{"command": "set", "value": 1.5, "tags": ["a", "\u00e9"]}"#
    );
    mqtt.stop();
}

#[test]
fn publish_before_start_is_not_connected() {
    let mqtt = MqttPort::new(settings(1));
    assert!(matches!(mqtt.publish("t", &json!(1)), Err(MqttError::NotConnected)));
}

#[test]
fn unsupported_settings_are_reported_not_silently_ignored() {
    let port = 1883;
    let mut s = settings(port);
    s.protocol_version = ProtocolVersion::V5;
    assert!(matches!(MqttPort::new(s).start(), Err(MqttError::Unsupported(_))));

    let mut s = settings(port);
    s.transport = artisan_mqtt::TransportKind::WebSockets;
    assert!(matches!(MqttPort::new(s).start(), Err(MqttError::Unsupported(_))));
}

#[test]
fn stop_disconnects_and_restart_reconnects() {
    let port = start_broker();
    let mut mqtt = started(port);
    mqtt.stop();
    assert!(!mqtt.is_connected());
    assert_eq!(mqtt.read().len(), 12);

    mqtt.start().expect("restart");
    assert!(wait_until(|| mqtt.is_connected(), Duration::from_secs(10)), "reconnect after restart");
    mqtt.stop();
}

#[test]
fn start_resets_readings() {
    let port = start_broker();
    let mut mqtt = started(port);
    let (peer, _rx) = Peer::new(port, "peer-reset");
    thread::sleep(Duration::from_millis(200));
    assert!(publish_until_read(&peer, &mqtt, "roaster/data", r#"{"bt": 42}"#, 0, 42.0));
    mqtt.stop();
    mqtt.start().unwrap();
    assert_eq!(mqtt.read()[0], None, "readings cleared on start");
    mqtt.stop();
}
