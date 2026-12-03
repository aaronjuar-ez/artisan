//! When the app asks the recorder for a reading. Pure: the caller supplies the time.

use std::time::Duration;

/// Shortest period the scheduler accepts, so a zero interval cannot spin the frame loop.
pub const MIN_PERIOD: Duration = Duration::from_millis(10);

/// Decides when one reading is due, one per period.
#[derive(Debug, Clone, PartialEq)]
pub struct TickScheduler {
    period: Duration,
    next: Option<Duration>,
}

impl TickScheduler {
    pub fn new(period: Duration) -> Self {
        Self {
            period: period.max(MIN_PERIOD),
            next: None,
        }
    }

    /// Forgets the schedule, so the next call is due at once.
    pub fn reset(&mut self) {
        self.next = None;
    }

    /// True when a reading is due at `now`. A due reading schedules the next one a full period
    /// after `now`, so missed periods do not produce a burst of readings.
    pub fn due(&mut self, now: Duration) -> bool {
        match self.next {
            Some(next) if now < next => false,
            _ => {
                self.next = Some(now + self.period);
                true
            }
        }
    }

    /// Time from `now` until the next reading is due. Zero when one is due now or none is scheduled.
    pub fn wait(&self, now: Duration) -> Duration {
        self.next.map_or(Duration::ZERO, |next| next.saturating_sub(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: f64) -> Duration {
        Duration::from_secs_f64(x)
    }

    #[test]
    fn first_call_is_due_then_waits_one_period() {
        let mut sch = TickScheduler::new(s(1.0));
        assert!(sch.due(s(0.0)));
        assert!(!sch.due(s(0.0)));
        assert!(!sch.due(s(0.99)));
        assert!(sch.due(s(1.0)));
    }

    #[test]
    fn missed_periods_do_not_burst() {
        let mut sch = TickScheduler::new(s(1.0));
        assert!(sch.due(s(0.0)));
        assert!(sch.due(s(5.2)));
        assert!(!sch.due(s(5.3)));
        assert!(sch.due(s(6.2)));
    }

    #[test]
    fn wait_counts_down_to_the_next_reading() {
        let mut sch = TickScheduler::new(s(2.0));
        assert_eq!(sch.wait(s(0.0)), Duration::ZERO);
        sch.due(s(10.0));
        assert_eq!(sch.wait(s(10.5)), s(1.5));
        assert_eq!(sch.wait(s(13.0)), Duration::ZERO);
    }

    #[test]
    fn reset_makes_the_next_call_due() {
        let mut sch = TickScheduler::new(s(1.0));
        sch.due(s(0.0));
        sch.reset();
        assert!(sch.due(s(0.1)));
    }

    #[test]
    fn zero_period_is_clamped() {
        let mut sch = TickScheduler::new(Duration::ZERO);
        assert!(sch.due(s(0.0)));
        assert!(!sch.due(s(0.005)));
        assert!(sch.due(s(0.02)));
        assert_eq!(MIN_PERIOD, Duration::from_millis(10));
    }
}
