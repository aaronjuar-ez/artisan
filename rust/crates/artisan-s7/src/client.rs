//! Minimal S7comm client over ISO-on-TCP (RFC 1006): TPKT, COTP connect, S7 setup
//! communication, and Read Var / Write Var for S7 areas. No external library.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::error::S7Error;
use crate::settings::S7Area;

/// PDU length requested during S7 setup communication.
const REQUESTED_PDU_LENGTH: u16 = 480;
/// Socket timeout used while connecting, matching artisan's `isOpen` probe.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
/// Socket timeout for individual PDU exchanges.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// Largest S7 address expressible in the 3-byte item address (bit address).
const MAX_BIT_ADDRESS: u32 = 0x00FF_FFFF;

const TPKT_VERSION: u8 = 3;
const COTP_CR: u8 = 0xE0;
const COTP_CC: u8 = 0xD0;
const COTP_DT: u8 = 0xF0;
const S7_PROTOCOL_ID: u8 = 0x32;
const ROSCTR_JOB: u8 = 0x01;
const ROSCTR_ACK_DATA: u8 = 0x03;
const FN_SETUP: u8 = 0xF0;
const FN_READ_VAR: u8 = 0x04;
const FN_WRITE_VAR: u8 = 0x05;
const RETURN_SUCCESS: u8 = 0xFF;
const TRANSPORT_BYTE: u8 = 0x02;
const TRANSPORT_BIT_RESULT: u8 = 0x04;
const TRANSPORT_OCTET_RESULT: u8 = 0x09;
const SYNTAX_ID_S7ANY: u8 = 0x10;

/// A connected S7comm session.
#[derive(Debug)]
pub struct S7Client {
    stream: TcpStream,
    pdu_length: usize,
    pdu_ref: u16,
}

impl S7Client {
    /// Opens TCP, performs the COTP connect with rack/slot TSAPs and the S7 setup exchange.
    pub fn connect(host: &str, port: u16, rack: u8, slot: u8) -> Result<Self, S7Error> {
        let addr = (host, port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| S7Error::InvalidArgument(format!("cannot resolve {host}")))?;
        let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        stream.set_nodelay(true)?;
        let mut client = S7Client { stream, pdu_length: 240, pdu_ref: 0 };
        client.cotp_connect(rack, slot)?;
        client.setup_communication()?;
        Ok(client)
    }

    /// The negotiated PDU length in bytes.
    pub fn pdu_length(&self) -> usize {
        self.pdu_length
    }

    /// Reads `size` bytes from `area` (data block `db` for `S7Area::Db`) starting at byte `start`.
    /// Large reads are split to fit the negotiated PDU.
    pub fn read_area(&mut self, area: S7Area, db: u16, start: u32, size: usize) -> Result<Vec<u8>, S7Error> {
        let max = self.pdu_length.saturating_sub(18).max(1);
        let mut out = Vec::with_capacity(size);
        while out.len() < size {
            let chunk = (size - out.len()).min(max);
            let offset = start
                .checked_add(out.len() as u32)
                .ok_or_else(|| S7Error::InvalidArgument("read address overflow".into()))?;
            let data = self.read_single(area, db, offset, chunk)?;
            out.extend_from_slice(&data);
        }
        Ok(out)
    }

    /// Writes `data` to `area` (data block `db` for `S7Area::Db`) starting at byte `start`.
    pub fn write_area(&mut self, area: S7Area, db: u16, start: u32, data: &[u8]) -> Result<(), S7Error> {
        let max = self.pdu_length.saturating_sub(28).max(1);
        let mut written = 0usize;
        while written < data.len() {
            let chunk = (data.len() - written).min(max);
            let offset = start
                .checked_add(written as u32)
                .ok_or_else(|| S7Error::InvalidArgument("write address overflow".into()))?;
            self.write_single(area, db, offset, &data[written..written + chunk])?;
            written += chunk;
        }
        Ok(())
    }

