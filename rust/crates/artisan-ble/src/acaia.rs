//! Acaia scale protocol (Lunar, Pearl, Pearl S, Pyxis, Cinco, Umbra, Cosmo, ...).
//!
//! Port of `artisanlib/acaia.py`. The codec is a byte-stream parser: feed every
//! notification into [`AcaiaScale::feed`] in order, and perform the returned writes.

use std::time::Duration;

use uuid::{uuid, Uuid};

use crate::{
    chunked_writes, float2float, py_round, BleDevice, NameSpec, Reading, ServiceSpec, StateAction,
    Write, DEFAULT_WRITE_CHUNK,
};

// ---- protocol constants -------------------------------------------------------

pub const HEADER1: u8 = 0xEF;
pub const HEADER2: u8 = 0xDD;
pub const HEARTBEAT_FREQUENCY: Duration = Duration::from_secs(5);
/// If set, relay scales (Cosmo, Umbra) are put into streaming mode.
pub const RELAY_STREAMING: bool = false;
/// If set, weights of scales with readability >= 1 g are rounded to 4 g steps.
pub const WEIGHT_ROUNDING: bool = false;

pub const UNIT_KG: u8 = 1;
pub const UNIT_G: u8 = 2;
pub const UNIT_OZ: u8 = 5;

/// Grams per ounce factor used by the scale when set to oz.
pub const OZ_TO_G: f64 = 28.3495;

/// ISP version reported by Cosmo 100 kg scales over serial.
pub const ISP_VERSION_CSMO_L: u8 = 35;
/// ISP version reported by Cosmo 10 kg scales over serial.
pub const ISP_VERSION_CSMO_S: u8 = 36;

pub type Color = (u8, u8, u8);
pub const BLACK: Color = (0, 0, 0);
pub const WHITE: Color = (255, 255, 255);
pub const RED: Color = (255, 0, 0);
pub const GREEN: Color = (0, 255, 0);
pub const BLUE: Color = (0, 0, 255);
pub const LIGHT_BLUE: Color = (0, 128, 255);
pub const MAGENTA: Color = (255, 0, 255);
pub const CYAN: Color = (0, 255, 255);
pub const ORANGE: Color = (255, 128, 0);
pub const BROWN: Color = (255, 60, 0);

/// Message types sent to the scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Msg {
    System = 0,
    Tare = 4,
    Settings = 6,
    Info = 7,
    Status = 8,
    Identify = 11,
    Event = 12,
    Timer = 13,
    Led = 53,
}

/// Command ids received from the scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Cmd {
    SystemSa = 0,
    InfoA = 7,
    StatusA = 8,
    EventSa = 12,
}

/// Event types received in `EVENT_SA` messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Event {
    System = 0,
    Weight = 5,
    Battery = 6,
    Timer = 7,
    Key = 8,
    Setting = 9,
    Ack = 11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LedCmd {
    Off = 0,
    Effect = 1,
    On = 2,
    ToggleDefaultEffect = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LedEffect {
    Halo = 1,
    WipeOff = 2,
    Breathe = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Key {
    Tare = 0,
    Start = 8,
    Reset = 9,
    Stop = 10,
    Double = 15,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Factor {
    Ten = 1,
    Hundred = 2,
    Thousand = 3,
    TenThousand = 4,
}

/// Scale protocol class; determines message layout and weight units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ScaleClass {
    /// Pearl/Lunar legacy: messages split between several payloads.
    Legacy = 1,
    /// Lunar 2021, Pearl, Pearl S, Cinco, Pyxis: weight unit taken from STATUS byte 2.
    Modern = 2,
    /// Relay scales without display (Umbra, Cosmo, Pyxis Black): always grams.
    Relay = 3,
}

/// Auto off/sleep setting reported by relay scales.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoOffTimer {
    SleepOff,
    Sleep1Min,
    Sleep5Min,
    Sleep15Min,
    Sleep30Min,
    Off5Min,
    Off10Min,
    Off30Min,
}

// ---- GATT tables --------------------------------------------------------------

pub const LEGACY_SERVICE: Uuid = uuid!("00001820-0000-1000-8000-00805f9b34fb");
pub const LEGACY_NOTIFY: Uuid = uuid!("00002a80-0000-1000-8000-00805f9b34fb");
pub const LEGACY_WRITE: Uuid = uuid!("00002a80-0000-1000-8000-00805f9b34fb");

pub const MODERN_SERVICE: Uuid = uuid!("49535343-FE7D-4AE5-8FA9-9FAFD205E455");
pub const MODERN_NOTIFY: Uuid = uuid!("49535343-1E4D-4BD9-BA61-23C647249616");
pub const MODERN_WRITE: Uuid = uuid!("49535343-8841-43F4-A8D4-ECBE34729BB3");

pub const RELAY_SERVICE: Uuid = uuid!("0000fe40-cc7a-482a-984a-7f2ed5b3e58f");
pub const RELAY_NOTIFY: Uuid = uuid!("0000fe42-8e22-4541-9d4c-21edae82ed19");
/// Write without response.
pub const RELAY_WRITE: Uuid = uuid!("0000fe41-8e22-4541-9d4c-21edae82ed19");

/// Manufacturer data key advertised by development Cosmo scales.
pub const COSMO_DEV_MANUFACTURER_KEY: u16 = 34049;

/// Discovery table. Order matters: the first matching service wins (relay before modern before legacy).
pub static SERVICES: &[ServiceSpec] = &[
    ServiceSpec {
        service: Some(RELAY_SERVICE),
        names: &[
            NameSpec {
                prefix: "COSMO-100",
                manufacturer_key: Some(COSMO_DEV_MANUFACTURER_KEY),
            },
            NameSpec {
                prefix: "COSMO-10",
                manufacturer_key: Some(COSMO_DEV_MANUFACTURER_KEY),
            },
            NameSpec {
                prefix: "UMBRA",
                manufacturer_key: None,
            },
            NameSpec {
                prefix: "ACAIAS-P",
                manufacturer_key: None,
            },
        ],
        notify: &[RELAY_NOTIFY],
        write: &[RELAY_WRITE],
    },
    ServiceSpec {
        service: Some(MODERN_SERVICE),
        names: &[
            NameSpec {
                prefix: "PEARL-",
                manufacturer_key: None,
            },
            NameSpec {
                prefix: "PEARLS",
                manufacturer_key: None,
            },
            NameSpec {
                prefix: "LUNAR-",
                manufacturer_key: None,
            },
            NameSpec {
                prefix: "PYXIS",
                manufacturer_key: None,
            },
            NameSpec {
                prefix: "CINCO",
                manufacturer_key: None,
            },
            NameSpec {
                prefix: "COSMO-100",
                manufacturer_key: None,
            },
            NameSpec {
                prefix: "COSMO-10",
                manufacturer_key: None,
            },
        ],
        notify: &[MODERN_NOTIFY],
        write: &[MODERN_WRITE],
    },
    ServiceSpec {
        service: Some(LEGACY_SERVICE),
        names: &[
            NameSpec {
                prefix: "PROCHBT",
                manufacturer_key: None,
            }, // Pearl (legacy)
            NameSpec {
                prefix: "ACAIA",
                manufacturer_key: None,
            }, // Lunar (legacy)
        ],
        notify: &[LEGACY_NOTIFY],
        write: &[LEGACY_WRITE],
    },
];

/// Name prefix to product name, in the order used for scanning (`ACAIA_SCALE_NAMES`).
pub static SCALE_NAMES: &[(&str, &str)] = &[
    ("ACAIAS-P", "Pyxis"),
    ("ACAIA", "Lunar"),
    ("LUNAR-", "Lunar"),
    ("PROCHBT", "Pearl"),
    ("PEARLS", "Pearl S"),
    ("PEARL-", "Pearl"),
    ("CINCO", "Cinco"),
    ("PYXIS", "Pyxis"),
    ("UMBRA", "Umbra"),
    ("COSMO-10", "Cosmo"),
    ("COSMO-100", "Cosmo"),
];

/// Returns the product name for an advertised local name, as `AcaiaBluetooth.scan` does.
pub fn product_name(local_name: &str) -> Option<&'static str> {
    SCALE_NAMES
        .iter()
        .find(|(prefix, _)| local_name.starts_with(prefix))
        .map(|(_, product)| *product)
}

