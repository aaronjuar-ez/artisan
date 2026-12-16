//! The energy statistics line: `statisticsmode` 2 (total energy and CO2 of the batch) and 3
//! (energy and CO2 of the roast only). These are the text `tgraphcanvas.writecharacteristics`
//! writes under the chart in canvas.py (`elif self.statisticsmode == 2` at line 15895 and
//! `elif self.statisticsmode == 3` at line 15957).
//!
//! The numbers come from [`calc_energy_use`], the same calculation as `calcEnergyuse`. Modes 0
//! and 1 live in `artisan-profile`'s `stats` module and are not handled here.
//!
//! The labels are passed in already translated, as Qt would give them. Two things Python does to
//! them are kept here: the `CO2` to `CO₂` subscript (see [`EnergyLineOptions::graph_font`]) and
//! nothing else. Python also runs the Roast label through `__dijkstra_to_ascii` (unidecode) when
//! the graph font is 1, 9 or 10; that conversion is not ported, so the caller applies it.
//!
//! Checked against the Python code run on `src/test/data/profile1.alog` and modified copies
//! (`tests/reference/gen_energy_line_cases.py`, `tests/energy_line_reference.rs`).

use crate::energy::{calc_energy_use, convert_heat, py_pos, EnergyMetrics, EnergyProfile, EnergySettings, ENERGY_UNITS};
use artisan_pyliteral::Value;
use artisan_units::{right_to_left, scale_float2string};
use indexmap::IndexMap;

/// `statisticsmode` values 2 and 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EnergyLineMode {
    /// Mode 2: total energy and CO2 of the batch (`BTU_batch`, `CO2_batch`).
    #[default]
    Total,
    /// Mode 3: energy and CO2 of the roast only (`BTU_roast`, `CO2_roast`).
    Roast,
}

/// The translated labels the line uses. The defaults are the English texts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnergyLineLabels {
    /// `QApplication.translate('GroupBox','Energy')`.
    pub energy: String,
    /// `QApplication.translate('GroupBox','CO2')`, before the subscript.
    pub co2: String,
    /// `__dijkstra_to_ascii(QApplication.translate('Label','Roast'))`, as it is to be drawn.
    pub roast: String,
}

impl Default for EnergyLineLabels {
    fn default() -> Self {
        Self {
            energy: "Energy".to_string(),
            co2: "CO2".to_string(),
            roast: "Roast".to_string(),
        }
    }
}

/// The settings that change the energy line.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyLineOptions {
    /// Whether the line is written at all (`statisticsflags[3]`).
    pub show: bool,
    /// Which of the two energy modes to write.
    pub mode: EnergyLineMode,
    /// `energyresultunit_setup`: index into the energy units (`energyunits`). Python indexes the
    /// list, so negative values count from the end; an out of range index gives `None`, as the
    /// Python `IndexError` leaves the line unchanged.
    pub result_unit: i64,
    /// `locale_str`. Arabic, Persian and Hebrew are written right to left.
    pub locale: String,
    /// `graphfont`. Fonts 0 and 3 get the `CO₂` subscript.
    pub graph_font: i64,
    /// True on Windows releases older than 10 (`int(platform.release()) < 10`), which get no
    /// subscript. The caller decides this from the platform.
    pub legacy_windows: bool,
    /// The translated labels.
    pub labels: EnergyLineLabels,
}

impl Default for EnergyLineOptions {
    /// Artisan's defaults: statistics on, mode 2, BTU, English, graph font 0, not legacy Windows.
    fn default() -> Self {
        Self {
            show: true,
            mode: EnergyLineMode::Total,
            result_unit: 0,
            locale: "en".to_string(),
            graph_font: 0,
            legacy_windows: false,
            labels: EnergyLineLabels::default(),
        }
    }
}

