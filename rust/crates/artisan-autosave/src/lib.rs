//! Autosave for roasts: the `.alog` filename and the paths to write, ported from
//! `generateFilename`, `parseAutosaveprefix`, `automaticsave` and `autosave` in
//! `artisanlib/main.py`. Pure: no GUI, no file system. The caller supplies the state,
//! the settings and whether a directory exists.
//!
//! Python's `re` and `float` behaviour is reproduced in the private `py` module. Deviations
//! and Python bugs that are kept are listed in `rust/PORTING_NOTES.md`.

mod py;

use std::collections::BTreeMap;

/// A Qt `QDateTime` as far as the filename needs it: the local calendar fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoastDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

impl RoastDate {
    /// Monday is 0, as Python's `date.weekday()`.
    fn weekday(&self) -> usize {
        // Sakamoto's method gives Sunday = 0.
        const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if self.month < 3 { self.year - 1 } else { self.year };
        let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(self.month - 1) as usize] + self.day as i32) % 7;
        ((sun0 + 6) % 7) as usize
    }

    /// The subset of `QDateTime.toString` the autosave fields use: `yyyy`, `yy`, `MMM`, `MM`,
    /// `ddd`, `dd`, `hh`, `mm` and `ss`, with the English names. Other text is copied.
    fn qt(&self, fmt: &str) -> String {
        const TOKENS: [&str; 9] = ["yyyy", "yy", "MMM", "MM", "ddd", "dd", "hh", "mm", "ss"];
        let mut out = String::new();
        let mut rest = fmt;
        'outer: while !rest.is_empty() {
            for tok in TOKENS {
                if let Some(after) = rest.strip_prefix(tok) {
                    out.push_str(&match tok {
                        "yyyy" => format!("{:04}", self.year),
                        "yy" => format!("{:02}", self.year.rem_euclid(100)),
                        "MMM" => MONTHS[(self.month - 1) as usize].to_string(),
                        "MM" => format!("{:02}", self.month),
                        "ddd" => WEEKDAYS[self.weekday()].to_string(),
                        "dd" => format!("{:02}", self.day),
                        "hh" => format!("{:02}", self.hour),
                        "mm" => format!("{:02}", self.minute),
                        _ => format!("{:02}", self.second),
                    });
                    rest = after;
                    continue 'outer;
                }
            }
            let c = rest.chars().next().expect("non-empty");
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
        out
    }
}

/// The parts of the roast and the Artisan state that the filename reads. Field names follow
/// the Python `qmc` attributes. Numbers are `f64`; see the notes on int-valued fields in
/// `PORTING_NOTES.md`.
#[derive(Debug, Clone, PartialEq)]
pub struct RoastState {
    pub title: String,
    pub roast_date: RoastDate,
    /// The clock used for `currtime`.
    pub now: RoastDate,
    pub beans: String,
    pub roasting_notes: String,
    pub cupping_notes: String,
    pub operator: String,
    pub organization: String,
    pub roaster_type: String,
    pub roaster_size: f64,
    pub drum_speed: String,
    pub mode: String,
    /// `(value, unit)` in `weight` order: `(value, roasted, unit)` with the unit as stored.
    pub weight: (f64, f64, String),
    pub volume: (f64, f64, String),
    /// `(value, unit, _, unit)`, as `density` is stored.
    pub density: (f64, String, f64, String),
    pub density_roasted: (f64, String, f64, String),
    pub moisture_greens: f64,
    pub moisture_roasted: f64,
    pub roasted_defects_weight: f64,
    pub greens_temp: f64,
    pub beansize_min: i64,
    pub beansize_max: i64,
    pub whole_color: f64,
    pub ground_color: f64,
    pub color_system: String,
    /// `LCDdecimalplaces`: one decimal for the fields stored as floats, else none.
    pub lcd_decimal_places: bool,
    /// Global batch counter. `-1` when the counter is off.
    pub batch_counter: i64,
    /// Global batch prefix (`qmc.batchprefix`), used by the automatic name.
    pub batch_prefix: String,
    /// Batch prefix of this roast (`qmc.roastbatchprefix`).
    pub roast_batch_prefix: String,
    pub roast_batch_nr: i64,
    pub roast_batch_pos: i64,
    /// `flagon`: a roast is being recorded.
    pub flag_on: bool,
    /// Computed profile values, keyed by the names Python's `computedProfileInformation` uses
    /// (`CHARGE_ET`, `FCs_time`, `DROP_time`, ...). A missing key is a missing value.
    pub computed: BTreeMap<String, f64>,
}