    fn read_single(&mut self, area: S7Area, db: u16, start: u32, size: usize) -> Result<Vec<u8>, S7Error> {
        let item = item_spec(area, db, start, size)?;
        let mut param = vec![FN_READ_VAR, 1];
        param.extend_from_slice(&item);
        let pdu = self.exchange(ROSCTR_JOB, &param, &[])?;
        let (resp_param, resp_data) = split_ack(&pdu)?;
        if resp_param.first() != Some(&FN_READ_VAR) || resp_param.get(1) != Some(&1) {
            return Err(S7Error::Protocol("unexpected read response parameters".into()));
        }
        let ret = *resp_data.first().ok_or_else(|| S7Error::Protocol("missing read return code".into()))?;
        if ret != RETURN_SUCCESS {
            return Err(S7Error::Plc { context: "read var", code: ret });
        }
        let transport = *resp_data.get(1).ok_or_else(|| S7Error::Protocol("missing transport size".into()))?;
        let len = u16::from_be_bytes(
            resp_data
                .get(2..4)
                .and_then(|s| <[u8; 2]>::try_from(s).ok())
                .ok_or_else(|| S7Error::Protocol("missing data length".into()))?,
        ) as usize;
        // Bit-result transports carry the length in bits; octet strings in bytes.
        let byte_len = if transport == TRANSPORT_OCTET_RESULT { len } else { len / 8 };
        if byte_len != size {
            return Err(S7Error::ShortRead { expected: size, got: byte_len });
        }
        resp_data
            .get(4..4 + byte_len)
            .map(<[u8]>::to_vec)
            .ok_or(S7Error::ShortRead { expected: size, got: resp_data.len().saturating_sub(4) })
    }

    fn write_single(&mut self, area: S7Area, db: u16, start: u32, data: &[u8]) -> Result<(), S7Error> {
        let item = item_spec(area, db, start, data.len())?;
        let mut param = vec![FN_WRITE_VAR, 1];
        param.extend_from_slice(&item);
        let mut payload = vec![0x00, TRANSPORT_BIT_RESULT];
        let bits = u16::try_from(data.len() * 8)
            .map_err(|_| S7Error::InvalidArgument("write too long".into()))?;
        payload.extend_from_slice(&bits.to_be_bytes());
        payload.extend_from_slice(data);
        let pdu = self.exchange(ROSCTR_JOB, &param, &payload)?;
        let (resp_param, resp_data) = split_ack(&pdu)?;
        if resp_param.first() != Some(&FN_WRITE_VAR) {
            return Err(S7Error::Protocol("unexpected write response parameters".into()));
        }
        let ret = *resp_data.first().ok_or_else(|| S7Error::Protocol("missing write return code".into()))?;
        if ret != RETURN_SUCCESS {
            return Err(S7Error::Plc { context: "write var", code: ret });
        }
        Ok(())
    }

    fn cotp_connect(&mut self, rack: u8, slot: u8) -> Result<(), S7Error> {
        // Local TSAP 0x0100 (PG), remote TSAP 0x0100 + rack*0x20 + slot.
        let local: u16 = 0x0100;
        let remote: u16 = 0x0100 + u16::from(rack) * 0x20 + u16::from(slot);
        let mut cr = vec![COTP_CR, 0x00, 0x00, 0x00, 0x01, 0x00];
        cr.extend_from_slice(&[0xC0, 0x01, 0x0A]); // TPDU size 1024
        cr.extend_from_slice(&[0xC1, 0x02]);
        cr.extend_from_slice(&local.to_be_bytes());
        cr.extend_from_slice(&[0xC2, 0x02]);
        cr.extend_from_slice(&remote.to_be_bytes());
        let mut frame = vec![(cr.len()) as u8]; // length indicator
        frame.extend_from_slice(&cr);
        self.send_tpkt(&frame)?;
        let resp = self.recv_tpkt()?;
        if resp.len() < 2 || resp[1] != COTP_CC {
            return Err(S7Error::Protocol("COTP connection was not confirmed".into()));
        }
        Ok(())
    }

    fn setup_communication(&mut self) -> Result<(), S7Error> {
        let mut param = vec![FN_SETUP, 0x00];
        param.extend_from_slice(&1u16.to_be_bytes()); // max AMQ calling
        param.extend_from_slice(&1u16.to_be_bytes()); // max AMQ called
        param.extend_from_slice(&REQUESTED_PDU_LENGTH.to_be_bytes());
        let pdu = self.exchange(ROSCTR_JOB, &param, &[])?;
        let (resp_param, _) = split_ack(&pdu)?;
        if resp_param.first() != Some(&FN_SETUP) || resp_param.len() < 8 {
            return Err(S7Error::Protocol("unexpected setup communication response".into()));
        }
        let negotiated = u16::from_be_bytes([resp_param[6], resp_param[7]]) as usize;
        if negotiated < 40 {
            return Err(S7Error::Protocol(format!("PDU length {negotiated} too small")));
        }
        self.pdu_length = negotiated.min(usize::from(REQUESTED_PDU_LENGTH));
        Ok(())
    }