/// The text of the energy line, or `None` when Python writes no new line.
///
/// `profile` holds the keys `calcEnergyuse` reads (see [`EnergyProfile::from_profile`]), and
/// `settings` the energy tab settings (see [`EnergySettings::apply_profile`]). `None` is returned
/// when the line is off, when the roast has no CHARGE (`timeindex[0] > -1` fails), when the
/// result unit index is out of range, or when the profile cannot be read.
///
/// When the energy calculation fails or has no time data, Python's `energymetrics` is an empty
/// dict. Mode 2 then shows zeros with units (`0BTU`, `0g`). Mode 3 shows bare `0` for the energy
/// and the CO2 (no unit), which is what Python prints.
pub fn energy_statistics_line(
    profile: &IndexMap<String, Value>,
    settings: &EnergySettings,
    opts: &EnergyLineOptions,
) -> Option<String> {
    if !opts.show {
        return None;
    }
    let ep = EnergyProfile::from_profile(profile).ok()?;
    let ti0 = ep.timeindex[py_pos(ep.timeindex.len(), 0)?];
    if ti0 <= -1 {
        return None;
    }
    let unit = ENERGY_UNITS[py_pos(ENERGY_UNITS.len(), opts.result_unit)?];
    let rtl = right_to_left(&opts.locale);
    let metrics = calc_energy_use(settings, &ep, "").metrics;
    let co2_label = co2_label(&opts.labels.co2, opts.graph_font, opts.legacy_windows);
    let energy_label = opts.labels.energy.as_str();
    let roast_label = opts.labels.roast.as_str();

    Some(match opts.mode {
        EnergyLineMode::Total => total_line(metrics.as_ref(), unit, rtl, energy_label, &co2_label),
        EnergyLineMode::Roast => roast_line(metrics.as_ref(), unit, rtl, energy_label, &co2_label, roast_label),
    })
}

/// `statisticsmode == 2`: the batch totals.
fn total_line(
    metrics: Option<&EnergyMetrics>,
    unit: &str,
    rtl: bool,
    energy_label: &str,
    co2_label: &str,
) -> String {
    // `energymetrics.get(key, 0)`: a missing key is zero
    let (btu, co2, kwh_per_kg, co2_per_kg) = metrics.map_or((0.0, 0.0, 0.0, 0.0), |m| {
        (m.btu_batch, m.co2_batch, m.kwh_batch_per_green_kg, m.co2_batch_per_green_kg)
    });
    let energy_per_kg = energy_per_kg_label(kwh_per_kg, rtl);
    let co2_per_kg = co2_per_kg_label(co2_per_kg, rtl);
    let total_energy = scale(convert_heat(btu, "BTU", unit));
    let co2_batch = co2_batch_text(co2, rtl);
    if rtl {
        format!("{co2_per_kg}{co2_batch} :{co2_label}   {energy_per_kg}{unit}{total_energy} :{energy_label}")
    } else {
        format!("{energy_label}: {total_energy}{unit}{energy_per_kg}   {co2_label}: {co2_batch}{co2_per_kg}")
    }
}

/// `statisticsmode == 3`: the roast only. Without metrics Python falls back to a bare `0`.
fn roast_line(
    metrics: Option<&EnergyMetrics>,
    unit: &str,
    rtl: bool,
    energy_label: &str,
    co2_label: &str,
    roast_label: &str,
) -> String {
    let (kwh_per_kg, co2_per_kg) = metrics.map_or((0.0, 0.0), |m| (m.kwh_roast_per_green_kg, m.co2_roast_per_green_kg));
    let energy_per_kg = energy_per_kg_label(kwh_per_kg, rtl);
    let co2_per_kg = co2_per_kg_label(co2_per_kg, rtl);
    // `'BTU_roast' in energymetrics` and `'CO2_roast' in energymetrics`
    let total_energy = metrics.map_or_else(|| "0".to_string(), |m| scale(convert_heat(m.btu_roast, "BTU", unit)));
    let co2_roast = metrics.map_or_else(|| "0".to_string(), |m| co2_batch_text(m.co2_roast, rtl));
    if rtl {
        format!("{co2_per_kg}{co2_roast} :{co2_label} {roast_label}    {energy_per_kg}{unit}{total_energy}:{energy_label} {roast_label}")
    } else {
        format!("{roast_label} {energy_label}: {total_energy}{unit}{energy_per_kg}    {roast_label} {co2_label}: {co2_roast}{co2_per_kg}")
    }
}

/// The CO2 label with the subscript Python adds (`replace('CO2','CO₂')`). It is written unless
/// the platform is a legacy Windows, and only for graph fonts 0 and 3.
fn co2_label(label: &str, graph_font: i64, legacy_windows: bool) -> String {
    if !legacy_windows && (graph_font == 0 || graph_font == 3) {
        label.replace("CO2", "CO\u{2082}")
    } else {
        label.to_string()
    }
}

