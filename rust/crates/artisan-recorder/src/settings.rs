//! Recording configuration. Mirrors the `qmc` attributes of `canvas.py` that the
//! live engine reads. Defaults follow the Python `__init__` values.

use artisan_mathexpr::{Context, Expr, ParseError};

/// Temperature unit of the readings (Python `qmc.mode`, `'C'` or `'F'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TempMode {
    #[default]
    C,
    F,
}

impl TempMode {
    /// The one-letter form used in `.alog` files.
    pub fn as_char(self) -> char {
        match self {
            TempMode::C => 'C',
            TempMode::F => 'F',
        }
    }
}

/// Detection sensitivity for the automatic CHARGE and DROP events
/// (Python `autoChargeMode` / `autoDropMode`, 0 = Standard, 1 = Sensitive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sensitivity {
    #[default]
    Standard,
    Sensitive,
}

impl Sensitivity {
    pub(crate) fn row(self) -> usize {
        match self {
            Sensitivity::Standard => 0,
            Sensitivity::Sensitive => 1,
        }
    }
}

/// Display mode of the phase LCDs (Python `phasesLCDmode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhasesLcdMode {
    Time,
    #[default]
    Percent,
    Temp,
}

/// A symbolic formula of Artisan (Python `ETfunction`, `extramathexpression1`, ...).
///
/// The text is parsed once, when the formula is built. A parse error is kept, so the caller can
/// show it, and the formula then evaluates to -1 as Artisan's `eval_math_expression` does.
/// Blank text means "no formula": Artisan checks `.strip()` first and leaves the value alone.
#[derive(Debug, Clone, Default)]
pub struct MathFormula {
    source: String,
    /// `None` for blank text.
    parsed: Option<Result<Expr, ParseError>>,
}

impl MathFormula {
    /// Parses `source`.
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let parsed = if source.trim().is_empty() {
            None
        } else {
            Some(Expr::parse(&source))
        };
        Self { source, parsed }
    }

    /// The formula text as given.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// True when the text is empty or only whitespace (no formula is applied).
    pub fn is_blank(&self) -> bool {
        self.parsed.is_none()
    }

    /// The parse error, if the text is not a formula this crate can evaluate.
    pub fn error(&self) -> Option<&ParseError> {
        match &self.parsed {
            Some(Err(e)) => Some(e),
            _ => None,
        }
    }

    /// The parsed formula, if it parsed.
    pub fn expr(&self) -> Option<&Expr> {
        match &self.parsed {
            Some(Ok(e)) => Some(e),
            _ => None,
        }
    }

    /// Value for one sample: -1 when the formula does not parse. Blank formulas are never
    /// evaluated, so callers check [`is_blank`](Self::is_blank) first.
    pub(crate) fn eval(&self, ctx: &Context) -> f64 {
        match &self.parsed {
            Some(Ok(e)) => e.eval(ctx),
            _ => -1.0,
        }
    }
}

/// Equal when the text is equal (the parse follows from the text).
impl PartialEq for MathFormula {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

/// The math formulas of one extra device (Python `extramathexpression1[i]` and `[2][i]`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExtraDeviceMath {
    /// The device is `+Virtual` (Python `extradevices[i] == 25`). Its channels come from the
    /// formulas, and no input filter runs on them.
    pub virtual_device: bool,
    /// First channel (Python `extramathexpression1[i]`), bound to `Y(2i+3)` in formulas.
    pub expression1: MathFormula,
    /// Second channel (Python `extramathexpression2[i]`), bound to `Y(2i+4)` in formulas.
    pub expression2: MathFormula,
}