// ---- framing helpers ----------------------------------------------------------

/// Acaia checksum: two byte sums over the even and odd positions of `payload`.
pub fn crc(payload: &[u8]) -> [u8; 2] {
    let mut c1: u8 = 0;
    let mut c2: u8 = 0;
    for (i, b) in payload.iter().enumerate() {
        if i % 2 == 0 {
            c1 = c1.wrapping_add(*b);
        } else {
            c2 = c2.wrapping_add(*b);
        }
    }
    [c1, c2]
}

/// Builds a complete message: header, type, payload and CRC over the payload.
pub fn message(tp: u8, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(payload.len() + 5);
    m.push(HEADER1);
    m.push(HEADER2);
    m.push(tp);
    m.extend_from_slice(payload);
    m.extend_from_slice(&crc(payload));
    m
}

/// Decodes a timer value `[minutes, seconds, deciseconds]` into seconds.
pub fn decode_time(p: &[u8]) -> f64 {
    (p[0] as f64 * 60.0 + p[1] as f64) + p[2] as f64 / 10.0
}

/// Colour payload for the LED commands: `[cmd, value, r, g, b, param]`.
pub fn led_payload(cmd: LedCmd, color: Color, value: u8, param: u8) -> [u8; 6] {
    [cmd as u8, value, color.0, color.1, color.2, param]
}

// ---- the scale codec ----------------------------------------------------------

/// Acaia scale codec. Configure with [`BleDevice::bind_connection`] before connecting.
#[derive(Debug, Clone)]
pub struct AcaiaScale {
    stable_only: bool,
    decimals: u32,

    service: Option<Uuid>,
    device_name: Option<String>,

    buffer: Vec<u8>,
    out: Vec<Reading>,

    heartbeat: Option<Duration>,
    scale_class: ScaleClass,

    id_sent: bool,
    info_msg_received: bool,
    device_identified: bool,
    fast_notifications_sent: bool,
    slow_notifications_sent: bool,

    stable_weight: Option<f64>,
    battery: Option<u8>,
    isp_version: Option<u8>,
    firmware: Option<(u8, u8, u8)>,
    unit: u8,
    max_weight: f64,
    readability: f64,
    repeatability: f64,
    auto_off_timer: AutoOffTimer,
    has_leds: bool,
}

impl AcaiaScale {
    /// `stable_only`: only stable weights are reported. `decimals`: decimals of reported weights.
    pub fn new(stable_only: bool, decimals: u32) -> Self {
        Self {
            stable_only,
            decimals,
            service: None,
            device_name: None,
            buffer: Vec::new(),
            out: Vec::new(),
            heartbeat: Some(HEARTBEAT_FREQUENCY),
            scale_class: ScaleClass::Modern,
            id_sent: false,
            info_msg_received: false,
            device_identified: false,
            fast_notifications_sent: false,
            slow_notifications_sent: false,
            stable_weight: None,
            battery: None,
            isp_version: None,
            firmware: None,
            unit: UNIT_G,
            max_weight: 0.0,
            readability: 0.0,
            repeatability: 0.0,
            auto_off_timer: AutoOffTimer::SleepOff,
            has_leds: false,
        }
    }

    pub fn scale_class(&self) -> ScaleClass {
        self.scale_class
    }
    pub fn battery(&self) -> Option<u8> {
        self.battery
    }
    pub fn stable_weight(&self) -> Option<f64> {
        self.stable_weight
    }
    pub fn unit(&self) -> u8 {
        self.unit
    }
    pub fn firmware(&self) -> Option<(u8, u8, u8)> {
        self.firmware
    }
    pub fn isp_version(&self) -> Option<u8> {
        self.isp_version
    }
    pub fn auto_off_timer(&self) -> AutoOffTimer {
        self.auto_off_timer
    }
    pub fn has_leds(&self) -> bool {
        self.has_leds
    }
    pub fn max_weight(&self) -> f64 {
        self.max_weight
    }
    pub fn readability(&self) -> f64 {
        self.readability
    }
    /// Mirrors the Python `get_repeatability`, which returns `readability` (a bug in the source).
    #[allow(clippy::misnamed_getters)]
    pub fn repeatability(&self) -> f64 {
        self.readability
    }

