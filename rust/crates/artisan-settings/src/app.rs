//! Typed Artisan settings. Defaults are the `self.x = default` values in
//! `artisanlib/canvas.py` and `artisanlib/main.py`. Keys are the names used in
//! `settingsLoad` and `saveAllSettings`, with `Group/key` for grouped keys.

use std::collections::BTreeMap;

use crate::settings::Settings;

/// How a value is stored in `Settings`, and read back with Artisan's coercion.
pub trait Persist: Sized + Clone + PartialEq {
    /// Reads the value, or returns `default` when the key is missing.
    fn load(settings: &Settings, key: &str, default: &Self) -> Self;
    /// Writes the value under `key`.
    fn store(&self, settings: &mut Settings, key: &str);
}

impl Persist for bool {
    fn load(s: &Settings, key: &str, default: &Self) -> Self {
        s.get_bool(key, *default)
    }
    fn store(&self, s: &mut Settings, key: &str) {
        s.set_bool(key, *self);
    }
}

impl Persist for i64 {
    fn load(s: &Settings, key: &str, default: &Self) -> Self {
        s.get_i64(key, *default)
    }
    fn store(&self, s: &mut Settings, key: &str) {
        s.set_i64(key, *self);
    }
}

impl Persist for f64 {
    fn load(s: &Settings, key: &str, default: &Self) -> Self {
        s.get_f64(key, *default)
    }
    fn store(&self, s: &mut Settings, key: &str) {
        s.set_f64(key, *self);
    }
}

impl Persist for String {
    fn load(s: &Settings, key: &str, default: &Self) -> Self {
        s.get_str(key, default)
    }
    fn store(&self, s: &mut Settings, key: &str) {
        s.set_str(key, self);
    }
}

impl Persist for Vec<i64> {
    fn load(s: &Settings, key: &str, default: &Self) -> Self {
        s.get_i64_list(key, default)
    }
    fn store(&self, s: &mut Settings, key: &str) {
        s.set_i64_list(key, self);
    }
}

/// The colour palette. Keys missing from the file keep their default colour, as
/// Artisan's `settingsLoad` merges the `Colors` map into the existing palette.
impl Persist for BTreeMap<String, String> {
    fn load(s: &Settings, key: &str, default: &Self) -> Self {
        let mut palette = default.clone();
        if s.contains(key) {
            palette.extend(s.get_str_map(key));
        }
        palette
    }
    fn store(&self, s: &mut Settings, key: &str) {
        s.set_str_map(key, self);
    }
}

/// The `Mode` setting. Artisan stores `F` for Fahrenheit and `C` for Celsius.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Celsius, stored as `C`.
    Celsius,
    /// Fahrenheit, stored as `F`.
    Fahrenheit,
}

impl Persist for Mode {
    fn load(s: &Settings, key: &str, default: &Self) -> Self {
        let fallback = match default {
            Mode::Celsius => "C",
            Mode::Fahrenheit => "F",
        };
        if s.get_str(key, fallback) == "F" {
            Mode::Fahrenheit
        } else {
            Mode::Celsius
        }
    }
    fn store(&self, s: &mut Settings, key: &str) {
        s.set_str(key, if *self == Mode::Fahrenheit { "F" } else { "C" });
    }
}

