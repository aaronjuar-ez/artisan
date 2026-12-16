//! Alarm rows and alarm sets, and their `.alrm` (JSON) and `.alog` profile forms.
//!
//! Python keeps one parallel list per field on `tgraphcanvas` (`alarmflag`, `alarmguard`, ...).
//! Here each row is an [`Alarm`] and the lists are assembled in [`AlarmSet`] on load and split
//! again on save. The raw integer codes are kept in the enums ([`TimeRef`], [`Condition`],
//! [`Source`]) so unusual values read from a file survive a round trip.

use artisan_pyliteral::{float_repr, Value};
use thiserror::Error;

/// Raw value of a guard or negguard that points at no alarm.
pub const NO_ALARM: i64 = -1;

/// Errors raised while reading an alarm file or profile.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum AlarmError {
    /// The `.alrm` text is not valid JSON.
    #[error("alarm file is not valid JSON: {0}")]
    Json(String),
    /// A required list is missing from an `.alrm` file.
    #[error("alarm file has no '{0}' entry")]
    MissingKey(String),
    /// A value has the wrong JSON / Python type for its key.
    #[error("'{key}' must be {expected}")]
    BadType {
        /// Key whose value is wrong.
        key: String,
        /// Description of the expected type.
        expected: &'static str,
    },
    /// The per-alarm lists of an `.alrm` file do not all have the same length.
    #[error("'{key}' has {found} entries, expected {expected}")]
    LengthMismatch {
        /// Key whose list is the wrong length.
        key: String,
        /// Length of `alarmflags`.
        expected: usize,
        /// Length of the offending list.
        found: usize,
    },
}

/// The event an alarm's time offset is measured from (`alarmtime`).
///
/// The raw values match `tgraphcanvas.alarmtime`: `-1` START, `0` CHARGE, `1` DRY END,
/// `2` FC START, `3` FC END, `4` SC START, `5` SC END, `6` DROP, `7` COOL END, `8` TP,
/// `9` ON, `10` IF ALARM. Any other raw value is kept as [`TimeRef::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeRef {
    /// `-1`: the roast clock (time after START).
    Start,
    /// `0`: CHARGE.
    Charge,
    /// `1`: DRY END.
    Dry,
    /// `2`: FC START.
    FcStart,
    /// `3`: FC END.
    FcEnd,
    /// `4`: SC START.
    ScStart,
    /// `5`: SC END.
    ScEnd,
    /// `6`: DROP.
    Drop,
    /// `7`: COOL END.
    Cool,
    /// `8`: TP (turning point).
    Tp,
    /// `9`: ON (monitoring turned on).
    On,
    /// `10`: IF ALARM, relative to the moment the guard alarm fired.
    IfAlarm,
    /// Any other raw value. Negative values behave like [`TimeRef::Start`] when evaluated.
    Other(i64),
}

impl TimeRef {
    /// Decodes a raw `alarmtime` value.
    pub fn from_raw(raw: i64) -> Self {
        match raw {
            -1 => Self::Start,
            0 => Self::Charge,
            1 => Self::Dry,
            2 => Self::FcStart,
            3 => Self::FcEnd,
            4 => Self::ScStart,
            5 => Self::ScEnd,
            6 => Self::Drop,
            7 => Self::Cool,
            8 => Self::Tp,
            9 => Self::On,
            10 => Self::IfAlarm,
            other => Self::Other(other),
        }
    }

    /// The raw `alarmtime` value.
    pub fn raw(self) -> i64 {
        match self {
            Self::Start => -1,
            Self::Charge => 0,
            Self::Dry => 1,
            Self::FcStart => 2,
            Self::FcEnd => 3,
            Self::ScStart => 4,
            Self::ScEnd => 5,
            Self::Drop => 6,
            Self::Cool => 7,
            Self::Tp => 8,
            Self::On => 9,
            Self::IfAlarm => 10,
            Self::Other(v) => v,
        }
    }

    /// True for the START reference, and for any negative raw value (Python's `alarmtime < 0`).
    pub fn is_start_like(self) -> bool {
        match self {
            Self::Start => true,
            Self::Other(v) => v < 0,
            _ => false,
        }
    }