impl Default for RoastState {
    fn default() -> Self {
        let date = RoastDate { year: 2000, month: 1, day: 1, hour: 0, minute: 0, second: 0 };
        Self {
            title: "Roaster Scope".into(),
            roast_date: date,
            now: date,
            beans: String::new(),
            roasting_notes: String::new(),
            cupping_notes: String::new(),
            operator: String::new(),
            organization: String::new(),
            roaster_type: String::new(),
            roaster_size: 0.0,
            drum_speed: String::new(),
            mode: "C".into(),
            weight: (0.0, 0.0, "g".into()),
            volume: (0.0, 0.0, "ml".into()),
            density: (0.0, "g".into(), 1.0, "l".into()),
            density_roasted: (0.0, "g".into(), 1.0, "l".into()),
            moisture_greens: 0.0,
            moisture_roasted: 0.0,
            roasted_defects_weight: 0.0,
            greens_temp: 0.0,
            beansize_min: 0,
            beansize_max: 0,
            whole_color: 0.0,
            ground_color: 0.0,
            color_system: String::new(),
            lcd_decimal_places: true,
            batch_counter: -1,
            batch_prefix: String::new(),
            roast_batch_prefix: String::new(),
            roast_batch_nr: 0,
            roast_batch_pos: 1,
            flag_on: false,
            computed: BTreeMap::new(),
        }
    }
}

/// `previewmode` of `generateFilename`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMode {
    /// A real save (`0`).
    Save,
    /// Preview while recording (`1`).
    Recording,
    /// Preview while not recording (`2`).
    NotRecording,
}

/// The autosave settings (`qmc.autosave*`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AutosaveSettings {
    /// `autosaveflag`.
    pub enabled: bool,
    pub path: String,
    /// `autosavealsopath`: where the image goes, if not the same as `path`.
    pub also_path: String,
    /// `autosaveprefix`: overrides the batch prefix when not empty.
    pub prefix: String,
    /// `autosaveaddtorecentfilesflag`.
    pub add_to_recent: bool,
    /// `autosaveimage`: also save an image next to the `.alog`.
    pub image: bool,
    /// `autosaveimageformat`: one of PDF, PDF Report, SVG, CSV, JSON, Excel, Orbiter, or a raster format.
    pub image_format: String,
}

/// One side effect of an autosave, in the order Python performs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutosaveEvent {
    /// `serialize(path, profile)`: the `.alog` is written.
    Alog { path: String },
    /// `setCurrentFile(path, add)`: the recent-files list is updated when `add` is set.
    Recent { path: String, add: bool },
    /// `fileCleanSignal.emit()`: the recorder is cleared.
    Clean,
    /// An image export. `method` and `args` are the call `autosave()` makes in Python.
    Image { method: &'static str, args: Vec<String> },
}

const DELIMITER: char = '~';
const FILENAME_FORBIDDEN: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// `removeDisallowedFilenameChars`.
pub fn remove_disallowed_filename_chars(name: &str) -> String {
    name.chars().filter(|c| !FILENAME_FORBIDDEN.contains(c)).collect()
}

/// `generateFilename(prefix, previewmode)`: the `.alog` file name for a prefix.
pub fn generate_filename(state: &RoastState, prefix: &str, preview: PreviewMode) -> String {
    let date = |d: &RoastDate| d.qt("yy-MM-dd_hhmm");
    let mut filename = if prefix.is_empty() {
        // The title stands in for the prefix when it is set and not the default title.
        let title = if !state.title.is_empty() && state.title != "Roaster Scope" { state.title.clone() } else { String::new() };
        if !title.is_empty() {
            format!("{title}_{}", date(&state.roast_date))
        } else {
            date(&state.roast_date)
        }
    } else {
        parse_prefix(prefix, state, preview)
    };
    filename.push_str(".alog");
    py::strip(&remove_disallowed_filename_chars(&filename)).to_string()
}

