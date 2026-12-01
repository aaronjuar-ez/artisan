//! Smoothing, RoR, events, phases and statistics. STUB: to be implemented.
use crate::{AnalysisSettings, RoastAnalysis, RoastSeries, RoastStatistics};
use artisan_profile::Profile;

pub(crate) fn analyze(_p: &Profile, settings: &AnalysisSettings) -> RoastAnalysis {
    let n = f64::NAN;
    RoastAnalysis {
        series: RoastSeries { time_s: vec![], et: vec![], bt: vec![], ror_et: vec![], ror_bt: vec![] },
        events: vec![],
        phases: vec![],
        statistics: RoastStatistics {
            total_time_s: n, charge_bt: n, charge_et: n, turning_point_time_s: n, turning_point_bt: n,
            dry_end_time_s: n, fc_start_time_s: n, drop_time_s: n, drop_bt: n, drop_et: n,
            dtr_percent: n, mean_ror_bt: n, auc: n, weight_loss_percent: n,
        },
        unit: settings.unit,
    }
}