/// `scaleFloat2String` as Python writes it. Python prints a NaN as `nan`; Rust would print `NaN`.
fn scale(n: f64) -> String {
    if n.is_nan() {
        "nan".to_string()
    } else {
        scale_float2string(n)
    }
}

/// `value unit` in left to right text, `unit value` in right to left text.
fn unit_text(unit: &str, number: &str, rtl: bool) -> String {
    if rtl {
        format!("{unit} {number}")
    } else {
        format!("{number} {unit}")
    }
}

/// `not (x > 0)` in Python: false for NaN too, so NaN gets no per-kilogram figure.
fn not_positive(x: f64) -> bool {
    x.is_nan() || x <= 0.0
}

/// The bracketed per-kilogram figure after the total. Python's padding is two spaces before
/// it in left to right text and two after it in right to left text.
fn bracket(text: &str, rtl: bool) -> String {
    if rtl {
        format!("({text})  ")
    } else {
        format!("  ({text})")
    }
}

/// `energyPerKgCoffeeLabel`: Wh/kg below 1 kWh/kg, kWh/kg otherwise. Empty when the value is not
/// positive (no weight), which includes NaN.
fn energy_per_kg_label(kwh_per_kg: f64, rtl: bool) -> String {
    if not_positive(kwh_per_kg) {
        return String::new();
    }
    let text = if kwh_per_kg < 1.0 {
        unit_text("Wh/kg", &scale(kwh_per_kg * 1000.0), rtl)
    } else {
        unit_text("kWh/kg", &scale(kwh_per_kg), rtl)
    };
    bracket(&text, rtl)
}

/// `CO2perKgCoffeeLabel`: g/kg below 1000 g/kg, kg/kg otherwise. Empty when not positive.
fn co2_per_kg_label(g_per_kg: f64, rtl: bool) -> String {
    if not_positive(g_per_kg) {
        return String::new();
    }
    let text = if g_per_kg < 1000.0 {
        unit_text("g/kg", &scale(g_per_kg), rtl)
    } else {
        unit_text("kg/kg", &scale(g_per_kg / 1000.0), rtl)
    };
    bracket(&text, rtl)
}

/// The batch or roast CO2 in grams, or kilograms from 1000 g up. Python puts the unit after
/// the number in left to right text and before it in right to left text.
fn co2_batch_text(co2_g: f64, rtl: bool) -> String {
    let (number, unit) = if co2_g < 1000.0 {
        (scale(co2_g), "g")
    } else {
        (scale(co2_g / 1000.0), "kg")
    };
    if rtl {
        format!("{unit}{number}")
    } else {
        format!("{number}{unit}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn co2_subscript_only_on_fonts_0_and_3() {
        assert_eq!(co2_label("CO2", 0, false), "CO\u{2082}");
        assert_eq!(co2_label("CO2", 3, false), "CO\u{2082}");
        assert_eq!(co2_label("CO2", 1, false), "CO2");
        assert_eq!(co2_label("CO2", 0, true), "CO2");
    }

    #[test]
    fn nan_is_written_as_python_writes_it() {
        assert_eq!(scale(f64::NAN), "nan");
        assert_eq!(scale(f64::INFINITY), "inf");
        assert_eq!(scale(0.0), "0");
    }

    #[test]
    fn per_kg_thresholds() {
        // 0.5 kWh/kg is written as Wh/kg, 1 kWh/kg is not
        assert_eq!(energy_per_kg_label(0.5, false), "  (500 Wh/kg)");
        assert_eq!(energy_per_kg_label(1.0, false), "  (1 kWh/kg)");
        assert_eq!(energy_per_kg_label(0.0, false), "");
        // 999 g/kg is written as g/kg, 1000 g/kg as kg/kg
        assert_eq!(co2_per_kg_label(999.0, false), "  (999 g/kg)");
        assert_eq!(co2_per_kg_label(1000.0, false), "  (1 kg/kg)");
        assert_eq!(co2_per_kg_label(1000.0, true), "(kg/kg 1)  ");
    }

    #[test]
    fn batch_co2_units() {
        assert_eq!(co2_batch_text(0.0, false), "0g");
        assert_eq!(co2_batch_text(999.0, false), "999g");
        assert_eq!(co2_batch_text(1500.0, false), "1.5kg");
        assert_eq!(co2_batch_text(1500.0, true), "kg1.5");
    }
}
