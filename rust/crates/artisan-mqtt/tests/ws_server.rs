//! End-to-end tests of `WsPort` against an in-process tungstenite server on 127.0.0.1.

use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use artisan_mqtt::ws::WsSettings;
use artisan_mqtt::ws_protocol::{push_actions, EventKind, PushAction, RecorderState};
use artisan_mqtt::WsPort;
use serde_json::{json, Value};
use tungstenite::{Message, WebSocket};

struct Server {
    port: u16,
    accepts: Arc<AtomicUsize>,
    received: Receiver<Value>,
}

/// Starts a server. Each connection gets `on_connect` frames first, then answers requests:
/// `getData` gets a reply echoing the id and roasterID, `silent` gets none, `drop` closes the socket,
/// `push` sends two push messages in one frame.
fn start_server(on_connect: Vec<String>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepts = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = channel();
    let accepts_thread = Arc::clone(&accepts);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            accepts_thread.fetch_add(1, Ordering::SeqCst);
            let tx = tx.clone();
            let on_connect = on_connect.clone();
            thread::spawn(move || {
                let Ok(mut ws): Result<WebSocket<_>, _> = tungstenite::accept(stream) else { return };
                for frame in &on_connect {
                    let _ = ws.send(Message::Text(frame.clone().into()));
                }
                loop {
                    match ws.read() {
                        Ok(Message::Text(text)) => {
                            let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                            let _ = tx.send(v.clone());
                            match v["command"].as_str() {
                                Some("getData") => {
                                    let reply = json!({"id": v["id"], "roasterID": v["roasterID"], "result": "ok"});
                                    let _ = ws.send(Message::Text(reply.to_string().into()));
                                }
                                Some("drop") => return,
                                Some("push") => {
                                    let frame = "{\"pushMessage\":\"startRoasting\"}\n{\"pushMessage\":\"endRoasting\"}\n";
                                    let _ = ws.send(Message::Text(frame.into()));
                                }
                                _ => {}
                            }
                        }
                        Ok(Message::Close(_)) | Err(_) => return,
                        Ok(_) => {}
                    }
                }
            });
        }
    });
    Server { port, accepts, received: rx }
}

fn settings(port: u16) -> WsSettings {
    WsSettings {
        host: "127.0.0.1".into(),
        port,
        request_timeout: Duration::from_millis(1000),
        reconnect_interval: Duration::from_millis(50),
        machine_id: 7,
        ..WsSettings::default()
    }
}