    /// Current heartbeat interval (`None` when disabled by the scale class).
    pub fn heartbeat_frequency(&self) -> Option<Duration> {
        self.heartbeat
    }

    // -- reset and identification

    fn reset_parser(&mut self) {
        self.buffer.clear();
        self.id_sent = false;
        self.info_msg_received = false;
        self.device_identified = false;
        self.fast_notifications_sent = false;
        self.slow_notifications_sent = false;
        self.stable_weight = None;
        self.battery = None;
        self.isp_version = None;
        self.firmware = None;
        self.unit = UNIT_G;
        self.max_weight = 0.0;
        self.readability = 0.0;
        self.repeatability = 0.0;
    }

    /// Configures the scale from the matched BLE service and advertised name
    /// (`identify_ble_device`).
    fn identify_ble_device(&mut self) {
        if !self.device_identified {
            self.has_leds = false;
            let name = self.device_name.clone();
            match self.service {
                Some(s) if s == LEGACY_SERVICE => {
                    self.scale_class = ScaleClass::Legacy;
                    self.heartbeat = Some(HEARTBEAT_FREQUENCY);
                    if name.is_some() {
                        self.max_weight = 2000.0;
                        self.readability = 0.1;
                        self.repeatability = 0.1;
                    }
                }
                Some(s) if s == RELAY_SERVICE => {
                    self.scale_class = ScaleClass::Relay;
                    self.heartbeat = None;
                    if let Some(n) = name {
                        if n.starts_with("UMBRA") {
                            self.max_weight = 1000.0;
                            self.readability = 0.1;
                            self.repeatability = 0.1;
                        } else if n.starts_with("COSMO-100") {
                            self.max_weight = 100_000.0;
                            self.readability = 1.0;
                            self.repeatability = 20.0;
                            self.has_leds = true;
                        } else if n.starts_with("COSMO-10") {
                            self.max_weight = 10_000.0;
                            self.readability = 0.1;
                            self.repeatability = 1.0;
                            self.has_leds = true;
                        } else if n.starts_with("ACAIAS-P") {
                            self.max_weight = 500.0;
                            self.readability = 0.01;
                            self.repeatability = 0.01;
                            self.has_leds = false;
                        } else {
                            self.max_weight = 1000.0;
                            self.readability = 0.1;
                            self.repeatability = 0.1;
                        }
                        self.fast_notifications();
                        self.fast_notifications_sent = false;
                    }
                }
                Some(s) if s == MODERN_SERVICE => {
                    self.scale_class = ScaleClass::Modern;
                    // Newer scales may drop the ID event; keep the heartbeat for them.
                    self.heartbeat = Some(HEARTBEAT_FREQUENCY);
                    if let Some(n) = name {
                        if n.starts_with("PYXIS") || n.starts_with("CINCO") {
                            self.max_weight = 500.0;
                            self.readability = 0.01;
                            self.repeatability = 0.01;
                        } else if n.starts_with("PEARL-") || n.starts_with("LUNAR-") {
                            self.max_weight = 2000.0;
                            self.readability = 0.1;
                            self.repeatability = 0.1;
                        } else if n.starts_with("COSMO-100") {
                            self.max_weight = 100_000.0;
                            self.readability = 1.0;
                            self.repeatability = 20.0;
                            self.has_leds = true;
                            self.scale_class = ScaleClass::Relay;
                            self.heartbeat = None;
                            self.fast_notifications();
                            self.fast_notifications_sent = false;
                        } else if n.starts_with("COSMO-10") {
                            self.max_weight = 10_000.0;
                            self.readability = 0.1;
                            self.repeatability = 1.0;
                            self.has_leds = true;
                            self.scale_class = ScaleClass::Relay;
                            self.heartbeat = None;
                            self.fast_notifications();
                            self.fast_notifications_sent = false;
                        } else {
                            self.max_weight = 3000.0;
                            self.readability = 0.1;
                            self.repeatability = 0.1;
                        }
                    }
                }
                _ => {}
            }
        }
        self.device_identified = true;
    }

    /// Configures from the ISP version reported over serial (`identify_device`).
    pub fn identify_serial_device(&mut self) {
        if !self.device_identified {
            if self.isp_version == Some(ISP_VERSION_CSMO_L) {
                self.max_weight = 100_000.0;
                self.readability = 1.0;
                self.repeatability = 20.0;
                self.has_leds = true;
            } else {
                // fallback to COSMO-10
                self.max_weight = 10_000.0;
                self.readability = 0.1;
                self.repeatability = 1.0;
                self.has_leds = true;
            }
            self.scale_class = ScaleClass::Relay;
            self.heartbeat = None;
        }
        self.device_identified = true;
    }

    // -- output queue

    fn take_writes(&mut self) -> Vec<Write> {
        std::mem::take(&mut self.out)
            .into_iter()
            .filter_map(|r| match r {
                Reading::Send(w) => Some(w),
                _ => None,
            })
            .collect()
    }

    fn write_char(&self) -> Option<Uuid> {
        let service = self.service?;
        SERVICES
            .iter()
            .find(|s| s.service == Some(service))
            .and_then(|s| s.write.first().copied())
    }

    fn send_message(&mut self, tp: u8, payload: &[u8]) {
        if let Some(ch) = self.write_char() {
            for w in chunked_writes(ch, &message(tp, payload), DEFAULT_WRITE_CHUNK) {
                self.out.push(Reading::Send(w));
            }
        }
    }

    fn send_event(&mut self, payload: &[u8]) {
        let mut p = Vec::with_capacity(payload.len() + 1);
        p.push((payload.len() + 1) as u8);
        p.extend_from_slice(payload);
        self.send_message(Msg::Event as u8, &p);
    }