/// `parseAutosaveprefix(fn, previewmode)`. Fields are `~name` (any ASCII case), with `'...'`
/// and `"..."` sections shown or hidden by the recording state. When Python would raise, the
/// text is returned as far as it got.
pub fn parse_prefix(fn_in: &str, state: &RoastState, preview: PreviewMode) -> String {
    if !fn_in.contains(DELIMITER) {
        return format!("{fn_in}_{}", state.roast_date.qt("yy-MM-dd_hhmm"));
    }
    let text = fn_in.replace('\n', "");
    let recording_preview = preview == PreviewMode::Recording;
    let bnr = if (state.flag_on || recording_preview) && state.batch_counter != -1 {
        state.batch_counter + 1
    } else {
        state.roast_batch_nr
    };
    let Some(fields) = fields(state, bnr, preview) else {
        return text;
    };
    let show_on = match preview {
        PreviewMode::Recording => true,
        PreviewMode::Save => state.flag_on,
        PreviewMode::NotRecording => false,
    };
    let show_off = match preview {
        PreviewMode::NotRecording => true,
        PreviewMode::Save => !state.flag_on,
        PreviewMode::Recording => false,
    };
    let mut text = py::strip_quoted(&text, '\'', show_on);
    text = py::strip_quoted(&text, '"', show_off);
    for (name, value) in &fields {
        // A template with a bad escape makes re.sub raise, even when nothing matches.
        let has_backslash = value.contains('\\');
        if has_backslash && py::expand_template(value, "").is_err() {
            return text;
        }
        let replaced = py::replace_field(&text, name, |matched| {
            if has_backslash {
                py::expand_template(value, matched)
            } else {
                Ok(value.clone())
            }
        });
        match replaced {
            Ok(next) => text = next,
            Err(()) => return text,
        }
    }
    text
}