fn wait_until<F: FnMut() -> bool>(mut f: F, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if f() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

fn started(port: u16) -> WsPort {
    let mut ws = WsPort::new(settings(port));
    ws.start();
    assert!(wait_until(|| ws.is_connected(), Duration::from_secs(10)), "did not connect");
    ws
}

#[test]
fn url_matches_python_format() {
    assert_eq!(WsSettings::default().url(), "ws://127.0.0.1/WebSocket");
    let s = WsSettings { port: 8080, path: "x".into(), ..WsSettings::default() };
    assert_eq!(s.url(), "ws://127.0.0.1:8080/x");
}

#[test]
fn blocking_request_returns_matching_reply() {
    let server = start_server(vec![]);
    let mut ws = started(server.port);
    let reply = ws.send(json!({"command": "getData"}), true).expect("reply");
    assert_eq!(reply["result"], json!("ok"));
    assert_eq!(reply["roasterID"], json!(7), "machine id sent as roasterID");
    let sent = server.received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(sent["command"], json!("getData"));
    assert_eq!(sent["id"], reply["id"], "reply carries the request id");
    ws.stop();
}

#[test]
fn blocking_request_times_out_without_reply() {
    let server = start_server(vec![]);
    let mut ws = started(server.port);
    let start = Instant::now();
    assert!(ws.send(json!({"command": "silent"}), true).is_none());
    assert!(start.elapsed() >= Duration::from_millis(900), "waited for request_timeout");
    // The port still works after a timeout.
    assert!(ws.send(json!({"command": "getData"}), true).is_some());
    ws.stop();
}

#[test]
fn non_blocking_send_is_queued_without_reply() {
    let server = start_server(vec![]);
    let mut ws = started(server.port);
    assert!(ws.send(json!({"command": "silent"}), false).is_none());
    let sent = server.received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(sent["command"], json!("silent"));
    ws.stop();
}

#[test]
fn send_before_start_returns_none() {
    let ws = WsPort::new(settings(1));
    assert!(ws.send(json!({"command": "getData"}), true).is_none());
    assert!(ws.send(json!({"command": "getData"}), false).is_none());
}

#[test]
fn blocking_send_while_disconnected_returns_none_immediately() {
    // Nothing listens on this port.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut ws = WsPort::new(settings(port));
    ws.start();
    let start = Instant::now();
    assert!(ws.send(json!({"command": "getData"}), true).is_none());
    assert!(start.elapsed() < Duration::from_millis(500), "no wait when not connected");
    ws.stop();
}

#[test]
fn push_messages_are_delivered_in_order() {
    let server = start_server(vec![
        "{\"pushMessage\":\"startRoasting\"}\n{\"pushMessage\":\"addEvent\",\"data\":{\"event\":\"colorChangeEvent\"}}".into(),
    ]);
    let mut ws = started(server.port);
    let mut pushes = Vec::new();
    assert!(wait_until(
        || {
            pushes.extend(ws.drain_push_messages());
            pushes.len() >= 2
        },
        Duration::from_secs(5)
    ));
    assert_eq!(pushes[0].name, "startRoasting");
    assert_eq!(pushes[1].name, "addEvent");
    assert_eq!(pushes[1].data, Some(json!({"event": "colorChangeEvent"})));

    // The decision logic applies them to the recorder state.
    let rec = RecorderState { flagstart: true, timeindex: [-1, 0, 0, 0, 0, 0, 0], delay: 3.0 };
    let settings = artisan_mqtt::ProtocolSettings::default();
    assert_eq!(push_actions(&settings, &pushes[0], &rec), vec![PushAction::MarkChargeDelayed(1.0)]);
    assert_eq!(push_actions(&settings, &pushes[1], &rec), vec![PushAction::MarkEvent(EventKind::Dry)]);
    ws.stop();
}

#[test]
fn replies_and_pushes_in_one_frame_are_split() {
    let server = start_server(vec![]);
    let mut ws = started(server.port);
    ws.send(json!({"command": "push"}), false);
    let mut pushes = Vec::new();
    assert!(wait_until(
        || {
            pushes.extend(ws.drain_push_messages());
            pushes.len() >= 2
        },
        Duration::from_secs(5)
    ));
    assert_eq!(pushes.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["startRoasting", "endRoasting"]);
    ws.stop();
}

#[test]
fn reconnects_after_the_server_drops_the_connection() {
    let server = start_server(vec![]);
    let mut ws = started(server.port);
    assert_eq!(server.accepts.load(Ordering::SeqCst), 1);
    ws.send(json!({"command": "drop"}), false);
    assert!(
        wait_until(|| server.accepts.load(Ordering::SeqCst) >= 2 && ws.is_connected(), Duration::from_secs(10)),
        "reconnected"
    );
    assert!(ws.send(json!({"command": "getData"}), true).is_some(), "works after reconnect");
    ws.stop();
}

#[test]
fn stop_disconnects_and_restart_reconnects() {
    let server = start_server(vec![]);
    let mut ws = started(server.port);
    ws.stop();
    assert!(!ws.is_connected());
    assert!(ws.send(json!({"command": "getData"}), true).is_none());
    ws.start();
    assert!(wait_until(|| ws.is_connected(), Duration::from_secs(10)));
    ws.stop();
}

#[test]
fn defaults_match_wsport_init() {
    // Port of TestWSPortInitialization in test_wsport.py.
    let s = WsSettings::default();
    assert_eq!(s.host, "127.0.0.1");
    assert_eq!(s.port, 80);
    assert_eq!(s.path, "WebSocket");
    assert_eq!(s.machine_id, 0);
    assert!(s.compression);
    assert_eq!(s.connect_timeout, Duration::from_secs(4));
    assert_eq!(s.request_timeout, Duration::from_millis(500));
    assert_eq!(s.reconnect_interval, Duration::from_millis(200));
    assert_eq!(s.ping_interval, Some(Duration::from_secs(20)));
    assert_eq!(s.ping_timeout, Some(Duration::from_secs(20)));
    let ws = WsPort::new(s);
    assert!(!ws.is_connected());
    assert!(ws.drain_push_messages().is_empty());
}