    // -- commands

    pub fn send_id(&mut self) {
        self.id_sent = true;
        self.send_message(Msg::Identify as u8, &[0x2d; 15]);
    }

    pub fn fast_notifications(&mut self) {
        // weight id 0, argument 1 (fast)
        self.send_event(&[0, 1]);
        self.fast_notifications_sent = true;
    }

    pub fn slow_notifications(&mut self) {
        if self.scale_class == ScaleClass::Relay && !RELAY_STREAMING {
            self.send_event(&[0, 0]);
        } else {
            self.send_event(&[0, 3]);
        }
        self.slow_notifications_sent = true;
    }

    pub fn streaming_notifications(&mut self) -> Vec<Write> {
        self.send_event(&[0, 1]);
        self.take_writes()
    }

    pub fn changes_notifications(&mut self) -> Vec<Write> {
        self.send_event(&[0, 0]);
        self.take_writes()
    }

    pub fn tare(&mut self) -> Vec<Write> {
        self.send_message(Msg::Tare as u8, &[0]);
        self.take_writes()
    }

    pub fn stop(&mut self) -> Vec<Write> {
        self.send_message(Msg::System as u8, &[0, 0]);
        self.take_writes()
    }

    pub fn get_settings(&mut self) -> Vec<Write> {
        self.send_message(Msg::Settings as u8, &[0; 16]);
        self.take_writes()
    }

    pub fn start_timer(&mut self) -> Vec<Write> {
        self.send_message(Msg::Timer as u8, &[0, 0]);
        self.take_writes()
    }

    pub fn stop_timer(&mut self) -> Vec<Write> {
        self.send_message(Msg::Timer as u8, &[0, 2]);
        self.take_writes()
    }

    pub fn reset_timer(&mut self) -> Vec<Write> {
        self.send_message(Msg::Timer as u8, &[0, 1]);
        self.take_writes()
    }

    fn send_led(&mut self, payload: &[u8]) {
        if self.has_leds {
            self.send_message(Msg::Led as u8, payload);
        }
    }

    fn leds_effect(&mut self, effect: LedEffect, color: Color, param: u8) {
        self.send_led(&led_payload(LedCmd::Effect, color, effect as u8, param));
    }

    /// Maps a state action to LED feedback (`send_signal`).
    pub fn signal(&mut self, action: StateAction) -> Vec<Write> {
        use LedCmd::{Off, On, ToggleDefaultEffect};
        match action {
            StateAction::Disconnected => {
                self.leds_effect(LedEffect::WipeOff, MAGENTA, 0);
                self.send_led(&led_payload(ToggleDefaultEffect, BLACK, 1, 0));
            }
            StateAction::Connected => {
                self.send_led(&led_payload(ToggleDefaultEffect, BLACK, 0, 0));
                self.leds_effect(LedEffect::Halo, CYAN, 0);
            }
            StateAction::Released => self.leds_effect(LedEffect::Breathe, WHITE, 0),
            StateAction::AssignedGreen => self.leds_effect(LedEffect::Breathe, GREEN, 0),
            StateAction::AssignedRoasted => self.leds_effect(LedEffect::Breathe, BROWN, 0),
            StateAction::ZoneEnter => self.leds_effect(LedEffect::Halo, LIGHT_BLUE, 1),
            StateAction::ZoneExit => self.leds_effect(LedEffect::WipeOff, LIGHT_BLUE, 0),
            StateAction::SwapEnter => self.send_led(&led_payload(On, ORANGE, 0, 0)),
            StateAction::SwapExit => self.send_led(&led_payload(Off, BLACK, 0, 0)),
            StateAction::TargetEnter => self.send_led(&led_payload(On, BLUE, 0, 0)),
            StateAction::TargetExit => self.send_led(&led_payload(Off, BLACK, 0, 0)),
            StateAction::OkEnter => self.send_led(&led_payload(On, GREEN, 0, 0)),
            StateAction::OkExit => self.leds_effect(LedEffect::WipeOff, GREEN, 0),
            StateAction::CancelEnter => self.send_led(&led_payload(On, RED, 0, 0)),
            StateAction::CancelExit | StateAction::Interrupted => {
                self.leds_effect(LedEffect::WipeOff, RED, 0)
            }
            StateAction::ComponentChanged | StateAction::Tare => {
                self.leds_effect(LedEffect::Breathe, ORANGE, 0)
            }
        }
        self.take_writes()
    }

    // -- decoding

    /// Decodes the 6-byte weight payload `[w0,w1,w2,w3, factor, flags]`.
    /// Returns `(None, false)` if the payload is too short.
    pub fn decode_weight(&self, p: &[u8]) -> (Option<f64>, bool) {
        if p.len() < 6 {
            return (None, false);
        }
        let raw = (p[3] as u32) << 24 | (p[2] as u32) << 16 | (p[1] as u32) << 8 | p[0] as u32;
        let mut value = raw as f64;
        match p[4] {
            1 => value /= 10.0,
            2 => value /= 100.0,
            3 => value /= 1000.0,
            4 => value /= 10000.0,
            _ => {}
        }
        if self.scale_class != ScaleClass::Relay {
            // relay scales always report grams
            if self.unit == UNIT_KG {
                value *= 1000.0;
            } else if self.unit == UNIT_OZ {
                value *= OZ_TO_G;
            }
        }
        let stable = (p[5] & 0x01) != 0x01;
        if (p[5] & 0x02) == 0x02 {
            value *= -1.0;
        }
        (Some(value), stable)
    }

    fn update_weight(&mut self, value: Option<f64>, stable: bool) {
        let Some(mut value) = value else { return };
        if self.stable_only && !stable {
            return;
        }
        if WEIGHT_ROUNDING && self.repeatability >= 1.0 {
            value = py_round(value / 4.0) * 4.0;
        }
        let rounded = float2float(value, self.decimals);
        if stable && Some(rounded) != self.stable_weight {
            self.out.push(Reading::Weight {
                grams: rounded,
                stable: true,
            });
            self.stable_weight = Some(rounded);
        } else if !stable {
            self.out.push(Reading::Weight {
                grams: rounded,
                stable: false,
            });
            // non-stable weights invalidate the last stable weight
            self.stable_weight = None;
        }
    }

