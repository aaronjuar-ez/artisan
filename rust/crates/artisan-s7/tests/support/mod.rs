//! In-process mock S7 PLC speaking the subset of S7comm the client uses:
//! TPKT/COTP connect, S7 setup communication, Read Var and Write Var (multi-item).

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const AREA_DB: u8 = 0x84;
pub const AREA_PE: u8 = 0x81;
pub const AREA_PA: u8 = 0x82;
pub const AREA_MK: u8 = 0x83;

/// One Read Var item as seen by the mock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadRecord {
    pub area: u8,
    pub db: u16,
    pub start_byte: u32,
    pub len: usize,
}

#[derive(Default)]
struct State {
    /// (area code, db number) => memory bytes; db is 0 for non-DB areas.
    memory: HashMap<(u8, u16), Vec<u8>>,
    reads: Vec<ReadRecord>,
    writes: Vec<ReadRecord>,
    fail_reads: bool,
    fail_writes: bool,
    max_pdu: u16,
    connections: usize,
}

pub struct MockS7 {
    port: u16,
    state: Arc<Mutex<State>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    next_connection_id: Arc<AtomicU16>,
}

impl MockS7 {
    /// Starts the mock on 127.0.0.1 with an ephemeral port.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let state = Arc::new(Mutex::new(State { max_pdu: 480, ..State::default() }));
        let shutdown = Arc::new(AtomicBool::new(false));
        let next_connection_id = Arc::new(AtomicU16::new(0));
        let (st, sd) = (Arc::clone(&state), Arc::clone(&shutdown));
        let handle = thread::spawn(move || {
            while !sd.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        st.lock().unwrap().connections += 1;
                        let (st2, sd2) = (Arc::clone(&st), Arc::clone(&sd));
                        thread::spawn(move || serve(stream, st2, sd2));
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(5)),
                    Err(_) => break,
                }
            }
        });
        MockS7 { port, state, shutdown, handle: Some(handle), next_connection_id }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Writes `bytes` into the memory of `area` / `db` at byte `offset`, growing it to 512 bytes if needed.
    pub fn set_bytes(&self, area: u8, db: u16, offset: usize, bytes: &[u8]) {
        let mut st = self.state.lock().unwrap();
        let mem = st.memory.entry((area, db_key(area, db))).or_insert_with(|| vec![0; 512]);
        if mem.len() < offset + bytes.len() {
            mem.resize(offset + bytes.len(), 0);
        }
        mem[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    /// Reads `len` bytes of memory (zero where never written).
    pub fn get_bytes(&self, area: u8, db: u16, offset: usize, len: usize) -> Vec<u8> {
        let st = self.state.lock().unwrap();
        let mem = st.memory.get(&(area, db_key(area, db)));
        (0..len)
            .map(|i| mem.and_then(|m| m.get(offset + i).copied()).unwrap_or(0))
            .collect()
    }

    pub fn reads(&self) -> Vec<ReadRecord> {
        self.state.lock().unwrap().reads.clone()
    }

    pub fn writes(&self) -> Vec<ReadRecord> {
        self.state.lock().unwrap().writes.clone()
    }

    pub fn clear_log(&self) {
        let mut st = self.state.lock().unwrap();
        st.reads.clear();
        st.writes.clear();
    }

    /// When set, Read Var items are answered with return code 0x05 (address out of range).
    pub fn set_fail_reads(&self, fail: bool) {
        self.state.lock().unwrap().fail_reads = fail;
    }

    /// When set, Write Var items are answered with return code 0x05.
    pub fn set_fail_writes(&self, fail: bool) {
        self.state.lock().unwrap().fail_writes = fail;
    }

    /// Maximal PDU length the mock grants in setup communication.
    pub fn set_max_pdu(&self, len: u16) {
        self.state.lock().unwrap().max_pdu = len;
    }

    /// Number of TCP connections accepted so far.
    pub fn connections(&self) -> usize {
        self.state.lock().unwrap().connections
    }

    /// Unused helper kept for connection bookkeeping in tests.
    pub fn next_id(&self) -> u16 {
        self.next_connection_id.fetch_add(1, Ordering::SeqCst)
    }
}

impl Drop for MockS7 {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn db_key(area: u8, db: u16) -> u16 {
    if area == AREA_DB { db } else { 0 }
}

fn serve(mut stream: TcpStream, state: Arc<Mutex<State>>, shutdown: Arc<AtomicBool>) {
    stream.set_read_timeout(Some(Duration::from_millis(200))).ok();
    stream.set_nodelay(true).ok();
    while !shutdown.load(Ordering::SeqCst) {
        let Some(body) = read_tpkt(&mut stream) else { continue };
        if body.len() < 2 {
            return;
        }
        let reply = match body[1] {
            0xE0 => Some(vec![0x06, 0xD0, 0x00, 0x01, 0x00, 0x01, 0x00]), // COTP CC
            0xF0 => handle_s7(&body[3..], &state),
            _ => None,
        };
        let Some(reply) = reply else { return };
        if write_tpkt(&mut stream, &reply).is_err() {
            return;
        }
    }
}

/// Reads one TPKT frame body. Returns None on timeout, None-equivalent empty on close.
fn read_tpkt(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut header = [0u8; 4];
    match stream.read_exact(&mut header) {
        Ok(()) => {}
        Err(_) => return None,
    }
    let total = u16::from_be_bytes([header[2], header[3]]) as usize;
    let mut body = vec![0u8; total.saturating_sub(4)];
    stream.read_exact(&mut body).ok()?;
    Some(body)
}

fn write_tpkt(stream: &mut TcpStream, payload: &[u8]) -> std::io::Result<()> {
    let total = (payload.len() + 4) as u16;
    let mut frame = vec![3, 0];
    frame.extend_from_slice(&total.to_be_bytes());
    frame.extend_from_slice(payload);
    stream.write_all(&frame)
}

/// Handles one S7 PDU carried in a COTP DT telegram (`pdu` starts at the 0x32 protocol id).
/// The reply is the full COTP DT telegram body.
fn handle_s7(pdu: &[u8], state: &Arc<Mutex<State>>) -> Option<Vec<u8>> {
    if pdu.len() < 10 || pdu[0] != 0x32 {
        return None;
    }
    let rosctr = pdu[1];
    let reference = [pdu[4], pdu[5]];
    let param_len = u16::from_be_bytes([pdu[6], pdu[7]]) as usize;
    let data_len = u16::from_be_bytes([pdu[8], pdu[9]]) as usize;
    let param = pdu.get(10..10 + param_len)?;
    let data = pdu.get(10 + param_len..10 + param_len + data_len)?;
    if rosctr != 0x01 {
        return None;
    }
    let (resp_param, resp_data) = match param.first()? {
        0xF0 => {
            let max = state.lock().unwrap().max_pdu;
            let mut p = vec![0xF0, 0x00, 0x00, 0x01, 0x00, 0x01];
            p.extend_from_slice(&max.to_be_bytes());
            (p, Vec::new())
        }
        0x04 => read_items(param, &state.lock().unwrap().clone_for_read(), state)?,
        0x05 => write_items(param, data, state)?,
        _ => (vec![param[0]], vec![0x01]),
    };
    let mut out = vec![0x02, 0xF0, 0x80, 0x32, 0x03, 0x00, 0x00];
    out.extend_from_slice(&reference);
    out.extend_from_slice(&(resp_param.len() as u16).to_be_bytes());
    out.extend_from_slice(&(resp_data.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0x00, 0x00]);
    out.extend_from_slice(&resp_param);
    out.extend_from_slice(&resp_data);
    Some(out)
}

/// Snapshot helper so the read path can run without holding the lock across the whole PDU.
trait CloneForRead {
    fn clone_for_read(&self) -> ReadSnapshot;
}

struct ReadSnapshot {
    fail: bool,
}

impl CloneForRead for State {
    fn clone_for_read(&self) -> ReadSnapshot {
        ReadSnapshot { fail: self.fail_reads }
    }
}

fn read_items(param: &[u8], snap: &ReadSnapshot, state: &Arc<Mutex<State>>) -> Option<(Vec<u8>, Vec<u8>)> {
    let count = *param.get(1)? as usize;
    let mut resp_data = Vec::new();
    for i in 0..count {
        let item = param.get(2 + i * 12..2 + (i + 1) * 12)?;
        let (area, db, start, len) = parse_item(item)?;
        {
            let mut st = state.lock().unwrap();
            st.reads.push(ReadRecord { area, db, start_byte: start, len });
        }
        if snap.fail {
            resp_data.extend_from_slice(&[0x05, 0x00, 0x00, 0x00]);
            continue;
        }
        let bytes = {
            let st = state.lock().unwrap();
            let mem = st.memory.get(&(area, db_key(area, db)));
            (0..len)
                .map(|k| mem.and_then(|m| m.get(start as usize + k).copied()).unwrap_or(0))
                .collect::<Vec<u8>>()
        };
        resp_data.push(0xFF);
        resp_data.push(0x04); // BIT transport, length in bits
        resp_data.extend_from_slice(&((len * 8) as u16).to_be_bytes());
        resp_data.extend_from_slice(&bytes);
    }
    let mut resp_param = vec![0x04, count as u8];
    resp_param.shrink_to_fit();
    Some((resp_param, resp_data))
}

fn write_items(param: &[u8], data: &[u8], state: &Arc<Mutex<State>>) -> Option<(Vec<u8>, Vec<u8>)> {
    let count = *param.get(1)? as usize;
    let mut cursor = 0usize;
    let mut resp_data = Vec::new();
    for i in 0..count {
        let item = param.get(2 + i * 12..2 + (i + 1) * 12)?;
        let (area, db, start, len) = parse_item(item)?;
        let header = data.get(cursor..cursor + 4)?;
        let bits = u16::from_be_bytes([header[2], header[3]]) as usize;
        let payload = data.get(cursor + 4..cursor + 4 + bits / 8)?;
        cursor += 4 + bits / 8;
        let mut st = state.lock().unwrap();
        st.writes.push(ReadRecord { area, db, start_byte: start, len });
        if st.fail_writes || payload.len() != len {
            resp_data.push(0x05);
            continue;
        }
        let mem = st.memory.entry((area, db_key(area, db))).or_insert_with(|| vec![0; 512]);
        let end = start as usize + len;
        if mem.len() < end {
            mem.resize(end, 0);
        }
        mem[start as usize..end].copy_from_slice(payload);
        resp_data.push(0xFF);
    }
    Some((vec![0x05, count as u8], resp_data))
}

fn parse_item(item: &[u8]) -> Option<(u8, u16, u32, usize)> {
    if item[0] != 0x12 || item[2] != 0x10 {
        return None;
    }
    let len = u16::from_be_bytes([item[4], item[5]]) as usize;
    let db = u16::from_be_bytes([item[6], item[7]]);
    let area = item[8];
    let bit_addr = u32::from_be_bytes([0, item[9], item[10], item[11]]);
    Some((area, db, bit_addr / 8, len))
}