    /// Index into `timeindex` for DRY END through COOL END (raw `1..=7`), where the
    /// evaluator requires the recorded index to be greater than zero.
    pub(crate) fn event_slot(self) -> Option<usize> {
        match self {
            Self::Dry => Some(1),
            Self::FcStart => Some(2),
            Self::FcEnd => Some(3),
            Self::ScStart => Some(4),
            Self::ScEnd => Some(5),
            Self::Drop => Some(6),
            Self::Cool => Some(7),
            _ => None,
        }
    }
}

/// Comparison applied to the source reading (`alarmcond`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    /// `0`: fires when the reading is below the set temperature (`<`).
    Below,
    /// `1`: fires when the reading is above the set temperature (`>`).
    Above,
    /// `2`: fires when the reading equals the set temperature (`=`).
    Equal,
    /// `3`: fires when the reading differs from the set temperature (`!=`).
    NotEqual,
    /// Any other raw value. It never matches a comparison.
    Other(i64),
}

impl Condition {
    /// Decodes a raw `alarmcond` value.
    pub fn from_raw(raw: i64) -> Self {
        match raw {
            0 => Self::Below,
            1 => Self::Above,
            2 => Self::Equal,
            3 => Self::NotEqual,
            other => Self::Other(other),
        }
    }

    /// The raw `alarmcond` value.
    pub fn raw(self) -> i64 {
        match self {
            Self::Below => 0,
            Self::Above => 1,
            Self::Equal => 2,
            Self::NotEqual => 3,
            Self::Other(v) => v,
        }
    }
}

/// Curve an alarm reads (`alarmsource`).
///
/// Raw values: `-3` no source, `-2` DeltaET, `-1` DeltaBT, `0` ET, `1` BT, and from `2` on the
/// extra devices. Raw `2 + 2*d` reads the first reading of extra device `d` (`extratemp1`), and
/// raw `3 + 2*d` the second (`extratemp2`), matching `(source - 2) // 2` and `source % 2` in
/// `canvas.py`. (The comment at `alarmsource` in canvas.py says otherwise; the code is followed.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `-3`: no curve. Only time criteria can fire the alarm.
    NoSource,
    /// `-2`: DeltaET (rate of rise of ET).
    DeltaEt,
    /// `-1`: DeltaBT (rate of rise of BT).
    DeltaBt,
    /// `0`: ET.
    Et,
    /// `1`: BT.
    Bt,
    /// Extra device `device`. `odd` selects `extratemp2` instead of `extratemp1`.
    Extra {
        /// Zero-based extra device number.
        device: i64,
        /// True when the raw value is odd (second reading).
        odd: bool,
    },
    /// Any other raw value. It never reads a curve.
    Other(i64),
}

impl Source {
    /// Decodes a raw `alarmsource` value.
    pub fn from_raw(raw: i64) -> Self {
        match raw {
            -3 => Self::NoSource,
            -2 => Self::DeltaEt,
            -1 => Self::DeltaBt,
            0 => Self::Et,
            1 => Self::Bt,
            r if r >= 2 => Self::Extra {
                device: (r - 2) / 2,
                odd: (r - 2) % 2 == 1,
            },
            other => Self::Other(other),
        }
    }

    /// The raw `alarmsource` value.
    pub fn raw(self) -> i64 {
        match self {
            Self::NoSource => -3,
            Self::DeltaEt => -2,
            Self::DeltaBt => -1,
            Self::Et => 0,
            Self::Bt => 1,
            Self::Extra { device, odd } => 2 + 2 * device + i64::from(odd),
            Self::Other(v) => v,
        }
    }
}

/// One alarm row.
#[derive(Debug, Clone, PartialEq)]
pub struct Alarm {
    /// Whether the alarm is armed (`alarmflag`).
    pub enabled: bool,
    /// Alarm (zero-based) that must already have fired (`alarmguard`); [`NO_ALARM`] for none.
    pub guard: i64,
    /// Alarm (zero-based) that must not yet have fired (`alarmnegguard`); [`NO_ALARM`] for none.
    pub negguard: i64,
    /// Event the offset is measured from (`alarmtime`).
    pub time: TimeRef,
    /// Seconds after `time` before a time criterion can fire (`alarmoffset`).
    pub offset: i64,
    /// Comparison for the temperature criterion (`alarmcond`).
    pub condition: Condition,
    /// Curve the temperature criterion reads (`alarmsource`).
    pub source: Source,
    /// Temperature the reading is compared with (`alarmtemperature`).
    pub temperature: f64,
    /// Raw action code (`alarmaction`); see [`crate::AlarmAction`] for the meaning.
    pub action: i64,
    /// Whether to beep when the alarm fires (`alarmbeep`).
    pub beep: bool,
    /// Action argument and comment text (`alarmstrings`). Text after the first `#` is a comment.
    pub description: String,
}