    /// Sends one S7 job and returns the full response PDU (starting at the S7 protocol id).
    fn exchange(&mut self, rosctr: u8, param: &[u8], data: &[u8]) -> Result<Vec<u8>, S7Error> {
        self.pdu_ref = self.pdu_ref.wrapping_add(1);
        let mut pdu = vec![S7_PROTOCOL_ID, rosctr, 0, 0];
        pdu.extend_from_slice(&self.pdu_ref.to_be_bytes());
        pdu.extend_from_slice(&(param.len() as u16).to_be_bytes());
        pdu.extend_from_slice(&(data.len() as u16).to_be_bytes());
        pdu.extend_from_slice(param);
        pdu.extend_from_slice(data);
        // COTP data telegram: length indicator 2, type DT, EOT bit set.
        let mut frame = vec![0x02, COTP_DT, 0x80];
        frame.extend_from_slice(&pdu);
        self.send_tpkt(&frame)?;
        let resp = self.recv_tpkt()?;
        if resp.len() < 3 || resp[1] != COTP_DT {
            return Err(S7Error::Protocol("expected COTP data telegram".into()));
        }
        Ok(resp[3..].to_vec())
    }

    fn send_tpkt(&mut self, payload: &[u8]) -> Result<(), S7Error> {
        let total = payload.len() + 4;
        let len = u16::try_from(total).map_err(|_| S7Error::InvalidArgument("frame too large".into()))?;
        let mut frame = vec![TPKT_VERSION, 0];
        frame.extend_from_slice(&len.to_be_bytes());
        frame.extend_from_slice(payload);
        self.stream.write_all(&frame)?;
        self.stream.flush()?;
        Ok(())
    }

    fn recv_tpkt(&mut self) -> Result<Vec<u8>, S7Error> {
        let mut header = [0u8; 4];
        self.stream.read_exact(&mut header)?;
        if header[0] != TPKT_VERSION {
            return Err(S7Error::Protocol(format!("bad TPKT version {}", header[0])));
        }
        let total = u16::from_be_bytes([header[2], header[3]]) as usize;
        if total < 4 {
            return Err(S7Error::Protocol("bad TPKT length".into()));
        }
        let mut body = vec![0u8; total - 4];
        self.stream.read_exact(&mut body)?;
        Ok(body)
    }
}

/// Builds the S7ANY item specification for `size` bytes at byte `start`.
fn item_spec(area: S7Area, db: u16, start: u32, size: usize) -> Result<[u8; 12], S7Error> {
    let count = u16::try_from(size).map_err(|_| S7Error::InvalidArgument("size too large".into()))?;
    let bit_address = start
        .checked_mul(8)
        .filter(|a| *a <= MAX_BIT_ADDRESS)
        .ok_or_else(|| S7Error::InvalidArgument(format!("address {start} out of range")))?;
    let db_number = if area == S7Area::Db { db } else { 0 };
    let mut item = [0u8; 12];
    item[0] = 0x12; // variable specification
    item[1] = 0x0A; // remaining length
    item[2] = SYNTAX_ID_S7ANY;
    item[3] = TRANSPORT_BYTE;
    item[4..6].copy_from_slice(&count.to_be_bytes());
    item[6..8].copy_from_slice(&db_number.to_be_bytes());
    item[8] = area.code();
    item[9..12].copy_from_slice(&bit_address.to_be_bytes()[1..]);
    Ok(item)
}

/// Splits an ack_data PDU into (parameters, data), checking the S7 error class/code.
fn split_ack(pdu: &[u8]) -> Result<(&[u8], &[u8]), S7Error> {
    if pdu.len() < 12 || pdu[0] != S7_PROTOCOL_ID || pdu[1] != ROSCTR_ACK_DATA {
        return Err(S7Error::Protocol("expected S7 ack_data response".into()));
    }
    if pdu[10] != 0 || pdu[11] != 0 {
        return Err(S7Error::Plc { context: "S7 error class/code", code: pdu[11] });
    }
    let param_len = u16::from_be_bytes([pdu[6], pdu[7]]) as usize;
    let data_len = u16::from_be_bytes([pdu[8], pdu[9]]) as usize;
    let param = pdu
        .get(12..12 + param_len)
        .ok_or_else(|| S7Error::Protocol("truncated parameters".into()))?;
    let data = pdu
        .get(12 + param_len..12 + param_len + data_len)
        .ok_or_else(|| S7Error::Protocol("truncated data".into()))?;
    Ok((param, data))
}