    /// Returns consumed length (6) or -1.
    fn parse_weight_event(&mut self, p: &[u8]) -> i64 {
        if p.len() < 6 {
            return -1;
        }
        let (w, stable) = self.decode_weight(p);
        self.update_weight(w, stable);
        6
    }

    /// Returns consumed length (1) or -1.
    pub fn parse_battery_event(&mut self, p: &[u8]) -> i64 {
        if p.is_empty() {
            return -1;
        }
        let b = p[0];
        if b <= 100 {
            self.battery = Some(b);
            self.out.push(Reading::Battery(b));
        }
        1
    }

    fn parse_timer_event(&mut self, p: &[u8]) -> i64 {
        if p.len() < 3 {
            return -1;
        }
        self.out.push(Reading::Timer {
            seconds: decode_time(p),
        });
        3
    }

    /// Extra weight/time data after a key or ACK event. Decoded but not reported (as in Artisan).
    fn parse_extra_weight_time_data(&self, p: &[u8]) -> i64 {
        if p.len() > 1 {
            1
        } else {
            0
        }
    }

    fn parse_ack_event(&mut self, p: &[u8]) -> i64 {
        if p.len() < 2 {
            return -1;
        }
        let extra = self.parse_extra_weight_time_data(&p[1..]);
        2 + extra
    }

    fn parse_key_event(&mut self, p: &[u8]) -> i64 {
        if p.is_empty() {
            return -1;
        }
        if p[0] == Key::Tare as u8 {
            self.out.push(Reading::TareButton);
        }
        let extra = self.parse_extra_weight_time_data(&p[1..]);
        1 + extra
    }

    /// Parses one event element starting at its length byte. Returns the consumed count
    /// minus one (as the Python `parse_scale_event`), or -1 on error.
    fn parse_scale_event(&mut self, p: &[u8]) -> i64 {
        if p.len() <= 1 {
            return -1;
        }
        let event = p[1];
        let body = &p[2..];
        let val: i64 = match event {
            x if x == Event::Weight as u8 => {
                let v = self.parse_weight_event(body);
                if self.fast_notifications_sent
                    && !self.slow_notifications_sent
                    && self.stable_weight.is_some()
                {
                    // slow down after the first stable weight
                    self.slow_notifications();
                }
                v
            }
            x if x == Event::Battery as u8 => self.parse_battery_event(body),
            x if x == Event::Setting as u8 => -1, // not handled; stops parsing (as in Artisan)
            x if x == Event::Timer as u8 => self.parse_timer_event(body),
            x if x == Event::Ack as u8 => self.parse_ack_event(body),
            x if x == Event::Key as u8 => self.parse_key_event(body),
            _ => return -1,
        };
        if val < 0 {
            -1
        } else {
            val + 1
        }
    }

    fn parse_scale_events(&mut self, data: &[u8]) {
        let mut p = data;
        while !p.is_empty() {
            let pos = self.parse_scale_event(p);
            if pos < 0 {
                break;
            }
            let skip = pos as usize + 1;
            p = if skip <= p.len() { &p[skip..] } else { &[] };
        }
    }

    fn parse_info(&mut self, data: &[u8]) {
        if data.len() > 2 {
            self.isp_version = Some(data[2]);
        }
        if data.len() > 5 {
            self.firmware = Some((data[3], data[4], data[5]));
        }
    }

    fn parse_status(&mut self, data: &[u8]) {
        // byte 1: battery level (7 bits)
        if data.len() > 1 {
            let level = data[1] & 0x7F;
            self.battery = Some(level);
            self.out.push(Reading::Battery(level));
        }
        // byte 2: relay auto-off setting, or display unit (7 bits)
        if data.len() > 2 {
            if self.scale_class == ScaleClass::Relay {
                let setting = match data[2] {
                    0 => Some(AutoOffTimer::SleepOff),
                    1 => Some(AutoOffTimer::Sleep5Min),
                    2 => Some(AutoOffTimer::Sleep15Min),
                    3 => Some(AutoOffTimer::Sleep30Min),
                    4 => Some(AutoOffTimer::Off5Min),
                    5 => Some(AutoOffTimer::Off10Min),
                    6 => Some(AutoOffTimer::Off30Min),
                    7 => Some(AutoOffTimer::Sleep1Min),
                    _ => None,
                };
                if let Some(s) = setting {
                    self.auto_off_timer = s;
                }
            } else {
                self.unit = data[2] & 0x7F;
            }
        }
    }

    /// Handles one complete, CRC-checked message (`data` includes its length byte).
    fn parse_data(&mut self, cmd: u8, data: &[u8]) {
        if cmd == Cmd::InfoA as u8 {
            self.parse_info(data);
            self.info_msg_received = true;
            if !self.id_sent {
                self.send_id();
            }
        } else if cmd == Cmd::StatusA as u8 && self.info_msg_received {
            self.parse_status(data);
            self.identify_serial_device();
        } else if cmd == Cmd::EventSa as u8 {
            self.parse_scale_events(data);
        }
        if self.id_sent && (!self.fast_notifications_sent || !self.slow_notifications_sent) {
            // some scales ignore earlier notification settings, so repeat until the first weight arrives
            self.fast_notifications();
        }
    }