/// The field table of `parseAutosaveprefix`. Order matters: the first name that matches
/// wins, and the replacements are made one name at a time. `None` when Python raises here
/// (a zero `green_density`), which makes `parseAutosaveprefix` return the unprocessed text.
fn fields(state: &RoastState, bnr: i64, _preview: PreviewMode) -> Option<Vec<(&'static str, String)>> {
    let cp = |k: &str| state.computed.get(k).copied();
    let has = |k: &str| state.computed.contains_key(k);
    let drop = py::drop_trailing_zero;
    let repr = py::repr;
    let rd = &state.roast_date;
    let zero_or = |k: &str| cp(k).map_or("0".to_string(), |v| repr(v));
    let setdecimal = |raw: f64| {
        drop(&if state.lcd_decimal_places { py::fixed(raw, 1) } else { py::fixed(raw, 0) })
    };
    let setdecimal_or_zero = |k: &str| setdecimal(cp(k).unwrap_or(0.0));
    let drop_or_zero = |k: &str| cp(k).map_or("0".to_string(), |v| drop(&repr(v)));
    let first_line = |s: &str| s.split('\n').next().unwrap_or("").to_string();
    let take = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let beans = first_line(&state.beans);
    let roasting = first_line(&state.roasting_notes);
    let cupping = first_line(&state.cupping_notes);

    let fcs_long = match cp("FCs_time") {
        Some(t) => {
            let (m, s) = py::divmod(t, 60.0);
            format!("{:02}_{:02}", m as i64, s as i64)
        }
        None => "00_00".into(),
    };
    let drop_long = match cp("DROP_time") {
        Some(t) => {
            let (m, s) = py::divmod(t, 60.0);
            format!("{:02}_{:02}", m as i64, s as i64)
        }
        None => "00_00".into(),
    };
    let (devtime, devtime_long, dtr) = match (cp("DROP_time"), cp("FCs_time")) {
        (Some(d), Some(f)) if d > 0.0 && d > f => {
            let v = (d - f) as i64;
            (v.to_string(), format!("{:02}_{:02}", v / 60, v % 60), repr(py::float2float(100.0 * (d - f) / d, 1)))
        }
        _ => ("0".into(), "00_00".into(), "0.0".into()),
    };
    let density_loss = match (cp("green_density"), cp("roasted_density")) {
        (Some(g), Some(r)) => {
            if g == 0.0 {
                return None;
            }
            drop(&repr(py::float2float(100.0 * (g - r) / g, 1)))
        }
        _ => "0".into(),
    };
    let rdl = cp("roast_defects_loss");
    let wl = cp("weight_loss");
    let date = |f: &str| rd.qt(f);
    let (w0, w1, wu) = (&state.weight.0, &state.weight.1, &state.weight.2);
    let rbatch = &state.roast_batch_prefix;

    let mut f: Vec<(&'static str, String)> = vec![
        ("batch_long", format!("{rbatch}{bnr} ({})", state.roast_batch_pos)),
        ("batchprefix", rbatch.clone()),
        ("batchcounter", bnr.to_string()),
        ("batchposition", state.roast_batch_pos.to_string()),
        ("batch", format!("{rbatch}{bnr}")),
        ("title", state.title.clone()),
        ("datetime_long", date("yyyy-MM-dd_hhmm")),
        ("datetime", date("yy-MM-dd_hhmm")),
        ("date_long", date("yyyy-MM-dd")),
        ("date", date("yy-MM-dd")),
        ("time", date("hhmm")),
        ("operator", state.operator.clone()),
        ("organization", state.organization.clone()),
        ("machine", state.roaster_type.clone()),
        ("capacity", drop(&repr(state.roaster_size))),
        ("drumspeed", state.drum_speed.clone()),
        ("mode", state.mode.clone()),
        ("test", if has("test") && has("finish_phase_delta_temp") { setdecimal_or_zero("finish_phase_delta_temp") } else { setdecimal(0.0) }),
        ("weightloss", drop_or_zero("weight_loss")),
        ("volumegain", drop_or_zero("volume_gain")),
        ("densityloss", drop(&density_loss)),
        ("moistureloss", drop_or_zero("moisture_loss")),
        ("weightunits", wu.to_lowercase()),
        ("weight", drop(&repr(*w0))),
        ("volumeunits", state.volume.2.clone()),
        ("volume", drop(&repr(state.volume.0))),
        ("densityunits", format!("{}_{}", state.density.1, state.density.3)),
        ("density", drop(&repr(state.density.0))),
        ("moisture", drop(&repr(state.moisture_greens))),
        ("defectsweight", drop(&repr(py::float2float(state.roasted_defects_weight, 3)))),
        ("yield", drop(&repr(py::float2float(w1 - state.roasted_defects_weight, 1)))),
        ("defectsloss", drop(&zero_or("roast_defects_loss"))),
        ("totalloss", drop(&repr(rdl.unwrap_or(0.0) + wl.unwrap_or(0.0)))),
        ("beans_line", beans.clone()),
        ("beans_10", take(&beans, 10)),
        ("beans_15", take(&beans, 15)),
        ("beans_20", take(&beans, 20)),
        ("beans_25", take(&beans, 25)),
        ("beans_30", take(&beans, 30)),
        ("beans", take(&beans, 30)),
        ("roastedweight", drop(&repr(py::float2float(*w1, 1)))),
        ("roastedvolume", drop(&repr(py::float2float(state.volume.1, 1)))),
        ("roasteddensity", drop(&repr(py::float2float(state.density_roasted.0, 1)))),
        ("roastedmoisture", drop(&repr(py::float2float(state.moisture_roasted, 1)))),
        ("colorwhole", py::float2str(state.whole_color)),
        ("colorground", py::float2str(state.ground_color)),
        ("colorsystem", state.color_system.clone()),
        ("screenmax", state.beansize_max.to_string()),
        ("screenmin", state.beansize_min.to_string()),
        ("greenstemp", drop(&repr(py::float2float(state.greens_temp, 1)))),
        ("ambtemp", drop_or_zero("ambient_temperature")),
        ("ambhumidity", drop_or_zero("ambient_humidity")),
        ("ambpressure", drop_or_zero("ambient_pressure")),
        ("aucbase", drop_or_zero("AUCbase")),
        ("auc", drop_or_zero("AUC")),
        ("chargeet", setdecimal_or_zero("CHARGE_ET")),
        ("chargebt", setdecimal_or_zero("CHARGE_BT")),
        ("fcset", setdecimal_or_zero("FCs_ET")),
        ("fcsbt", setdecimal_or_zero("FCs_BT")),
        ("fcstime_long", fcs_long),
        ("fcstime", cp("FCs_time").map_or("0".into(), |t| (t as i64).to_string())),
        ("dropet", setdecimal_or_zero("DROP_ET")),
        ("dropbt", setdecimal_or_zero("DROP_BT")),
        ("droptime_long", drop_long),
        ("droptime", cp("DROP_time").map_or("0".into(), |t| (t as i64).to_string())),
        ("devtime_long", devtime_long),
        ("devtime", devtime),
        ("dtr", dtr),
        ("dryphasedeltatemp", setdecimal_or_zero("dry_phase_delta_temp")),
        ("midphasedeltatemp", setdecimal_or_zero("mid_phase_delta_temp")),
        ("finishphasedeltatemp", setdecimal_or_zero("finish_phase_delta_temp")),
        ("roastingnotes_line", roasting.clone()),
        ("roastingnotes_10", take(&roasting, 10)),
        ("roastingnotes_15", take(&roasting, 15)),
        ("roastingnotes_20", take(&roasting, 20)),
        ("roastingnotes_25", take(&roasting, 25)),
        ("roastingnotes_30", take(&roasting, 30)),
        ("cuppingnotes_line", cupping.clone()),
        ("cuppingnotes_10", take(&cupping, 10)),
        ("cuppingnotes_15", take(&cupping, 15)),
        ("cuppingnotes_20", take(&cupping, 20)),
        ("cuppingnotes_25", take(&cupping, 25)),
        ("cuppingnotes_30", take(&cupping, 30)),
        ("roastweight", drop(&repr(py::float2float(*w1, 1)))),
        ("roastvolume", drop(&repr(py::float2float(state.volume.1, 1)))),
        ("roastdensity", drop(&repr(py::float2float(state.density_roasted.0, 1)))),
        ("roastmoisture", drop(&repr(py::float2float(state.moisture_roasted, 1)))),
        ("yyyy", date("yyyy")),
        ("yy", date("yy")),
        ("mmm", date("MMM")),
        ("mm", date("MM")),
        ("ddd", date("ddd")),
        ("dd", date("dd")),
        ("hour", date("hh")),
        ("minute", date("mm")),
        ("currtime", state.now.qt("yy-MM-dd_hhmmss")),
    ];
    // Energy values are printed as Python floats, with no trailing-zero stripping.
    for (name, key) in [
        ("btubatch", "BTU_batch"),
        ("co2batch", "CO2_batch"),
        ("btupreheat", "BTU_preheat"),
        ("co2preheat", "CO2_preheat"),
        ("btubbp", "BTU_bbp"),
        ("co2bbp", "CO2_bbp"),
        ("bturoast", "BTU_roast"),
        ("co2roast", "CO2_roast"),
        ("co2batchpergreenkg", "CO2_batch_per_green_kg"),
        ("co2roastpergreenkg", "CO2_roast_per_green_kg"),
        ("btubatchpergreenkg", "BTU_batch_per_green_kg"),
        ("bturoastpergreenkg", "BTU_roast_per_green_kg"),
        ("effbatch", "KWH_batch_per_green_kg"),
        ("effroast", "KWH_roast_per_green_kg"),
    ] {
        f.push((name, zero_or(key)));
    }
    Some(f)
}

