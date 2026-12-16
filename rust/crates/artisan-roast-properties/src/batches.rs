//! Batch counter and batch numbering, as a pure state machine.
//!
//! Ported from `tgraphcanvas.incBatchCounter` and `decBatchCounter` in `canvas.py`, and from
//! `batchDlg.batchChanged` in `batches.py`. A batch counter of `-1` means the batch counter
//! system is inactive. Reading and writing the application and profile settings is left to the
//! caller: the methods return the values that Python stores in the `Batch` settings group.

/// `roastepoch_timeout` in `canvas.py`: a gap of this many seconds starts a new roasting session.
pub const ROAST_SESSION_TIMEOUT: i64 = 90 * 60;

/// Gap used when a DROP is recorded (`incBatchCounter`): 1.5 hours, the same as the timeout.
pub const INC_SESSION_GAP: i64 = 5400;

/// Largest value of the batch counter spin box (`setRange(0, 999999)`).
pub const COUNTER_MAX: i64 = 999_999;

/// Values stored to the `Batch` settings group after a counter change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchSettings {
    pub batchcounter: i64,
    pub batchsequence: i64,
    /// Only written by `incBatchCounter`.
    pub lastroastepoch: Option<i64>,
}

/// Batch numbering state of the application and of the roast being recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchState {
    /// Global batch counter (`qmc.batchcounter`); `-1` disables the batch counter system.
    pub batchcounter: i64,
    /// Prefix that is shown before the counter (`qmc.batchprefix`).
    pub batchprefix: String,
    /// Global position in the sequence of batches of one session (`qmc.batchsequence`).
    pub batchsequence: i64,
    /// Batch number of the current roast; 0 when the counter system is inactive.
    pub roastbatchnr: i64,
    /// Position of the current roast in its session (`roastbatchpos`).
    pub roastbatchpos: i64,
    /// Prefix of the current roast (`roastbatchprefix`).
    pub roastbatchprefix: String,
    /// Epoch of the last roast (`lastroastepoch`), in seconds.
    pub lastroastepoch: i64,
    /// Epoch of the current roast (`roastepoch`), in seconds.
    pub roastepoch: i64,
    /// `neverUpdateBatchCounter`: the counter is not changed by loading a settings file.
    pub never_update_counter: bool,
    /// `aw.simulator`: while simulating, no counter is changed.
    pub simulator: bool,
}

impl BatchState {
    /// Initial state for a roast starting at `roastepoch`, as `tgraphcanvas.__init__` sets it.
    pub fn new(roastepoch: i64) -> Self {
        BatchState {
            batchcounter: 0,
            batchprefix: "#".into(),
            batchsequence: 1,
            roastbatchnr: 0,
            roastbatchpos: 1,
            roastbatchprefix: "#".into(),
            lastroastepoch: roastepoch - ROAST_SESSION_TIMEOUT - 1,
            roastepoch,
            never_update_counter: false,
            simulator: false,
        }
    }

    /// `batchDlg.batchChanged`: applies the batch dialog.
    ///
    /// When the counter is enabled the spin box value is used (clamped to `0..=999999`).
    /// When it is disabled the counter becomes `-1` and the sequence restarts at 1.
    pub fn apply_batch_dialog(&mut self, prefix: &str, enabled: bool, counter: i64, never_overwrite: bool) {
        self.batchprefix = prefix.to_string();
        if enabled {
            self.batchcounter = counter.clamp(0, COUNTER_MAX);
        } else {
            self.batchcounter = -1;
            self.batchsequence = 1;
        }
        self.never_update_counter = never_overwrite;
    }

    /// Sets the epoch of the current roast (at the start of a roast).
    pub fn set_roastepoch(&mut self, roastepoch: i64) {
        self.roastepoch = roastepoch;
    }

    /// `tgraphcanvas.incBatchCounter`: called when a roast is registered (DROP).
    ///
    /// Returns the settings to store when the counter was incremented.
    pub fn inc_batch_counter(&mut self) -> Option<BatchSettings> {
        if !self.simulator {
            // a DROP more than 1.5 h after the last one starts a new session
            if self.lastroastepoch + INC_SESSION_GAP < self.roastepoch {
                self.batchsequence = 1;
            } else {
                self.batchsequence += 1;
            }
            self.roastbatchpos = self.batchsequence;
        }
        self.lastroastepoch = self.roastepoch;
        if self.batchcounter > -1 && !self.simulator {
            self.batchcounter += 1;
            self.roastbatchnr = self.batchcounter;
            self.roastbatchprefix = self.batchprefix.clone();
            Some(BatchSettings {
                batchcounter: self.batchcounter,
                batchsequence: self.batchsequence,
                lastroastepoch: Some(self.lastroastepoch),
            })
        } else {
            self.roastbatchnr = 0;
            None
        }
    }

    /// `tgraphcanvas.decBatchCounter`: called when a roast is undone.
    ///
    /// Returns the settings to store when the counter was decremented.
    pub fn dec_batch_counter(&mut self) -> Option<BatchSettings> {
        if !self.simulator {
            if self.lastroastepoch + ROAST_SESSION_TIMEOUT < self.roastepoch {
                self.batchsequence = 1;
            } else if self.batchsequence > 1 {
                self.batchsequence -= 1;
            }
            self.roastbatchpos = self.batchsequence;
        }
        if self.batchcounter > -1 && !self.simulator {
            self.batchcounter -= 1;
            self.roastbatchnr = 0;
            Some(BatchSettings {
                batchcounter: self.batchcounter,
                batchsequence: self.batchsequence,
                lastroastepoch: None,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_session_starts_at_one() {
        let mut s = BatchState::new(1_000_000);
        s.apply_batch_dialog("#", true, 7, false);
        assert_eq!(s.inc_batch_counter().map(|b| (b.batchcounter, b.batchsequence)), Some((8, 1)));
        assert_eq!((s.roastbatchnr, s.roastbatchpos, s.roastbatchprefix.as_str()), (8, 1, "#"));
        // second roast within 1.5 h is part of the same session
        s.set_roastepoch(1_000_000 + 600);
        s.inc_batch_counter();
        assert_eq!((s.roastbatchnr, s.roastbatchpos), (9, 2));
    }

    #[test]
    fn disabled_counter_numbers_nothing() {
        let mut s = BatchState::new(1_000_000);
        s.apply_batch_dialog("#", false, 7, false);
        assert_eq!(s.batchcounter, -1);
        assert!(s.inc_batch_counter().is_none());
        assert_eq!(s.roastbatchnr, 0);
    }

    #[test]
    fn counter_is_clamped_to_spin_box_range() {
        let mut s = BatchState::new(0);
        s.apply_batch_dialog("B", true, 2_000_000, true);
        assert_eq!(s.batchcounter, COUNTER_MAX);
        assert!(s.never_update_counter);
    }
}
