//! Maps the artisan-ble codecs onto the FFI types.
use crate::{BleMatch, BleServiceSpec, BleWrite, DeviceDescriptor, DeviceProtocolKind, DeviceReading};
use artisan_ble::{acaia, bluedot, colortrack, lebrew, santoker_r, Advertisement, BleDevice, Reading, ServiceSpec, Uuid, Write};

const ALL: [DeviceProtocolKind; 5] = [
    DeviceProtocolKind::AcaiaScale,
    DeviceProtocolKind::BlueDot,
    DeviceProtocolKind::ColorTrack,
    DeviceProtocolKind::SantokerR,
    DeviceProtocolKind::Lebrew,
];

fn services(kind: DeviceProtocolKind) -> &'static [ServiceSpec] {
    match kind {
        DeviceProtocolKind::AcaiaScale => acaia::SERVICES,
        DeviceProtocolKind::BlueDot => bluedot::SERVICES,
        DeviceProtocolKind::ColorTrack => colortrack::SERVICES,
        DeviceProtocolKind::SantokerR => santoker_r::SERVICES,
        DeviceProtocolKind::Lebrew => lebrew::SERVICES,
    }
}

fn display_name(kind: DeviceProtocolKind) -> &'static str {
    match kind {
        DeviceProtocolKind::AcaiaScale => "Acaia scale",
        DeviceProtocolKind::BlueDot => "BlueDOT thermometer",
        DeviceProtocolKind::ColorTrack => "ColorTrack",
        DeviceProtocolKind::SantokerR => "Santoker R",
        DeviceProtocolKind::Lebrew => "Lebrew RoastSee",
    }
}

pub(crate) fn uuid_string(u: &Uuid) -> String {
    u.hyphenated().to_string().to_ascii_uppercase()
}

/// Parses a UUID string; 4- and 8-digit short forms use the Bluetooth base UUID.
pub(crate) fn parse_uuid(s: &str) -> Option<Uuid> {
    let s = s.trim();
    let full = match s.len() {
        4 => format!("0000{s}-0000-1000-8000-00805F9B34FB"),
        8 => format!("{s}-0000-1000-8000-00805F9B34FB"),
        _ => s.to_string(),
    };
    Uuid::parse_str(&full).ok()
}

fn spec(s: &ServiceSpec) -> BleServiceSpec {
    BleServiceSpec {
        service_uuid: s.service.as_ref().map(uuid_string),
        name_prefixes: s.names.iter().map(|n| n.prefix.to_string()).collect(),
        notify_characteristics: s.notify.iter().map(uuid_string).collect(),
        write_characteristics: s.write.iter().map(uuid_string).collect(),
    }
}

pub(crate) fn supported_devices() -> Vec<DeviceDescriptor> {
    ALL.iter()
        .map(|&kind| DeviceDescriptor {
            kind,
            name: display_name(kind).to_string(),
            services: services(kind).iter().map(spec).collect(),
            provides_temperature: matches!(kind, DeviceProtocolKind::BlueDot | DeviceProtocolKind::SantokerR),
            provides_weight: kind == DeviceProtocolKind::AcaiaScale,
        })
        .collect()
}

pub(crate) fn match_ble_device(name: Option<&str>, service_uuids: &[String], manufacturer_keys: &[u16]) -> Option<BleMatch> {
    let uuids: Vec<Uuid> = service_uuids.iter().filter_map(|s| parse_uuid(s)).collect();
    let name = name.filter(|n| !n.is_empty());
    let ad = Advertisement { name, service_uuids: &uuids, manufacturer_keys };
    ALL.iter().find_map(|&kind| {
        artisan_ble::find_service(services(kind), &ad).map(|s| BleMatch { kind, service: spec(s) })
    })
}

fn write(w: Write) -> BleWrite {
    BleWrite { characteristic: uuid_string(&w.characteristic), data: w.data, with_response: w.with_response }
}

fn reading(r: Reading) -> Option<DeviceReading> {
    Some(match r {
        Reading::Weight { grams, stable } => DeviceReading::Weight { grams, stable },
        Reading::Battery(percent) => DeviceReading::Battery { percent },
        Reading::TareButton => DeviceReading::TareButton,
        Reading::Timer { seconds } => DeviceReading::Timer { seconds },
        Reading::BeanTemperature(celsius) => DeviceReading::BeanTemperature { celsius },
        Reading::EnvironmentTemperature(celsius) => DeviceReading::EnvironmentTemperature { celsius },
        Reading::ColorSample(value) => DeviceReading::Color { value },
        Reading::Lebrew(s) => DeviceReading::Color { value: s.agtron },
        Reading::Send(w) => DeviceReading::Send { write: write(w) },
    })
}