/// The colour palette default, from `canvas.py`.
fn default_palette() -> BTreeMap<String, String> {
    [
        ("background", "#ffffff"), ("grid", "#e5e5e5"), ("ylabel", "#808080"), ("xlabel", "#808080"),
        ("title", "#0c6aa6"), ("title_focus", "#cc0f50"), ("title_hidden", "#808080"),
        ("rect1", "#e5e5e5"), ("rect2", "#b2b2b2"), ("rect3", "#e5e5e5"), ("rect4", "#bde0ee"),
        ("rect5", "#d3d3d3"), ("et", "#cc0f50"), ("bt", "#0a5c90"), ("xt", "#404040"), ("yt", "#404040"),
        ("deltaet", "#cc0f50"), ("deltabt", "#0a5c90"), ("markers", "#000000"), ("text", "#000000"),
        ("watermarks", "#ffff00"), ("timeguide", "#0a5c90"), ("canvas", "#f8f8f8"),
        ("legendbg", "#ffffff"), ("legendborder", "#a9a9a9"), ("specialeventbox", "#ff5871"),
        ("specialeventtext", "#ffffff"), ("bgeventmarker", "#7f7f7f"), ("bgeventtext", "#000000"),
        ("mettext", "#ffffff"), ("metbox", "#cc0f50"), ("aucguide", "#0c6aa6"), ("messages", "#000000"),
        ("aucarea", "#767676"), ("analysismask", "#bababa"), ("statsanalysisbkgnd", "#ffffff"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

macro_rules! app_settings {
    ($( $(#[$doc:meta])* $field:ident : $ty:ty = $key:literal => $default:expr ; )*) => {
        /// Typed view of Artisan's persisted settings.
        ///
        /// [`AppSettings::from_settings`] reads a file. [`AppSettings::apply_to`] writes
        /// changed values back and keeps every other key in the base file as it was.
        #[derive(Debug, Clone, PartialEq)]
        pub struct AppSettings {
            $( $(#[$doc])* #[doc = concat!("Settings key `", $key, "`.")] pub $field: $ty, )*
        }

        impl Default for AppSettings {
            fn default() -> Self {
                Self { $( $field: $default, )* }
            }
        }

        impl AppSettings {
            /// Reads all typed settings. Missing keys take Artisan's defaults.
            pub fn from_settings(settings: &Settings) -> Self {
                let d = Self::default();
                let mut out = Self {
                    $( $field: <$ty as Persist>::load(settings, $key, &d.$field), )*
                };
                out.normalise();
                out
            }

            /// Returns `base` with only the fields that differ from what `base` holds.
            /// Every other key, including keys this struct does not know, keeps its
            /// original text, so an unchanged file is written back byte for byte.
            pub fn apply_changes(&self, base: &Settings) -> Settings {
                let before = Self::from_settings(base);
                let mut out = base.clone();
                $(
                    if self.$field != before.$field {
                        <$ty as Persist>::store(&self.$field, &mut out, $key);
                    }
                )*
                out
            }

            /// Returns `base` with every typed field written, as a full save does.
            /// Unknown keys are kept.
            pub fn write_all(&self, base: &Settings) -> Settings {
                let mut out = base.clone();
                $( <$ty as Persist>::store(&self.$field, &mut out, $key); )*
                out
            }
        }
    };
}

app_settings! {
    // Top level
    mode: Mode = "Mode" => Mode::Fahrenheit;
    /// Sampling interval in milliseconds (`Delay`). Artisan's `setSamplingRate` may clamp it.
    sampling_interval_ms: i64 = "Delay" => 1000;
    phases: Vec<i64> = "Phases" => vec![300, 300, 390, 450];
    phases_button_flag: bool = "phasesbuttonflag" => true;
    phases_lcd_flag: bool = "phasesLCDs" => true;
    phases_lcd_mode: i64 = "phasesLCDmode" => 1;
    filter_drop_outs: bool = "filterDropOuts" => true;
    drop_spikes: bool = "dropSpikes" => false;
    drop_duplicates: bool = "dropDuplicates" => false;
    drop_duplicates_limit: f64 = "dropDuplicatesLimit" => 0.54;
    optimal_smoothing: bool = "optimalSmoothing" => false;
    polyfit_ror_calc: bool = "polyfitRoRcalc" => false;
    swap_et_bt: bool = "swapETBT" => false;
    interpolate_drops: bool = "interpolateDropsflag" => true;
    min_max_limits: bool = "minmaxLimits" => false;
    filter_drop_out_tmin: i64 = "minLimit" => 0;
    filter_drop_out_tmax: i64 = "maxLimit" => 1292;
    swap_delta_lcds: bool = "swapdeltalcds" => false;
    /// Math formulas applied to the ET/BT readings and their rates of rise (main.py, no group).
    et_function: String = "ETfunction" => String::new();
    bt_function: String = "BTfunction" => String::new();
    delta_et_function: String = "DeltaETfunction" => String::new();
    delta_bt_function: String = "DeltaBTfunction" => String::new();
    /// Switch ON again after OFF (`flagKeepON`).
    keep_on: bool = "KeepON" => false;
    /// Curve and canvas colours (`Colors`).
    palette: BTreeMap<String, String> = "Colors" => default_palette();
    autosave_flag: i64 = "autosaveflag" => 1;
    autosave_add_to_recent: bool = "autosaveaddtorecentfilesflag" => true;
    autosave_image: bool = "autosavepdf" => false;
    autosave_image_format: String = "autosaveimageformat" => "PDF".to_string();
    autosave_prefix: String = "autosaveprefix" => String::new();
    autosave_path: String = "autosavepath" => String::new();

    // Device
    device: i64 = "Device/id" => 18;
    device_logging: bool = "Device/device_logging" => false;
    elevation: i64 = "Device/elevation" => 0;

    // Serial port
    comport: String = "SerialPort/comport" => "COM4".to_string();
    baudrate: i64 = "SerialPort/baudrate" => 115_200;
    bytesize: i64 = "SerialPort/bytesize" => 8;
    stopbits: i64 = "SerialPort/stopbits" => 1;
    parity: String = "SerialPort/parity" => "N".to_string();
    timeout: f64 = "SerialPort/timeout" => 0.4;

    // Units
    weight_unit: String = "Units/weight" => "Kg".to_string();
    volume_unit: String = "Units/volume" => "l".to_string();
    volume_calc_unit: f64 = "Units/volumeCalcUnit" => 0.0;
    roasted_defects_mode: bool = "Units/roasted_defects_mode" => false;

    // Rate of change (RoC)
    delta_bt_flag: bool = "RoC/DeltaBT" => true;
    delta_et_flag: bool = "RoC/DeltaET" => false;
    delta_bt_lcd: bool = "RoC/DeltaBTlcd" => true;
    delta_et_lcd: bool = "RoC/DeltaETlcd" => false;
    delta_bt_filter: i64 = "RoC/deltafilter" => 7;
    delta_et_filter: i64 = "RoC/deltaETfilter" => 7;
    delta_bt_span: i64 = "RoC/DeltaSpan" => 20;
    delta_et_span: i64 = "RoC/DeltaETspan" => 20;

    // RoR limits (values in the unit of the temperature scale at save time, as Artisan stores them)
    ror_limit_flag: bool = "RoRlimits/RoRlimitFlag" => true;
    ror_limit: i64 = "RoRlimits/RoRlimit" => 81;
    ror_limit_min: i64 = "RoRlimits/RoRlimitm" => -18;

    // Axes
    x_min: f64 = "Axis/xmin" => -30.0;
    x_max: f64 = "Axis/xmax" => 600.0;
    y_max: i64 = "Axis/ymax" => 527;
    y_min: i64 = "Axis/ymin" => 100;
    z_max: i64 = "Axis/zmax" => 45;
    z_min: i64 = "Axis/zmin" => 0;
    temp_grid: bool = "Axis/temp_grid" => false;
    time_grid: bool = "Axis/time_grid" => false;
    lock_time_x: bool = "Axis/locktimex" => false;
    auto_time_x: bool = "Axis/autotimex" => true;
    legend_loc: i64 = "Axis/legendloc" => 4;
    load_axis_from_profile: bool = "Axis/loadAxisFromProfile" => false;

    // Alarms
    alarms_file: String = "Alarms/alarmsfile" => String::new();
    alarm_popup_timeout: i64 = "Alarms/alarm_popup_timout" => 10;
    load_alarms_from_profile: bool = "Alarms/loadAlarmsFromProfile" => false;
    load_alarms_from_background: bool = "Alarms/loadAlarmsFromBackground" => false;

    // Events
    events_button_flag: i64 = "events/eventsbuttonflag" => 0;
    events_show_flag: i64 = "events/eventsshowflag" => 1;
    clamp_events: bool = "events/clampEvents" => false;
    events_label_chars: i64 = "events/eventslabelschars" => 6;
    show_events_on_bt: bool = "events/showeventsonbt" => false;
}

impl AppSettings {
    /// Applies the same fallbacks as Artisan: an unknown unit name falls back to the default unit.
    fn normalise(&mut self) {
        if !["g", "Kg", "lb", "oz"].contains(&self.weight_unit.as_str()) {
            self.weight_unit = "Kg".to_string();
        }
        if !["l", "gal", "qt", "pt", "cup", "ml"].contains(&self.volume_unit.as_str()) {
            self.volume_unit = "l".to_string();
        }
    }
}