impl Default for Alarm {
    /// The values `savealarms()` uses for missing fields, with the flag on.
    fn default() -> Self {
        Self {
            enabled: true,
            guard: NO_ALARM,
            negguard: NO_ALARM,
            time: TimeRef::Start,
            offset: 0,
            condition: Condition::Above,
            source: Source::Bt,
            temperature: 500.0,
            action: 0,
            beep: false,
            description: String::new(),
        }
    }
}

/// The alarms of one alarm set, in table order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlarmSet {
    /// Label of the set (`alarmsetlabel`). `.alrm` files do not carry one.
    pub label: String,
    /// Alarm rows in table order.
    pub alarms: Vec<Alarm>,
}

impl AlarmSet {
    /// Number of alarm rows.
    pub fn len(&self) -> usize {
        self.alarms.len()
    }

    /// True when the set has no alarms.
    pub fn is_empty(&self) -> bool {
        self.alarms.is_empty()
    }

    /// Makes every source valid for a roast with `num_extra_devices` extra devices.
    ///
    /// The Python dialog runs this after loading. A source whose combo-box index is past the
    /// end of the list (`source + 3 >= 5 + 2 * devices`) falls back to BT.
    pub fn clamp_sources(&mut self, num_extra_devices: usize) {
        let items = 5 + 2 * i64::try_from(num_extra_devices).unwrap_or(i64::MAX / 4);
        for alarm in &mut self.alarms {
            if alarm.source.raw() + 3 >= items {
                alarm.source = Source::Bt;
            }
        }
    }

    /// Parses the text of an `.alrm` file (the output of `exportalarmsJSON`).
    ///
    /// `alarmnegguards` and `alarmbeep` may be missing; they default to all zeros, as the Python
    /// loader does. Every other list must be present and as long as `alarmflags`.
    pub fn from_alrm_json(text: &str) -> Result<Self, AlarmError> {
        let root: serde_json::Value =
            serde_json::from_str(text).map_err(|e| AlarmError::Json(e.to_string()))?;
        let obj = root.as_object().ok_or_else(|| AlarmError::BadType {
            key: "<root>".into(),
            expected: "a JSON object",
        })?;
        let flags = json_ints(obj, "alarmflags")?;
        let n = flags.len();
        let check = |key: &str, len: usize| {
            if len == n {
                Ok(())
            } else {
                Err(AlarmError::LengthMismatch {
                    key: key.into(),
                    expected: n,
                    found: len,
                })
            }
        };
        let guards = json_ints(obj, "alarmguards")?;
        check("alarmguards", guards.len())?;
        let negguards = json_ints_or_zeros(obj, "alarmnegguards", n)?;
        let times = json_ints(obj, "alarmtimes")?;
        check("alarmtimes", times.len())?;
        let offsets = json_ints(obj, "alarmoffsets")?;
        check("alarmoffsets", offsets.len())?;
        let conds = json_ints(obj, "alarmconds")?;
        check("alarmconds", conds.len())?;
        let sources = json_ints(obj, "alarmsources")?;
        check("alarmsources", sources.len())?;
        let temps = json_floats(obj, "alarmtemperatures")?;
        check("alarmtemperatures", temps.len())?;
        let actions = json_ints(obj, "alarmactions")?;
        check("alarmactions", actions.len())?;
        let beeps = json_ints_or_zeros(obj, "alarmbeep", n)?;
        let strings = json_strings(obj, "alarmstrings")?;
        check("alarmstrings", strings.len())?;

        let alarms = (0..n)
            .map(|i| Alarm {
                enabled: flags[i] != 0,
                guard: guards[i],
                negguard: negguards[i],
                time: TimeRef::from_raw(times[i]),
                offset: offsets[i],
                condition: Condition::from_raw(conds[i]),
                source: Source::from_raw(sources[i]),
                temperature: temps[i],
                action: actions[i],
                beep: beeps[i] != 0,
                description: strings[i].clone(),
            })
            .collect();
        Ok(Self {
            label: String::new(),
            alarms,
        })
    }

