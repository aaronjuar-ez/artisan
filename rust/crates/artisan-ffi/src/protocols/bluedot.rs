use super::Codec;
use crate::{DeviceProtocolKind, DeviceReading};

#[derive(Default)]
pub(crate) struct BlueDotCodec {}

impl Codec for BlueDotCodec {
    fn kind(&self) -> DeviceProtocolKind {
        DeviceProtocolKind::BlueDot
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