pub(crate) struct Codec {
    pub kind: DeviceProtocolKind,
    device: Box<dyn BleDevice + Send>,
}

impl Codec {
    pub fn new(kind: DeviceProtocolKind) -> Self {
        let device: Box<dyn BleDevice + Send> = match kind {
            // Report every weight (stable flag tells which are settled), 1 decimal like Artisan's default.
            DeviceProtocolKind::AcaiaScale => Box::new(acaia::AcaiaScale::new(false, 1)),
            DeviceProtocolKind::BlueDot => Box::new(bluedot::BlueDot::new()),
            DeviceProtocolKind::ColorTrack => Box::new(colortrack::ColorTrack::new()),
            DeviceProtocolKind::SantokerR => Box::new(santoker_r::SantokerR::new()),
            DeviceProtocolKind::Lebrew => Box::new(lebrew::Lebrew::new()),
        };
        Codec { kind, device }
    }

    pub fn bind_connection(&mut self, service: Option<&str>, name: Option<&str>) {
        self.device.bind_connection(service.and_then(parse_uuid), name)
    }

    pub fn on_connected(&mut self) -> Vec<BleWrite> {
        self.device.on_connected().into_iter().map(write).collect()
    }

    pub fn on_disconnected(&mut self) {
        self.device.on_disconnected()
    }

    pub fn feed(&mut self, characteristic: &str, data: &[u8]) -> Vec<DeviceReading> {
        let Some(c) = parse_uuid(characteristic) else { return Vec::new() };
        self.device.feed(c, data).into_iter().filter_map(reading).collect()
    }

    pub fn heartbeat_interval_s(&self) -> f64 {
        self.device.heartbeat_interval().map_or(0.0, |d| d.as_secs_f64())
    }

    pub fn heartbeat(&mut self) -> Vec<BleWrite> {
        self.device.heartbeat().into_iter().map(write).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_lists_all_devices_with_uuids() {
        let devices = supported_devices();
        assert_eq!(devices.len(), 5);
        let acaia = devices.iter().find(|d| d.kind == DeviceProtocolKind::AcaiaScale).unwrap();
        assert!(acaia.services.iter().any(|s| s.service_uuid.as_deref() == Some("49535343-FE7D-4AE5-8FA9-9FAFD205E455")));
        let bluedot = devices.iter().find(|d| d.kind == DeviceProtocolKind::BlueDot).unwrap();
        assert_eq!(bluedot.services[0].service_uuid, None);
        assert_eq!(bluedot.services[0].notify_characteristics, vec!["783F2991-23E0-4BDC-AC16-78601BD84B39".to_string()]);
    }

    #[test]
    fn matches_by_name_and_rejects_unknown() {
        let prefix = bluedot::SERVICES[0].names[0].prefix;
        let m = match_ble_device(Some(&format!("{prefix} 1234")), &[], &[]).unwrap();
        assert_eq!(m.kind, DeviceProtocolKind::BlueDot);
        assert!(match_ble_device(Some("Some headphones"), &[], &[]).is_none());
        assert!(match_ble_device(None, &[], &[]).is_none());
    }

    #[test]
    fn short_uuids_expand() {
        assert_eq!(
            uuid_string(&parse_uuid("1820").unwrap()),
            "00001820-0000-1000-8000-00805F9B34FB"
        );
        assert!(parse_uuid("not a uuid").is_none());
    }

    #[test]
    fn codecs_run_their_lifecycle_without_panicking() {
        for kind in ALL {
            let mut c = Codec::new(kind);
            let spec = &services(kind)[0];
            c.bind_connection(spec.service.map(|u| uuid_string(&u)).as_deref(), Some(spec.names[0].prefix));
            let _ = c.on_connected();
            let notify = uuid_string(&spec.notify[0]);
            let _ = c.feed(&notify, &[0xEF, 0xDD, 0x0C, 0x00]);
            let _ = c.feed("garbage", &[1, 2, 3]);
            let _ = c.heartbeat();
            c.on_disconnected();
        }
    }
}