    /// Splits the byte stream into messages and decodes each one. Mirrors `read_msg`:
    /// bytes before a header are discarded, and an invalid frame is skipped.
    fn parse_buffer(&mut self) {
        loop {
            let Some(p) = self.buffer.iter().position(|&b| b == HEADER1) else {
                self.buffer.clear();
                return;
            };
            if self.buffer.len() < p + 2 {
                self.buffer.drain(..p);
                return;
            }
            if self.buffer[p + 1] != HEADER2 {
                self.buffer.drain(..p + 2);
                continue;
            }
            if self.buffer.len() < p + 3 {
                self.buffer.drain(..p);
                return;
            }
            let cmd = self.buffer[p + 2];
            if !matches!(cmd, 0 | 7 | 8 | 12) {
                self.buffer.drain(..p + 3);
                continue;
            }
            if self.buffer.len() < p + 4 {
                self.buffer.drain(..p);
                return;
            }
            let dl = self.buffer[p + 3] as usize;
            if dl == 0 {
                // invalid length (Python raises on readexactly(-1))
                self.buffer.drain(..p + 4);
                continue;
            }
            let end = p + 5 + dl;
            if self.buffer.len() < end {
                self.buffer.drain(..p);
                return;
            }
            let data = self.buffer[p + 3..p + 3 + dl].to_vec();
            let received = [self.buffer[p + 3 + dl], self.buffer[p + 4 + dl]];
            self.buffer.drain(..end);
            if received == crc(&data) {
                self.parse_data(cmd, &data);
            }
        }
    }

    /// Feeds raw notification bytes. Messages may span several notifications.
    pub fn feed_bytes(&mut self, data: &[u8]) -> Vec<Reading> {
        self.buffer.extend_from_slice(data);
        self.parse_buffer();
        std::mem::take(&mut self.out)
    }
}

impl BleDevice for AcaiaScale {
    fn services(&self) -> &[ServiceSpec] {
        SERVICES
    }

    fn bind_connection(&mut self, service: Option<Uuid>, device_name: Option<&str>) {
        self.service = service;
        self.device_name = device_name.map(str::to_owned);
    }

    fn on_connected(&mut self) -> Vec<Write> {
        self.reset_parser();
        self.identify_ble_device();
        self.take_writes()
    }

    fn feed(&mut self, _characteristic: Uuid, data: &[u8]) -> Vec<Reading> {
        self.feed_bytes(data)
    }

    fn heartbeat_interval(&self) -> Option<Duration> {
        self.heartbeat
    }

    fn heartbeat(&mut self) -> Vec<Write> {
        self.send_message(Msg::System as u8, &[0x02, 0x00]);
        self.take_writes()
    }
}

#[cfg(test)]
mod tests {
    //! Ports of `test/unitary/artisanlib/test_acaia.py` (same inputs and expected outputs),
    //! plus behavioural tests of framing, handshake and the device tables.

    use super::*;

    fn scale() -> AcaiaScale {
        AcaiaScale::new(false, 1)
    }

    /// Builds a frame as a scale sends it: header, command, length byte, body, CRC over the length-prefixed data.
    fn frame(cmd: u8, body: &[u8]) -> Vec<u8> {
        let dl = (body.len() + 1) as u8;
        let mut data = vec![dl];
        data.extend_from_slice(body);
        let mut f = vec![HEADER1, HEADER2, cmd];
        f.extend_from_slice(&data);
        f.extend_from_slice(&crc(&data));
        f
    }

    fn weight_element(w: u32, factor: u8, flags: u8) -> Vec<u8> {
        let b = w.to_le_bytes();
        vec![b[0], b[1], b[2], b[3], factor, flags]
    }

    // ---- ports of test_acaia.py ----

    #[test]
    fn scale_class_enum() {
        assert_eq!(ScaleClass::Legacy as u8, 1);
        assert_eq!(ScaleClass::Modern as u8, 2);
        assert_eq!(ScaleClass::Relay as u8, 3);
    }

    #[test]
    fn unit_enum() {
        assert_eq!(UNIT_KG, 1);
        assert_eq!(UNIT_G, 2);
        assert_eq!(UNIT_OZ, 5);
    }

    #[test]
    fn msg_enum() {
        assert_eq!(Msg::System as u8, 0);
        assert_eq!(Msg::Tare as u8, 4);
        assert_eq!(Msg::Settings as u8, 6);
        assert_eq!(Msg::Info as u8, 7);
        assert_eq!(Msg::Status as u8, 8);
        assert_eq!(Msg::Identify as u8, 11);
        assert_eq!(Msg::Event as u8, 12);
        assert_eq!(Msg::Timer as u8, 13);
    }

    #[test]
    fn cmd_enum() {
        assert_eq!(Cmd::SystemSa as u8, 0);
        assert_eq!(Cmd::InfoA as u8, 7);
        assert_eq!(Cmd::StatusA as u8, 8);
        assert_eq!(Cmd::EventSa as u8, 12);
    }

    #[test]
    fn event_enum() {
        assert_eq!(Event::System as u8, 0);
        assert_eq!(Event::Weight as u8, 5);
        assert_eq!(Event::Battery as u8, 6);
        assert_eq!(Event::Timer as u8, 7);
        assert_eq!(Event::Key as u8, 8);
        assert_eq!(Event::Setting as u8, 9);
        assert_eq!(Event::Ack as u8, 11);
    }

    #[test]
    fn legacy_uuids() {
        assert_eq!(
            LEGACY_SERVICE,
            Uuid::parse_str("00001820-0000-1000-8000-00805f9b34fb").unwrap()
        );
        assert_eq!(
            LEGACY_NOTIFY,
            Uuid::parse_str("00002a80-0000-1000-8000-00805f9b34fb").unwrap()
        );
        assert_eq!(LEGACY_WRITE, LEGACY_NOTIFY);
    }

    #[test]
    fn modern_uuids() {
        assert_eq!(
            MODERN_SERVICE,
            Uuid::parse_str("49535343-FE7D-4AE5-8FA9-9FAFD205E455").unwrap()
        );
        assert_eq!(
            MODERN_NOTIFY,
            Uuid::parse_str("49535343-1E4D-4BD9-BA61-23C647249616").unwrap()
        );
        assert_eq!(
            MODERN_WRITE,
            Uuid::parse_str("49535343-8841-43F4-A8D4-ECBE34729BB3").unwrap()
        );
    }

    #[test]
    fn relay_uuids() {
        assert_eq!(
            RELAY_SERVICE,
            Uuid::parse_str("0000fe40-cc7a-482a-984a-7f2ed5b3e58f").unwrap()
        );
        assert_eq!(
            RELAY_NOTIFY,
            Uuid::parse_str("0000fe42-8e22-4541-9d4c-21edae82ed19").unwrap()
        );
        assert_eq!(
            RELAY_WRITE,
            Uuid::parse_str("0000fe41-8e22-4541-9d4c-21edae82ed19").unwrap()
        );
    }

