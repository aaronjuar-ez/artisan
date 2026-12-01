//! Recording configuration. Mirrors the `qmc` attributes of `canvas.py` that the
//! live engine reads. Defaults follow the Python `__init__` values.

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
            auto_charge_mode: Sensitivity::Standard,
            auto_drop_mode: Sensitivity::Standard,
            phases,
            phases_button: true,
            tp_max_roast_time: 120.0,
            finish_all_lcd: true,
            phases_lcd_mode: PhasesLcdMode::Percent,
            lcd_decimals: false,
        }
    }
}
