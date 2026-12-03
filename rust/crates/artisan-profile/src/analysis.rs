//! Roast analysis over the raw series of a profile, ported from `main.py`
//! (`findTP`/`findTPint`, `findDryEnd`, `RoR`, `profileAUC`) and `canvas.py`
//! (`calcStatistics`). Private to the crate.

use crate::computed::AucBegin;
use crate::util::{at, proper_temp, round_even, to_celsius};

/// The app-side settings that `profileAUC` reads (`AUCbegin`, `AUCbaseFlag`, `AUCbase`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct AucParams {
    pub begin: AucBegin,
    pub base_from_bt: bool,
    pub base: f64,
}

/// A profile's roast series plus the event indices (`timeindex`) into them.
pub(crate) struct Roast<'a> {
    pub timex: &'a [f64],
    /// ET (`temp1`).
    pub et: &'a [f64],
    /// BT (`temp2`).
    pub bt: &'a [f64],
    pub ti: [i64; 8],
    pub mode: char,
    /// BT temperature that marks the end of drying (`phases[1]`).
    pub dry_target: f64,
    pub greens_temp: f64,
    pub auc: AucParams,
}

impl Roast<'_> {
    fn len(&self) -> i64 {
        self.timex.len() as i64
    }

    /// The search window shared by `findTPint` and `findDryEnd`:
    /// `[start, end)`, cut at DROP, FCs and CHARGE.
    fn window(&self) -> (i64, i64) {
        let mut start = 0;
        let mut end = self.len();
        let eor = if self.ti[6] != 0 { self.ti[6] } else { end };
        if start < eor && eor < end {
            end = eor;
        }
        let fcs = if self.ti[2] != 0 { self.ti[2] } else { end };
        if start < fcs && fcs < end {
            end = fcs;
        }
        let sor = if self.ti[0] != -1 { self.ti[0] } else { start };
        if start < sor && sor < end {
            start = sor;
        }
        (start, end)
    }

    /// `findTPint`: index of the lowest positive BT before DROP/FCs, 0 if none.
    pub(crate) fn find_tp(&self) -> i64 {
        let (start, end) = self.window();
        let mut tp = 1000.0;
        let mut idx = 0;
        for i in (start..end).rev() {
            if let Some(t) = at(self.bt, i) {
                if t > 0.0 && t < tp {
                    tp = t;
                    idx = i;
                }
            }
        }
        idx
    }

    /// `findDryEnd`: index whose BT is closest to `dry_target`, searched after `tp`.
    pub(crate) fn find_dry_end(&self, tp: i64) -> i64 {
        let (mut start, end) = self.window();
        if start < tp && tp < end {
            start = tp;
        }
        let mut sd = 1000.0;
        let mut index = 0;
        for i in (start..end).rev() {
            if let Some(b) = at(self.bt, i) {
                let nsd = (b - self.dry_target).abs();
                if nsd < sd {
                    sd = nsd;
                    index = i;
                }
            }
        }
        index
    }

    /// `calcStatistics`: the dry end index and `[total, dry, mid, finish, cool]`
    /// phase durations in seconds. All zero when the roast is incomplete.
    pub(crate) fn calc_statistics(&self, tp: i64) -> (i64, [f64; 5]) {
        let zero = [0.0; 5];
        let n = self.len();
        let dry_end = if self.ti[1] != 0 {
            self.ti[1]
        } else {
            self.find_dry_end(tp)
        };
        let Some(dry_end_time) = at(self.timex, dry_end) else {
            return (dry_end, zero);
        };
        if self.ti[6] == 0 || self.ti[2] == 0 {
            return (dry_end, zero);
        }
        let start_time = if -1 < self.ti[0] && self.ti[0] < n {
            at(self.timex, self.ti[0]).unwrap_or(0.0)
        } else {
            0.0
        };
        let (Some(t6), Some(t2)) = (at(self.timex, self.ti[6]), at(self.timex, self.ti[2])) else {
            return (dry_end, zero);
        };
        let total = t6 - start_time;
        if total == 0.0 {
            return (dry_end, zero);
        }
        let cool = if self.ti[7] != 0 {
            match at(self.timex, self.ti[7]) {
                Some(t7) => t7 - t6,
                None => return (dry_end, zero),
            }
        } else {
            0.0
        };
        (
            dry_end,
            [
                total,
                dry_end_time - start_time,
                t2 - dry_end_time,
                t6 - t2,
                cool,
            ],
        )
    }

    /// `RoR`: `[dry, mid, finish]` rises in degrees per minute, then
    /// `[dry, mid, finish]` temperature deltas (-1 where not determinable).
    /// `None` where the Python code would raise.
    pub(crate) fn ror(&self, tp: i64, dry_end: i64, mid_s: f64, finish_s: f64) -> Option<[f64; 6]> {
        let temp = self.bt;
        let mut rc = [0.0_f64; 3];
        let mut dt = [-1.0_f64; 3];
        let n = self.len();
        let dry_bt = if -1 < dry_end {
            at(temp, dry_end)
        } else {
            None
        };
        let (lp, divisor) = match dry_bt {
            Some(_) if self.greens_temp > 0.0 => {
                let a = at(self.timex, dry_end)?;
                let z = at(self.timex, self.ti[0])?;
                (self.greens_temp, a - z)
            }
            Some(_) if dry_end != 0 && -1 < tp && tp < dry_end && dry_end < n => {
                let lp = at(temp, tp)?;
                (lp, self.timex[dry_end as usize] - self.timex[tp as usize])
            }
            _ => (0.0, 0.0),
        };
        if let Some(b) = proper_temp(dry_bt) {
            if divisor != 0.0 {
                rc[0] = ((b - lp) / divisor) * 60.0;
                dt[0] = b - lp;
            }
        }
        if self.ti[2] != 0 {
            let fcs_bt = proper_temp(at(temp, self.ti[2]));
            if let (true, Some(b), Some(f2)) = (mid_s != 0.0, proper_temp(dry_bt), fcs_bt) {
                rc[1] = ((f2 - b) / mid_s) * 60.0;
                dt[1] = f2 - b;
            }
            if let (true, Some(f6), Some(f2)) =
                (finish_s != 0.0, proper_temp(at(temp, self.ti[6])), fcs_bt)
            {
                rc[2] = ((f6 - f2) / finish_s) * 60.0;
                dt[2] = f6 - f2;
            }
        }
        Some([rc[0], rc[1], rc[2], dt[0], dt[1], dt[2]])
    }

    /// `calcAUC`: area between `temp` and `base` (or, when `temp2` is given, between
    /// `temp` and `temp2`) over the interval ending at sample `i`.
    fn calc_auc(&self, base: f64, temp: &[f64], i: usize, temp2: Option<&[f64]>) -> f64 {
        let n = self.timex.len().min(temp.len());
        if self.timex.len() <= 1
            || temp.len() <= 1
            || i == 0
            || i >= n
            || temp[i] == -1.0
            || temp[i - 1] == -1.0
        {
            return 0.0;
        }
        let dt = self.timex[i] - self.timex[i - 1];
        let mut t1 = to_celsius(temp[i], self.mode);
        if t1 > 500.0 {
            t1 = 0.0;
        }
        let mut t2 = to_celsius(temp[i - 1], self.mode);
        if t2 > 500.0 {
            t2 = 0.0;
        }
        let ta = (t1.max(0.0) + t2.max(0.0)) / 2.0;
        match temp2 {
            Some(b) if b.len() >= 2 && b.len() > i => {
                let mut e1 = to_celsius(b[i], self.mode);
                if e1 > 500.0 {
                    e1 = 0.0;
                }
                let mut e2 = to_celsius(b[i - 1], self.mode);
                if e2 > 500.0 {
                    e2 = 0.0;
                }
                let ea = (e1.max(0.0) + e2.max(0.0)) / 2.0;
                (ta - ea).max(0.0) * dt
            }
            _ => (ta - base).max(0.0) * dt,
        }
    }

    /// `profileAUC`: `(ET-BT area, ET area, BT area, begin index)` in whole degree-minutes.
    pub(crate) fn ts(&self, start: Option<i64>, end: Option<i64>) -> (i64, i64, i64, i64) {
        self.ts_at(start, end, None)
    }

    /// `profileAUC` with the TP index the caller already has (`tp`). Python tests `if tp:`, so
    /// `Some(0)` counts as not given and the TP is searched again.
    pub(crate) fn ts_at(
        &self,
        start: Option<i64>,
        end: Option<i64>,
        tp: Option<i64>,
    ) -> (i64, i64, i64, i64) {
        let n = self.len();
        if (start == Some(0) && end == Some(0)) || start.is_some_and(|s| s < 0) || n == 0 {
            return (0, 0, 0, 0);
        }
        let tp_index = match tp.filter(|&t| t != 0) {
            Some(t) => t,
            None if self.auc.begin == AucBegin::Tp => self.find_tp(),
            None => -1,
        };
        let begin_idx = match self.auc.begin {
            AucBegin::Charge if self.ti[0] > -1 => self.ti[0],
            AucBegin::Tp if tp_index > -1 => tp_index,
            AucBegin::DryEnd if self.ti[1] > 0 => self.ti[1],
            AucBegin::FcStart if self.ti[2] > 0 => self.ti[2],
            _ => 0,
        };
        let st = start.unwrap_or(begin_idx);
        let end_eff = match end {
            Some(e) if e != 0 => e,
            _ => self.ti[6],
        };
        let ed = n.min(end_eff);
        let (base_et, base_bt) = if self.auc.base_from_bt {
            match (at(self.et, begin_idx), at(self.bt, begin_idx)) {
                (Some(a), Some(b)) => (a, b),
                _ => return (0, 0, 0, begin_idx),
            }
        } else {
            (self.auc.base, self.auc.base)
        };
        let rtet = to_celsius(base_et, self.mode);
        let rtbt = to_celsius(base_bt, self.mode);
        let (mut delta, mut et_sum, mut bt_sum) = (0.0, 0.0, 0.0);
        for i in st..ed {
            if i < 0 {
                continue;
            }
            let i = i as usize;
            et_sum += self.calc_auc(rtet, self.et, i, None);
            bt_sum += self.calc_auc(rtbt, self.bt, i, None);
            delta += self.calc_auc(rtbt, self.et, i, Some(self.bt));
        }
        (
            round_even(delta / 60.0) as i64,
            round_even(et_sum / 60.0) as i64,
            round_even(bt_sum / 60.0) as i64,
            begin_idx,
        )
    }
}