    #[test]
    fn scale_names_table() {
        assert!(!SCALE_NAMES.is_empty());
        for (prefix, product) in SCALE_NAMES {
            assert!(!prefix.is_empty());
            assert!(!product.is_empty());
        }
        assert_eq!(product_name("LUNAR-1234"), Some("Lunar"));
        assert_eq!(product_name("ACAIAS-P123"), Some("Pyxis"));
        assert_eq!(product_name("COSMO-100X"), Some("Cosmo"));
        assert_eq!(product_name("unknown"), None);
    }

    #[test]
    fn crc_algorithm() {
        let r = crc(b"\x07\x02\x14\x02");
        assert_eq!(r[0], 0x07u8.wrapping_add(0x14));
        assert_eq!(r[1], 0x02u8.wrapping_add(0x02));
        assert_eq!(crc(&[0x01, 0x02, 0x03, 0x04, 0x05]), [0x09, 0x06]);
        assert_eq!(crc(b""), [0x00, 0x00]);
        assert_eq!(crc(&[0xff]), [0xff, 0x00]);
    }

    #[test]
    fn time_decoding() {
        assert_eq!(decode_time(&[0x01, 0x1e, 0x05]), 90.5);
        assert_eq!(decode_time(&[0, 0, 0]), 0.0);
        assert_eq!(decode_time(&[0, 0, 9]), 0.9);
        assert_eq!(decode_time(&[2, 15, 3]), (2.0 * 60.0) + 15.0 + (3.0 / 10.0));
    }

    #[test]
    fn decode_weight_method() {
        let mut s = scale();
        s.scale_class = ScaleClass::Modern;
        s.unit = UNIT_G;
        assert_eq!(
            s.decode_weight(b"\xe8\x03\x00\x00\x01\x00"),
            (Some(100.0), true)
        );
        assert_eq!(s.decode_weight(b"\xe8\x03\x00\x00\x02\x00").0, Some(10.0));
        assert_eq!(s.decode_weight(b"\xe8\x03\x00\x00\x01\x02").0, Some(-100.0));
        assert!(!s.decode_weight(b"\xe8\x03\x00\x00\x01\x01").1);
        assert_eq!(s.decode_weight(b"\x00\x00\x03"), (None, false));
    }

    #[test]
    fn message_construction() {
        let m = message(0x07, &[0x02, 0x14, 0x02]);
        assert_eq!(m.len(), 8);
        assert_eq!(m[0], HEADER1);
        assert_eq!(m[1], HEADER2);
        assert_eq!(m[2], 0x07);
        assert_eq!(&m[3..6], &[0x02, 0x14, 0x02]);
        assert_eq!(&m[6..], &crc(&[0x02, 0x14, 0x02]));
        let empty = message(0x08, b"");
        assert_eq!(empty.len(), 5);
        assert_eq!(&empty[3..], &crc(b""));
    }

    #[test]
    fn battery_event_parsing() {
        let mut s = scale();
        assert_eq!(s.parse_battery_event(b"\x4b"), 1);
        assert_eq!(s.battery(), Some(75));
        assert_eq!(s.parse_battery_event(b"\x64"), 1);
        assert_eq!(s.battery(), Some(100));
        assert_eq!(s.parse_battery_event(b"\x00"), 1);
        assert_eq!(s.battery(), Some(0));
        s.battery = None;
        assert_eq!(s.parse_battery_event(b"\xff"), 1);
        assert_eq!(s.battery(), None);
        assert_eq!(s.parse_battery_event(b""), -1);
    }

    #[test]
    fn weight_event_parsing() {
        let mut s = scale();
        s.scale_class = ScaleClass::Modern;
        assert_eq!(s.parse_weight_event(b"\xe8\x03\x00\x00\x01\x01"), 6);
        assert_eq!(s.parse_weight_event(b"\x00\x00\x03"), -1);
    }

    #[test]
    fn timer_event_parsing() {
        let mut s = scale();
        assert_eq!(s.parse_timer_event(b"\x01\x1e\x05"), 3);
        assert_eq!(s.parse_timer_event(b"\x01\x1e"), -1);
        assert_eq!(s.parse_timer_event(b""), -1);
    }

    #[test]
    fn modern_scale_unit_conversions() {
        let mut s = scale();
        s.scale_class = ScaleClass::Modern;
        s.unit = UNIT_KG;
        let p = b"\xe8\x03\x00\x00\x01\x01";
        assert_eq!(s.decode_weight(p).0, Some(100_000.0));
        s.unit = UNIT_OZ;
        let oz = s.decode_weight(p).0.unwrap();
        assert!((oz - 2834.95).abs() < 0.01);
    }

    #[test]
    fn relay_scale_always_grams() {
        let mut s = scale();
        s.scale_class = ScaleClass::Relay;
        s.unit = UNIT_KG;
        assert_eq!(s.decode_weight(b"\xe8\x03\x00\x00\x01\x01").0, Some(100.0));
        assert!(s.decode_weight(b"\xe8\x03\x00\x00\x01\x00").1);
        assert!(!s.decode_weight(b"\xe8\x03\x00\x00\x01\x01").1);
    }

    // ---- behavioural tests

    #[test]
    fn stable_weight_is_reported_once() {
        let mut s = scale();
        s.bind_connection(Some(MODERN_SERVICE), Some("PEARL-1"));
        s.on_connected();
        s.info_msg_received = true;
        s.id_sent = true;
        let f = frame(
            Cmd::EventSa as u8,
            &[&[Event::Weight as u8][..], &weight_element(1000, 1, 0)].concat(),
        );
        let r1 = s.feed(MODERN_NOTIFY, &f);
        assert!(r1.contains(&Reading::Weight {
            grams: 100.0,
            stable: true
        }));
        let r2 = s.feed(MODERN_NOTIFY, &f);
        assert!(!r2.iter().any(|r| matches!(r, Reading::Weight { .. })));
    }