    /// Serialises the set as an `.alrm` file, byte for byte as `exportalarmsJSON` writes it:
    /// compact JSON with a trailing newline.
    pub fn to_alrm_json(&self) -> String {
        let columns: [(&str, Vec<String>); 11] = [
            (
                "alarmflags",
                self.alarms
                    .iter()
                    .map(|a| i64::from(a.enabled).to_string())
                    .collect(),
            ),
            (
                "alarmguards",
                self.alarms.iter().map(|a| a.guard.to_string()).collect(),
            ),
            (
                "alarmnegguards",
                self.alarms.iter().map(|a| a.negguard.to_string()).collect(),
            ),
            (
                "alarmtimes",
                self.alarms
                    .iter()
                    .map(|a| a.time.raw().to_string())
                    .collect(),
            ),
            (
                "alarmoffsets",
                self.alarms.iter().map(|a| a.offset.to_string()).collect(),
            ),
            (
                "alarmconds",
                self.alarms
                    .iter()
                    .map(|a| a.condition.raw().to_string())
                    .collect(),
            ),
            (
                "alarmsources",
                self.alarms
                    .iter()
                    .map(|a| a.source.raw().to_string())
                    .collect(),
            ),
            (
                "alarmtemperatures",
                self.alarms
                    .iter()
                    .map(|a| json_float(a.temperature))
                    .collect(),
            ),
            (
                "alarmactions",
                self.alarms.iter().map(|a| a.action.to_string()).collect(),
            ),
            (
                "alarmbeep",
                self.alarms
                    .iter()
                    .map(|a| i64::from(a.beep).to_string())
                    .collect(),
            ),
            (
                "alarmstrings",
                self.alarms
                    .iter()
                    .map(|a| serde_json::to_string(&a.description).unwrap_or_default())
                    .collect(),
            ),
        ];
        let body: Vec<String> = columns
            .iter()
            .map(|(key, items)| format!("\"{key}\":[{}]", items.join(",")))
            .collect();
        format!("{{{}}}\n", body.join(","))
    }

    /// Reads an alarm set from a `.alog` profile dictionary.
    ///
    /// Each list is used only when its length matches `alarmflag`. Otherwise it is replaced by
    /// the Python default for that field. Note that the default for `alarmguard` and
    /// `alarmnegguard` is `0` (alarm 1), not `-1`, which is what `loadAlarmsFromProfile` does.
    pub fn from_profile(profile: &Value) -> Result<Self, AlarmError> {
        let flags = match profile.get("alarmflag") {
            None => Vec::new(),
            Some(v) => v
                .as_i64_vec()
                .ok_or_else(|| bad("alarmflag", "a list of ints"))?,
        };
        let n = flags.len();
        let guards = profile_ints(profile, "alarmguard", n, 0)?;
        let negguards = profile_ints(profile, "alarmnegguard", n, 0)?;
        let times = profile_ints(profile, "alarmtime", n, -1)?;
        let offsets = profile_ints(profile, "alarmoffset", n, 0)?;
        let conds = profile_ints(profile, "alarmcond", n, 1)?;
        let sources = profile_ints(profile, "alarmsource", n, 1)?;
        let temps = profile_floats(profile, "alarmtemperature", n, 500.0)?;
        let actions = profile_ints(profile, "alarmaction", n, 0)?;
        let beeps = profile_ints(profile, "alarmbeep", n, 0)?;
        let strings = profile_strings(profile, "alarmstrings", n)?;

        let alarms = (0..n)
            .map(|i| Alarm {
                enabled: flags[i] != 0,
                guard: guards[i],
                negguard: negguards[i],
                time: TimeRef::from_raw(times[i]),
                offset: offsets[i],
                condition: Condition::from_raw(conds[i]),
                source: Source::from_raw(sources[i]),
                temperature: temps[i],
                action: actions[i],
                beep: beeps[i] != 0,
                description: strings[i].clone(),
            })
            .collect();
        let label = profile
            .get("alarmsetlabel")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        Ok(Self { label, alarms })
    }

