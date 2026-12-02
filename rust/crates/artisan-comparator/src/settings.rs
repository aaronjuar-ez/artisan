//! Application settings the comparator reads (`aw.qmc.*` in Python).

/// Settings that drive loading, smoothing, RoR, alignment and axis limits.
///
/// Field names follow the Python attributes they replace. Values must be supplied by
/// the caller; `Default` only gives typical starting values.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareSettings {
    /// Common temperature mode of the comparison, `'C'` or `'F'` (`qmc.mode`).
    pub mode: char,
    /// Temperature smoothing window (`curvefilter`). RoR uses twice this value.
    pub curve_filter: usize,
    /// `optimalSmoothing`: optimal (true) or decay (false) smoothing.
    pub optimal_smoothing: bool,
    /// Median filter length for dropout removal (`median_filter_factor`).
    pub median_filter_factor: usize,
    /// Median-filter dropouts before smoothing (`filterDropOuts`).
    pub filter_drop_outs: bool,
    /// Fill short temperature gaps on load (`interpolateDropsflag`).
    pub interpolate_drops: bool,
    /// Show the roast curves (`compareRoast`).
    pub compare_roast: bool,
    /// Show the before-batch (BBP) part (`compareBBP`).
    pub compare_bbp: bool,
    /// Alignment event (`compareAlignEvent`): 0 CHARGE, 1 TP, 2 DRY, 3 FCs, 4 FCe,
    /// 5 SCs, 6 SCe, 7 DROP.
    pub align_event: usize,
    /// Map special-event values onto the 0..100 range (`clampEvents`).
    pub clamp_events: bool,
    /// Temperature of the 100 % event level (`step100temp`), if set.
    pub step100_temp: Option<f64>,
    /// First phase temperature (`phases[0]`), used when `step100_temp` is unset.
    pub phase0: f64,
    /// Lower y limit of the temperature axis (`ylimit_min`).
    pub ylimit_min: f64,
    /// RoR sample distance for ET and BT (`deltaETsamples`, `deltaBTsamples`).
    pub delta_et_samples: usize,
    pub delta_bt_samples: usize,
    /// RoR smoothing window for ET and BT (`deltaETfilter`, `deltaBTfilter`).
    pub delta_et_filter: usize,
    pub delta_bt_filter: usize,
    /// Median filter length used in the RoR path (`median_filter_factor_RoR`).
    pub median_filter_factor_ror: usize,
    /// Polynomial RoR instead of endpoint differences (`polyfitRoRcalc`).
    pub polyfit_ror: bool,
    /// Limit RoR values to the range below (`RoRlimitFlag`).
    pub ror_limit_flag: bool,
    /// Lower RoR bound (`RoRlimitm`), upper bound (`RoRlimit`), and the magnitude cap (`maxRoRlimit`).
    pub ror_limit_m: f64,
    pub ror_limit: f64,
    pub max_ror_limit: f64,
    /// Live recording "flag" state (`qmc.flagon`). Disables dropout filtering for RoR.
    pub flag_on: bool,
    /// Decimals for percentages in tooltips (`percent_decimals`).
    pub percent_decimals: i64,
    /// Fit the time axis to the profiles (`autotimex`).
    pub auto_timex: bool,
    /// Fit the RoR axis to the profiles (`autodeltaxET`, `autodeltaxBT`).
    pub auto_delta_et: bool,
    pub auto_delta_bt: bool,
    /// English UI locale: changes the ordinal suffix in "Roast of the Day".
    pub english_locale: bool,
}

impl Default for CompareSettings {
    fn default() -> Self {
        Self {
            mode: 'C',
            curve_filter: 7,
            optimal_smoothing: true,
            median_filter_factor: 3,
            filter_drop_outs: false,
            interpolate_drops: true,
            compare_roast: true,
            compare_bbp: false,
            align_event: 0,
            clamp_events: false,
            step100_temp: None,
            phase0: 150.0,
            ylimit_min: 0.0,
            delta_et_samples: 5,
            delta_bt_samples: 5,
            delta_et_filter: 5,
            delta_bt_filter: 5,
            median_filter_factor_ror: 3,
            polyfit_ror: true,
            ror_limit_flag: false,
            ror_limit_m: -50.0,
            ror_limit: 50.0,
            max_ror_limit: 50.0,
            flag_on: false,
            percent_decimals: 1,
            auto_timex: true,
            auto_delta_et: false,
            auto_delta_bt: false,
            english_locale: true,
        }
    }
}
