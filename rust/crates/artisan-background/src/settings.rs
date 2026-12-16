//! Application settings that influence how a background profile is smoothed and
//! how its RoR (delta) curves are computed. Defaults match `canvas.py`.

/// Smoothing and RoR parameters, as held by Artisan's `tgraphcanvas`.
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundSettings {
    /// `curvefilter`: smoothing window length in samples.
    pub curvefilter: usize,
    /// `optimalSmoothing`: use the optimal smoother instead of decay smoothing.
    pub optimal_smoothing: bool,
    /// `polyfitRoRcalc`: compute RoR by polynomial fits.
    pub polyfit_ror: bool,
    /// `median_filter_factor`: median filter length for the temperature curves.
    pub median_filter_factor: usize,
    /// `median_filter_factor_RoR`: median filter length for the RoR curves.
    pub median_filter_factor_ror: usize,
    /// `filterDropOuts`: remove dropouts before smoothing.
    pub filter_dropouts: bool,
    /// `interpolateDropsflag`: fill short gaps in the loaded curves.
    pub interpolate_drops: bool,
    /// `deltaETfilter` / `deltaBTfilter`.
    pub delta_et_filter: usize,
    pub delta_bt_filter: usize,
    /// `deltaETspan` / `deltaBTspan` in seconds.
    pub delta_et_span: f64,
    pub delta_bt_span: f64,
    /// Sample counts used when the background has no sampling interval
    /// (`self.deltaETsamples` / `self.deltaBTsamples`).
    pub fallback_delta_et_samples: usize,
    pub fallback_delta_bt_samples: usize,
    /// `RoRlimitFlag`: whether RoR values outside the limits are dropped.
    pub ror_limit_flag: bool,
    /// Exclusive RoR limits, already combined as `max(-maxRoRlimit, RoRlimitm)`
    /// and `min(maxRoRlimit, RoRlimit)` in Python.
    pub ror_limit_min: f64,
    pub ror_limit_max: f64,
}

impl Default for BackgroundSettings {
    fn default() -> Self {
        Self {
            curvefilter: 3,
            optimal_smoothing: false,
            polyfit_ror: false,
            median_filter_factor: 5,
            median_filter_factor_ror: 3,
            filter_dropouts: true,
            interpolate_drops: true,
            delta_et_filter: 7,
            delta_bt_filter: 7,
            delta_et_span: 20.0,
            delta_bt_span: 20.0,
            fallback_delta_et_samples: 20,
            fallback_delta_bt_samples: 20,
            ror_limit_flag: true,
            ror_limit_min: -10.0,
            ror_limit_max: 45.0,
        }
    }
}
