use super::Codec;
use crate::{DeviceProtocolKind, DeviceReading};

#[derive(Default)]
pub(crate) struct KaleidoCodec {}

impl Codec for KaleidoCodec {
    fn kind(&self) -> DeviceProtocolKind {
        DeviceProtocolKind::Kaleido
    }
    fn connect_messages(&mut self) -> Vec<Vec<u8>> {
        vec![]
    }
    fn feed(&mut self, _data: &[u8]) -> Vec<DeviceReading> {
        vec![]
    }
    fn heartbeat_interval_s(&self) -> f64 {
        0.0
    }
    fn heartbeat_messages(&mut self) -> Vec<Vec<u8>> {
        vec![]
    }
}