    /// Builds the `.alog` profile entries in the order `saveProfile` writes them.
    pub fn to_profile(&self) -> Value {
        let ints = |f: fn(&Alarm) -> i64| -> Value {
            Value::List(self.alarms.iter().map(|a| Value::Int(f(a))).collect())
        };
        let entries: Vec<(&str, Value)> = vec![
            ("alarmsetlabel", Value::Str(self.label.clone())),
            ("alarmflag", ints(|a| i64::from(a.enabled))),
            ("alarmguard", ints(|a| a.guard)),
            ("alarmnegguard", ints(|a| a.negguard)),
            ("alarmtime", ints(|a| a.time.raw())),
            ("alarmoffset", ints(|a| a.offset)),
            ("alarmcond", ints(|a| a.condition.raw())),
            ("alarmsource", ints(|a| a.source.raw())),
            (
                "alarmtemperature",
                Value::List(
                    self.alarms
                        .iter()
                        .map(|a| Value::Float(a.temperature))
                        .collect(),
                ),
            ),
            ("alarmaction", ints(|a| a.action)),
            ("alarmbeep", ints(|a| i64::from(a.beep))),
            (
                "alarmstrings",
                Value::List(
                    self.alarms
                        .iter()
                        .map(|a| Value::Str(a.description.clone()))
                        .collect(),
                ),
            ),
        ];
        Value::Dict(
            entries
                .into_iter()
                .map(|(k, v)| (Value::Str(k.to_owned()), v))
                .collect(),
        )
    }
}

fn bad(key: &str, expected: &'static str) -> AlarmError {
    AlarmError::BadType {
        key: key.into(),
        expected,
    }
}

/// Python `repr(float)` for finite values, and `NaN` / `Infinity` the way `json.dump` writes them.
fn json_float(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        }
    } else {
        float_repr(f)
    }
}

fn json_int_value(v: &serde_json::Value) -> Option<i64> {
    match v {
        serde_json::Value::Bool(b) => Some(i64::from(*b)),
        serde_json::Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        _ => None,
    }
}

fn json_ints(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Vec<i64>, AlarmError> {
    let v = obj
        .get(key)
        .ok_or_else(|| AlarmError::MissingKey(key.into()))?;
    v.as_array()
        .and_then(|a| a.iter().map(json_int_value).collect())
        .ok_or_else(|| bad(key, "a list of integers"))
}

fn json_ints_or_zeros(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    n: usize,
) -> Result<Vec<i64>, AlarmError> {
    if obj.contains_key(key) {
        json_ints(obj, key)
    } else {
        Ok(vec![0; n])
    }
}

fn json_floats(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Vec<f64>, AlarmError> {
    let v = obj
        .get(key)
        .ok_or_else(|| AlarmError::MissingKey(key.into()))?;
    v.as_array()
        .and_then(|a| a.iter().map(serde_json::Value::as_f64).collect())
        .ok_or_else(|| bad(key, "a list of numbers"))
}

fn json_strings(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Vec<String>, AlarmError> {
    let v = obj
        .get(key)
        .ok_or_else(|| AlarmError::MissingKey(key.into()))?;
    v.as_array()
        .and_then(|a| {
            a.iter()
                .map(|s| s.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| bad(key, "a list of strings"))
}

/// A profile list whose length must match `n`, or is replaced by `default` repeated `n` times.
fn profile_ints(
    profile: &Value,
    key: &str,
    n: usize,
    default: i64,
) -> Result<Vec<i64>, AlarmError> {
    match profile.get(key) {
        None => Ok(vec![default; n]),
        Some(v) => {
            let seq = v.as_seq().ok_or_else(|| bad(key, "a list"))?;
            if seq.len() == n {
                v.as_i64_vec().ok_or_else(|| bad(key, "a list of ints"))
            } else {
                Ok(vec![default; n])
            }
        }
    }
}

fn profile_floats(
    profile: &Value,
    key: &str,
    n: usize,
    default: f64,
) -> Result<Vec<f64>, AlarmError> {
    match profile.get(key) {
        None => Ok(vec![default; n]),
        Some(v) => {
            let seq = v.as_seq().ok_or_else(|| bad(key, "a list"))?;
            if seq.len() == n {
                v.as_f64_vec().ok_or_else(|| bad(key, "a list of numbers"))
            } else {
                Ok(vec![default; n])
            }
        }
    }
}

fn profile_strings(profile: &Value, key: &str, n: usize) -> Result<Vec<String>, AlarmError> {
    match profile.get(key) {
        None => Ok(vec![String::new(); n]),
        Some(v) => {
            let seq = v.as_seq().ok_or_else(|| bad(key, "a list"))?;
            if seq.len() == n {
                v.as_str_vec().ok_or_else(|| bad(key, "a list of strings"))
            } else {
                Ok(vec![String::new(); n])
            }
        }
    }
}
