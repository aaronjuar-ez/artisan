//! End-to-end tests: real HTTP and WebSocket traffic over loopback.

use std::net::SocketAddr;
use std::time::Duration;

use artisan_weblcds::{Alert, LcdStyle, LcdValues, WebLcdServer};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

const WAIT: Duration = Duration::from_secs(5);

async fn start_default() -> (WebLcdServer, SocketAddr) {
    let mut server = WebLcdServer::new(LcdStyle::default()).expect("valid style");
    let addr = server.start_on(SocketAddr::from(([127, 0, 0, 1], 0))).await.expect("bind");
    (server, addr)
}

/// Minimal HTTP/1.1 GET; returns (status line, headers, body).
async fn http_get(addr: SocketAddr, path: &str) -> (String, String, String) {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut raw = Vec::new();
    timeout(WAIT, stream.read_to_end(&mut raw)).await.expect("read timed out").expect("read");
    let text = String::from_utf8(raw).expect("utf8 response");
    let (head, body) = text.split_once("\r\n\r\n").expect("header terminator");
    let mut lines = head.lines();
    let status = lines.next().unwrap_or_default().to_owned();
    (status, head.to_owned(), body.to_owned())
}

async fn connect_ws(addr: SocketAddr, path: &str) -> Client {
    let (ws, _) = timeout(WAIT, connect_async(format!("ws://{addr}/{path}")))
        .await
        .expect("ws connect timed out")
        .expect("ws connect");
    ws
}

/// Asks for the latest state the way the page does on open, then reads one message.
async fn next_text(ws: &mut Client) -> String {
    loop {
        let msg = timeout(WAIT, ws.next()).await.expect("no message within timeout");
        match msg.expect("stream ended").expect("ws error") {
            Message::Text(text) => return text.to_string(),
            Message::Close(_) => panic!("unexpected close"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn serves_restyled_page_at_index_path() {
    let (mut server, addr) = start_default().await;

    let (status, head, body) = http_get(addr, "/artisan").await;
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(head.to_ascii_lowercase().contains("content-type: text/html"), "headers: {head}");
    assert!(body.contains(r#"WebSocket(scheme + location.host + WEBSOCKET_PATH)"#));
    assert!(body.contains(r#"WEBSOCKET_PATH = "/websocket""#));
    assert!(body.contains("&nbsp;--"), "none symbol missing");
    assert!(body.contains("#D9361E"), "ET colour missing");
    assert!(body.contains("#1F4FD6"), "BT colour missing");
    assert!(body.contains("prefers-color-scheme: dark"));
    assert!(!body.contains("{{"), "unresolved placeholder");
    assert!(!body.contains("bigtext") && !body.contains("jquery"), "legacy dependencies served");

    let (status, _, _) = http_get(addr, "/").await;
    assert_eq!(status, "HTTP/1.1 404 Not Found");

    server.stop().await;
}

#[tokio::test]
async fn pushed_values_arrive_in_python_format() {
    let (mut server, addr) = start_default().await;
    let mut ws = connect_ws(addr, "websocket").await;
    ws.send(Message::Text("".into())).await.expect("send");

    server.push(&LcdValues {
        bt: Some("123.4".into()),
        et: Some("150.2".into()),
        time: Some("05:12".into()),
        alert: None,
    });
    assert_eq!(next_text(&mut ws).await, r#"{"data":{"bt":"123.4","et":"150.2","time":"05:12"}}"#);

    server.push(&LcdValues { et: Some("151.0".into()), ..Default::default() });
    assert_eq!(next_text(&mut ws).await, r#"{"data":{"et":"151.0"}}"#);

    server.stop().await;
}

#[tokio::test]
async fn alert_arrives_in_python_format() {
    let (mut server, addr) = start_default().await;
    let mut ws = connect_ws(addr, "websocket").await;
    ws.send(Message::Text("".into())).await.expect("send");

    server.push(&LcdValues {
        alert: Some(Alert { text: "First crack".into(), title: Some("Alarm".into()), timeout: Some(10) }),
        ..Default::default()
    });
    assert_eq!(
        next_text(&mut ws).await,
        r#"{"data":{},"alert":{"text":"First crack","title":"Alarm","timeout":10}}"#
    );

    server.stop().await;
}

#[tokio::test]
async fn late_client_gets_latest_state_on_request() {
    let (mut server, addr) = start_default().await;
    server.push(&LcdValues { bt: Some("100.0".into()), ..Default::default() });
    server.push(&LcdValues { bt: Some("101.5".into()), ..Default::default() });

    let mut ws = connect_ws(addr, "websocket").await;
    ws.send(Message::Text("".into())).await.expect("send");
    assert_eq!(next_text(&mut ws).await, r#"{"data":{"bt":"101.5"}}"#);

    server.stop().await;
}

#[tokio::test]
async fn custom_paths_are_honoured() {
    let style = LcdStyle { index_path: "lcd".into(), websocket_path: "live".into(), ..LcdStyle::default() };
    let mut server = WebLcdServer::new(style).expect("valid style");
    let addr = server.start(0).await.expect("bind");
    let addr = SocketAddr::from(([127, 0, 0, 1], addr.port()));

    let (status, _, body) = http_get(addr, "/lcd").await;
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(body.contains(r#"WEBSOCKET_PATH = "/live""#));

    let mut ws = connect_ws(addr, "live").await;
    ws.send(Message::Text("".into())).await.expect("send");
    server.push(&LcdValues { time: Some("00:01".into()), ..Default::default() });
    assert_eq!(next_text(&mut ws).await, r#"{"data":{"time":"00:01"}}"#);

    server.stop().await;
}

#[tokio::test]
async fn stop_closes_clients_and_frees_the_port() {
    let (mut server, addr) = start_default().await;
    let mut ws = connect_ws(addr, "websocket").await;
    ws.send(Message::Text("".into())).await.expect("send");

    server.stop().await;
    assert!(server.local_addr().is_none());

    let close = timeout(WAIT, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(Some(frame)))) => return Some(frame.code),
                Some(Ok(_)) => continue,
                _ => return None,
            }
        }
    })
    .await
    .expect("close frame timed out");
    assert_eq!(close, Some(CloseCode::Away));

    assert!(TcpStream::connect(addr).await.is_err(), "port still accepting connections");
}

#[tokio::test]
async fn start_twice_is_an_error_and_restart_works() {
    let mut server = WebLcdServer::new(LcdStyle::default()).expect("valid style");
    server.start(0).await.expect("bind");
    assert!(server.start(0).await.is_err());
    server.stop().await;

    let again = server.start(0).await.expect("restart");
    assert_ne!(again.port(), 0);
    server.stop().await;
}

#[tokio::test]
async fn push_without_server_is_harmless() {
    let server = WebLcdServer::new(LcdStyle::default()).expect("valid style");
    server.push(&LcdValues { bt: Some("1.0".into()), ..Default::default() });
}