    #[test]
    fn frame_split_across_notifications() {
        let mut s = scale();
        let f = frame(
            Cmd::EventSa as u8,
            &[&[Event::Battery as u8][..], &[55]].concat(),
        );
        let (a, b) = f.split_at(4);
        assert!(s.feed(MODERN_NOTIFY, a).is_empty());
        assert_eq!(s.feed(MODERN_NOTIFY, b), vec![Reading::Battery(55)]);
    }

    #[test]
    fn invalid_crc_is_skipped() {
        let mut s = scale();
        let mut f = frame(
            Cmd::EventSa as u8,
            &[&[Event::Battery as u8][..], &[55]].concat(),
        );
        let last = f.len() - 1;
        f[last] ^= 0xff;
        assert!(s.feed(MODERN_NOTIFY, &f).is_empty());
    }

    #[test]
    fn info_message_triggers_handshake() {
        let mut s = scale();
        s.bind_connection(Some(MODERN_SERVICE), Some("PEARL-1"));
        s.on_connected();
        let out = s.feed(
            MODERN_NOTIFY,
            &frame(Cmd::InfoA as u8, &[0x00, 0x02, 0x01, 0x02, 0x03]),
        );
        let writes: Vec<&Write> = out
            .iter()
            .filter_map(|r| match r {
                Reading::Send(w) => Some(w),
                _ => None,
            })
            .collect();
        // ID (identify message, 15 x '-') then fast notifications
        assert_eq!(writes[0].characteristic, MODERN_WRITE);
        assert_eq!(writes[0].data, message(Msg::Identify as u8, &[0x2d; 15]));
        assert_eq!(writes[1].data, message(Msg::Event as u8, &[3, 0, 1]));
        assert_eq!(s.isp_version(), Some(0x02));
        assert_eq!(s.firmware(), Some((0x01, 0x02, 0x03)));
        assert!(s.id_sent);
    }

    #[test]
    fn status_sets_battery_and_unit() {
        let mut s = scale();
        s.bind_connection(Some(MODERN_SERVICE), Some("PEARL-1"));
        s.on_connected();
        s.feed(MODERN_NOTIFY, &frame(Cmd::InfoA as u8, &[0, 0, 0, 0, 0, 0]));
        // battery byte has bit 7 set on purpose: only 7 bits count
        let out = s.feed(
            MODERN_NOTIFY,
            &frame(Cmd::StatusA as u8, &[0x80 | 75, UNIT_KG]),
        );
        assert!(out.contains(&Reading::Battery(75)));
        assert_eq!(s.unit(), UNIT_KG);
    }

    #[test]
    fn tare_key_event() {
        let mut s = scale();
        let f = frame(
            Cmd::EventSa as u8,
            &[&[Event::Key as u8][..], &[Key::Tare as u8]].concat(),
        );
        assert!(s.feed(MODERN_NOTIFY, &f).contains(&Reading::TareButton));
    }

    #[test]
    fn heartbeat_message_and_interval() {
        let mut s = scale();
        s.bind_connection(Some(MODERN_SERVICE), Some("PEARL-1"));
        s.on_connected();
        assert_eq!(s.heartbeat_interval(), Some(HEARTBEAT_FREQUENCY));
        let w = s.heartbeat();
        assert_eq!(w.len(), 1);
        assert_eq!(
            w[0].data,
            vec![HEADER1, HEADER2, 0x00, 0x02, 0x00, 0x02, 0x00]
        );
    }

    #[test]
    fn relay_cosmo_disables_heartbeat_and_configures_notifications() {
        let mut s = scale();
        s.bind_connection(Some(RELAY_SERVICE), Some("COSMO-100-ABC"));
        let writes = s.on_connected();
        assert_eq!(s.scale_class(), ScaleClass::Relay);
        assert!(s.has_leds());
        assert_eq!(s.heartbeat_interval(), None);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].characteristic, RELAY_WRITE);
        assert!(!writes[0].with_response);
    }

    #[test]
    fn umbra_identification() {
        let mut s = scale();
        s.bind_connection(Some(RELAY_SERVICE), Some("UMBRA-1"));
        s.on_connected();
        assert_eq!(s.max_weight(), 1000.0);
        assert_eq!(s.readability(), 0.1);
    }

    #[test]
    fn led_signals_only_for_scales_with_leds() {
        let mut s = scale();
        s.bind_connection(Some(MODERN_SERVICE), Some("PEARL-1"));
        s.on_connected();
        assert!(s.signal(StateAction::OkEnter).is_empty());

        s.bind_connection(Some(RELAY_SERVICE), Some("COSMO-10-XYZ"));
        s.on_connected();
        let w = s.signal(StateAction::OkEnter);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].data, message(Msg::Led as u8, &[2, 0, 0, 255, 0, 0]));
    }

    #[test]
    fn service_table_order_and_names() {
        assert_eq!(SERVICES[0].service, Some(RELAY_SERVICE));
        assert_eq!(SERVICES[1].service, Some(MODERN_SERVICE));
        assert_eq!(SERVICES[2].service, Some(LEGACY_SERVICE));
        let ad = crate::Advertisement {
            name: Some("COSMO-100"),
            service_uuids: &[],
            manufacturer_keys: &[COSMO_DEV_MANUFACTURER_KEY],
        };
        assert_eq!(
            crate::find_service(SERVICES, &ad).unwrap().service,
            Some(RELAY_SERVICE)
        );
        let ad = crate::Advertisement {
            name: Some("COSMO-100"),
            service_uuids: &[],
            manufacturer_keys: &[],
        };
        assert_eq!(
            crate::find_service(SERVICES, &ad).unwrap().service,
            Some(MODERN_SERVICE)
        );
        let ad = crate::Advertisement {
            name: Some("ACAIA-SCALE"),
            service_uuids: &[],
            manufacturer_keys: &[],
        };
        assert_eq!(
            crate::find_service(SERVICES, &ad).unwrap().service,
            Some(LEGACY_SERVICE)
        );
    }
}