/// Every setting the live engine reads. Build one with [`RecorderSettings::new`] and
/// adjust the fields, or use the defaults for the given temperature mode.
#[derive(Debug, Clone, PartialEq)]
pub struct RecorderSettings {
    /// Temperature unit of all readings.
    pub mode: TempMode,
    /// Sampling interval in seconds (Python `delay / 1000`).
    pub interval: f64,
    /// Swap the ET and BT channels of the main device (Python `swapETBT`).
    pub swap_et_bt: bool,
    /// Skip the input filters, for devices whose channels are binary or special
    /// (Python `dummy_or_special_device`).
    pub skip_input_filter: bool,
    /// Length of the smoothing window for the curves (Python `curvefilter`).
    pub curve_filter: usize,
    /// Delta RoR smoothing length in the UI scale (Python `deltaETfilter`).
    pub delta_et_filter: usize,
    /// Delta RoR smoothing length in the UI scale (Python `deltaBTfilter`).
    pub delta_bt_filter: usize,
    /// Time span in seconds that one ET delta covers (Python `deltaETspan`).
    pub delta_et_span: f64,
    /// Time span in seconds that one BT delta covers (Python `deltaBTspan`).
    pub delta_bt_span: f64,
    /// Remove readings that repeat the previous one (Python `dropDuplicates`).
    pub drop_duplicates: bool,
    /// Maximum difference that counts as a duplicate (Python `dropDuplicatesLimit`).
    pub drop_duplicates_limit: f64,
    /// Reject readings outside `[min_temp, max_temp]` (Python `minmaxLimits`).
    pub min_max_limits: bool,
    /// Lower bound for `min_max_limits`.
    pub min_temp: f64,
    /// Upper bound for `min_max_limits`.
    pub max_temp: f64,
    /// Remove spikes (Python `dropSpikes`).
    pub drop_spikes: bool,
    /// Largest acceptable change in RoR between readings (Python `filterDropOut_spikeRoR_dRoR_limit`).
    pub spike_ror_limit: f64,
    /// Show the RoR only inside `(lower, upper)`; `None` disables the display limit.
    pub ror_display_limits: Option<(f64, f64)>,
    /// Detect CHARGE automatically.
    pub auto_charge: bool,
    /// Detect DROP automatically.
    pub auto_drop: bool,
    /// Detect DRY END automatically once BT reaches `phases[1]`.
    pub auto_dry: bool,
    /// Detect FC START automatically once BT reaches `phases[2]`.
    pub auto_fcs: bool,
    /// Run the CHARGE timer: a CHARGE press `charge_timer_period` seconds after each START
    /// (Python `chargeTimerFlag`). Read at START; the timer is not cancelled by STOP.
    pub charge_timer: bool,
    /// Seconds after START at which the CHARGE timer fires (Python `chargeTimerPeriod`). The
    /// UI offers 0 to 60; 0 fires at once. Only used when `charge_timer` is set.
    pub charge_timer_period: i64,
    /// Mark the TP on the chart when it is recognized or triggered (Python `markTPflag`). The
    /// TP index is kept either way; see [`Recorder::trigger_tp`](crate::Recorder::trigger_tp).
    pub mark_tp: bool,
    /// Sensitivity of CHARGE detection (Python `autoChargeMode`).
    pub auto_charge_mode: Sensitivity,
    /// Sensitivity of DROP detection (Python `autoDropMode`).
    pub auto_drop_mode: Sensitivity,
    /// Target temperatures for DRY END and FC START (Python `phases`, index 1 and 2 used).
    pub phases: [i64; 4],
    /// Manual DRY and FC buttons update `phases` (Python `phasesbuttonflag`).
    pub phases_button: bool,
    /// Seconds after CHARGE at which TP is registered if not yet found (Python `TP_max_roasttime`).
    pub tp_max_roast_time: f64,
    /// Show the ALL FINISHING LCD mode once DRY and FC START are set (Python `phasesLCDmode_all[2]`).
    pub finish_all_lcd: bool,
    /// Display mode of the phase LCDs.
    pub phases_lcd_mode: PhasesLcdMode,
    /// Show LCD values with one decimal (Python `LCDdecimalplaces`).
    pub lcd_decimals: bool,
    /// Symbolic adjustment of ET, applied before the input filters (Python `ETfunction`).
    pub et_function: MathFormula,
    /// Symbolic adjustment of BT (Python `BTfunction`). It sees the ET result of `et_function`.
    pub bt_function: MathFormula,
    /// Symbolic function of the ΔET, applied before its smoothing (Python `DeltaETfunction`).
    pub delta_et_function: MathFormula,
    /// Symbolic function of the ΔBT (Python `DeltaBTfunction`). It sees the ΔET result.
    pub delta_bt_function: MathFormula,
    /// Formulas of the extra devices, by device index. Devices without an entry have no formulas.
    pub extra_math: Vec<ExtraDeviceMath>,
}

impl RecorderSettings {
    /// Python defaults for the given temperature mode and sampling interval (seconds).
    pub fn new(mode: TempMode, interval: f64) -> Self {
        let (phases, drop_limit, tmin, tmax, spike) = match mode {
            TempMode::C => ([150, 150, 200, 230], 0.54, 0.0, 700.0, 4.2),
            TempMode::F => ([300, 300, 390, 450], 0.97, 0.0, 1292.0, 7.0),
        };
        Self {
            mode,
            interval,
            swap_et_bt: false,
            skip_input_filter: false,
            curve_filter: 3,
            delta_et_filter: 7,
            delta_bt_filter: 7,
            delta_et_span: 20.0,
            delta_bt_span: 20.0,
            drop_duplicates: false,
            drop_duplicates_limit: drop_limit,
            min_max_limits: false,
            min_temp: tmin,
            max_temp: tmax,
            drop_spikes: false,
            spike_ror_limit: spike,
            ror_display_limits: Some(match mode {
                TempMode::C => (-10.0, 45.0),
                TempMode::F => (-18.0, 81.0),
            }),
            auto_charge: true,
            auto_drop: true,
            auto_dry: false,
            auto_fcs: false,
            charge_timer: false,
            charge_timer_period: 0,
            mark_tp: true,
            auto_charge_mode: Sensitivity::Standard,
            auto_drop_mode: Sensitivity::Standard,
            phases,
            phases_button: true,
            tp_max_roast_time: 120.0,
            finish_all_lcd: true,
            phases_lcd_mode: PhasesLcdMode::Percent,
            lcd_decimals: false,
            et_function: MathFormula::default(),
            bt_function: MathFormula::default(),
            delta_et_function: MathFormula::default(),
            delta_bt_function: MathFormula::default(),
            extra_math: Vec::new(),
        }
    }

    /// Every formula that does not parse, with the Python key it is saved under (for example
    /// `ETfunction` or `extramathexpression2[1]`). Those formulas evaluate to -1.
    pub fn formula_errors(&self) -> Vec<(String, ParseError)> {
        let mut out = Vec::new();
        let main = [
            ("ETfunction", &self.et_function),
            ("BTfunction", &self.bt_function),
            ("DeltaETfunction", &self.delta_et_function),
            ("DeltaBTfunction", &self.delta_bt_function),
        ];
        for (key, f) in main {
            if let Some(e) = f.error() {
                out.push((key.to_string(), e.clone()));
            }
        }
        for (i, m) in self.extra_math.iter().enumerate() {
            if let Some(e) = m.expression1.error() {
                out.push((format!("extramathexpression1[{i}]"), e.clone()));
            }
            if let Some(e) = m.expression2.error() {
                out.push((format!("extramathexpression2[{i}]"), e.clone()));
            }
        }
        out
    }
}