/// `automaticsave` prefix: the autosave prefix if set, else the batch prefix and number.
pub fn automatic_prefix(settings: &AutosaveSettings, state: &RoastState) -> String {
    if !settings.prefix.is_empty() {
        settings.prefix.clone()
    } else if state.batch_counter > -1 && state.roast_batch_nr > 0 {
        format!("{}{}", state.batch_prefix, state.roast_batch_nr)
    } else {
        state.batch_prefix.clone()
    }
}

/// `os.path.join` for POSIX paths, with `name` never absolute.
fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// The image export `autosave()` makes for a format and a base path (no extension).
pub fn image_event(format: &str, base: &str) -> AutosaveEvent {
    let (method, args): (&'static str, Vec<String>) = match format {
        "PDF" => ("saveVectorGraph", vec![".pdf".into(), base.into()]),
        "PDF Report" => ("roastReport", vec![format!("{base}.pdf")]),
        "SVG" => ("saveVectorGraph", vec![".svg".into(), base.into()]),
        "CSV" => ("exportCSV", vec![format!("{base}.csv")]),
        "JSON" => ("exportJSON", vec![format!("{base}.json")]),
        "Excel" => ("exportExcel", vec![format!("{base}.xlsx")]),
        "Orbiter" => ("exportOrbiterROP", vec![format!("{base}.zip")]),
        other => ("resizeImgToSize", vec!["0".into(), "0".into(), other.into(), base.into()]),
    };
    AutosaveEvent::Image { method, args }
}

/// `automaticsave(interactive)`: what a roast autosave does, given the settings, the state
/// and which directories exist. `dir_exists` answers `QDir.setCurrent(path)`.
pub fn plan_automatic_save(
    settings: &AutosaveSettings,
    state: &RoastState,
    interactive: bool,
    dir_exists: impl Fn(&str) -> bool,
) -> Vec<AutosaveEvent> {
    let mut events = Vec::new();
    if !settings.enabled {
        return events;
    }
    if settings.path.is_empty() {
        // Without a path the recorder is cleared, unless the user asked for the save.
        if !interactive {
            events.push(AutosaveEvent::Clean);
        }
        return events;
    }
    let prefix = automatic_prefix(settings, state);
    let filename = generate_filename(state, &prefix, PreviewMode::Save);
    let alog_path = join(&settings.path, &filename);
    if dir_exists(&settings.path) {
        events.push(AutosaveEvent::Alog { path: alog_path.clone() });
        events.push(AutosaveEvent::Recent { path: alog_path, add: settings.add_to_recent });
        events.push(AutosaveEvent::Clean);
    }
    // The image is written even when the .alog was not, and only when not recording.
    if settings.image && !state.flag_on {
        let dir = if settings.also_path.is_empty() { &settings.path } else { &settings.also_path };
        let mut other = join(dir, &filename);
        if let Some(stem) = other.strip_suffix(".alog") {
            other = stem.to_string();
        }
        events.push(image_event(&settings.image_format, &other));
    }
    events
}
