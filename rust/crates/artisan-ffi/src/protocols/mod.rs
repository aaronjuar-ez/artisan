//! Device protocol codecs (Acaia, BlueDOT, Kaleido). STUB: to be implemented.
use crate::{DeviceDescriptor, DeviceProtocolKind, DeviceReading};

mod acaia;
mod bluedot;
mod kaleido;

pub(crate) trait Codec: Send {
    fn kind(&self) -> DeviceProtocolKind;
    fn connect_messages(&mut self) -> Vec<Vec<u8>>;
    fn feed(&mut self, data: &[u8]) -> Vec<DeviceReading>;
    fn heartbeat_interval_s(&self) -> f64;
    fn heartbeat_messages(&mut self) -> Vec<Vec<u8>>;
}

pub(crate) fn supported_devices() -> Vec<DeviceDescriptor> {
    vec![]
}

pub(crate) fn match_ble_device(_name: &str, _service_uuids: &[String]) -> Option<DeviceProtocolKind> {
    None
}

pub(crate) fn codec_for(kind: DeviceProtocolKind) -> Box<dyn Codec> {
    match kind {
        DeviceProtocolKind::AcaiaScale => Box::new(acaia::AcaiaCodec::default()),
        DeviceProtocolKind::BlueDot => Box::new(bluedot::BlueDotCodec::default()),
        DeviceProtocolKind::Kaleido => Box::new(kaleido::KaleidoCodec::default()),
    }
}
