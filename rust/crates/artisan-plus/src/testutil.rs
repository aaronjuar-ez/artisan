//! A tiny scripted HTTP/1.1 server for tests. It listens on 127.0.0.1 and answers
//! each request with the next scripted response. It never contacts a real service.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// One request as seen by the mock server.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    /// Path with query string, e.g. `/aroast/abc?modified_at=5`.
    pub target: String,
    /// Header names lowercased.
    pub headers: Vec<(String, String)>,
    /// Raw body bytes (still gzip-compressed if the client compressed them).
    pub body: Vec<u8>,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        let lower = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == lower).map(|(_, v)| v.as_str())
    }
}

/// What the server sends back for one request.
#[derive(Debug, Clone)]
pub struct Scripted {
    pub status: u16,
    pub content_type: &'static str,
    pub extra_headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// Sleep this long before answering (to exercise timeouts).
    pub delay: Duration,
    /// Accept the connection and close it without a response.
    pub drop_connection: bool,
}

impl Scripted {
    pub fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![],
            body: body.as_bytes().to_vec(),
            delay: Duration::ZERO,
            drop_connection: false,
        }
    }
    pub fn empty(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain",
            extra_headers: vec![],
            body: vec![],
            delay: Duration::ZERO,
            drop_connection: false,
        }
    }
    pub fn with_header(mut self, name: &'static str, value: &str) -> Self {
        self.extra_headers.push((name, value.to_owned()));
        self
    }
    pub fn delayed(mut self, d: Duration) -> Self {
        self.delay = d;
        self
    }
}

/// A running mock server. Dropping it does not stop the thread, which exits after the
/// scripted responses are used up or when the process ends.
pub struct MockServer {
    pub base: String,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
    _thread: JoinHandle<()>,
}

impl MockServer {
    pub fn start(script: Vec<Scripted>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let rec = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            let mut script = script.into_iter();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let Some(req) = read_request(&mut stream) else { continue };
                rec.lock().unwrap().push(req);
                let Some(resp) = script.next() else {
                    let _ = write_response(&mut stream, &Scripted::empty(500));
                    continue;
                };
                if resp.drop_connection {
                    continue;
                }
                if !resp.delay.is_zero() {
                    thread::sleep(resp.delay);
                }
                let _ = write_response(&mut stream, &resp);
            }
        });
        Self { base: format!("http://{addr}"), requests, _thread: handle }
    }

    pub fn recorded(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).ok()?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim().to_owned();
            if k == "content-length" {
                content_length = v.parse().unwrap_or(0);
            }
            headers.push((k, v));
        }
    }
    let mut body = vec![0u8; content_length];
    reader.read_exact(&mut body).ok()?;
    Some(Recorded { method, target, headers, body })
}

fn write_response(stream: &mut TcpStream, r: &Scripted) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: {}\r\n", r.status, r.body.len(), r.content_type);
    for (k, v) in &r.extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&r.body)?;
    stream.flush()
}
