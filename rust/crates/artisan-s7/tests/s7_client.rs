//! Protocol-level tests of the S7comm client against the in-process mock PLC.

mod support;

use artisan_s7::{S7Area, S7Client, S7Error};
use support::{MockS7, AREA_DB, AREA_PA};

#[test]
fn reads_data_block_bytes() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x12, 0x34, 0x56, 0x78]);
    let mut client = S7Client::connect("127.0.0.1", plc.port(), 0, 0).expect("connect");
    let data = client.read_area(S7Area::Db, 1, 0, 4).expect("read");
    assert_eq!(data, vec![0x12, 0x34, 0x56, 0x78]);
    let reads = plc.reads();
    assert_eq!(reads.len(), 1);
    assert_eq!((reads[0].area, reads[0].db, reads[0].start_byte, reads[0].len), (AREA_DB, 1, 0, 4));
}

#[test]
fn reads_non_db_area_with_zero_db_number() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_PA, 0, 3, &[0xAB, 0xCD]);
    let mut client = S7Client::connect("127.0.0.1", plc.port(), 0, 0).expect("connect");
    let data = client.read_area(S7Area::Pa, 7, 3, 2).expect("read");
    assert_eq!(data, vec![0xAB, 0xCD]);
    assert_eq!(plc.reads()[0].db, 0, "db number is only meaningful for the DB area");
}

#[test]
fn writes_then_reads_back() {
    let plc = MockS7::start();
    let mut client = S7Client::connect("127.0.0.1", plc.port(), 0, 0).expect("connect");
    client.write_area(S7Area::Db, 2, 10, &[0xDE, 0xAD, 0xBE, 0xEF]).expect("write");
    assert_eq!(plc.get_bytes(AREA_DB, 2, 10, 4), vec![0xDE, 0xAD, 0xBE, 0xEF]);
    assert_eq!(client.read_area(S7Area::Db, 2, 10, 4).expect("read"), vec![0xDE, 0xAD, 0xBE, 0xEF]);
}

#[test]
fn negotiates_pdu_length_and_splits_large_reads() {
    let plc = MockS7::start();
    plc.set_max_pdu(240);
    let pattern: Vec<u8> = (0..700u32).map(|i| (i % 251) as u8).collect();
    plc.set_bytes(AREA_DB, 1, 0, &pattern);
    let mut client = S7Client::connect("127.0.0.1", plc.port(), 0, 0).expect("connect");
    assert_eq!(client.pdu_length(), 240);
    let data = client.read_area(S7Area::Db, 1, 0, 700).expect("read");
    assert_eq!(data, pattern);
    // 240 - 18 = 222 bytes per request => 4 requests for 700 bytes.
    assert_eq!(plc.reads().len(), 4);
}

#[test]
fn splits_large_writes() {
    let plc = MockS7::start();
    plc.set_max_pdu(240);
    let pattern: Vec<u8> = (0..300u32).map(|i| (i % 200) as u8).collect();
    let mut client = S7Client::connect("127.0.0.1", plc.port(), 0, 0).expect("connect");
    client.write_area(S7Area::Db, 1, 0, &pattern).expect("write");
    assert_eq!(plc.get_bytes(AREA_DB, 1, 0, 300), pattern);
    // 240 - 28 = 212 bytes per request => 2 requests.
    assert_eq!(plc.writes().len(), 2);
}

#[test]
fn plc_error_return_code_is_reported() {
    let plc = MockS7::start();
    plc.set_fail_reads(true);
    let mut client = S7Client::connect("127.0.0.1", plc.port(), 0, 0).expect("connect");
    match client.read_area(S7Area::Db, 1, 0, 2) {
        Err(S7Error::Plc { code, .. }) => assert_eq!(code, 0x05),
        other => panic!("expected PLC error, got {other:?}"),
    }
}

#[test]
fn write_error_return_code_is_reported() {
    let plc = MockS7::start();
    plc.set_fail_writes(true);
    let mut client = S7Client::connect("127.0.0.1", plc.port(), 0, 0).expect("connect");
    assert!(matches!(client.write_area(S7Area::Db, 1, 0, &[1, 2]), Err(S7Error::Plc { .. })));
}

#[test]
fn connect_to_closed_port_fails() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    assert!(S7Client::connect("127.0.0.1", port, 0, 0).is_err());
}

#[test]
fn connect_with_rack_and_slot_succeeds() {
    // The mock accepts any TSAP, so this only checks that non-zero rack/slot do not break the handshake.
    let plc = MockS7::start();
    assert!(S7Client::connect("127.0.0.1", plc.port(), 1, 2).is_ok());
}
