//! The message history (Python `messagehist`, shown by the Message History dialog in logs.py):
//! the last 100 messages, each stamped with the local time when it was shown.

use std::collections::VecDeque;

/// Python keeps at most 100 messages (main.py:11509).
pub const MESSAGE_LOG_LEN: usize = 100;

/// The kept messages, oldest first.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MessageLog {
    entries: VecDeque<String>,
}

impl MessageLog {
    /// Appends `message` stamped `hh:mm:ss.zzz ` (main.py:11511-11512), dropping the oldest past
    /// [`MESSAGE_LOG_LEN`].
    pub fn push(&mut self, stamp: &str, message: &str) {
        if self.entries.len() >= MESSAGE_LOG_LEN {
            self.entries.pop_front();
        }
        self.entries.push_back(format!("{stamp} {message}"));
    }

    /// The messages newest first, each with its number: the newest has the highest, as
    /// `messageDlg.update_log` writes them (logs.py:147-150).
    pub fn numbered(&self) -> Vec<(usize, &str)> {
        let n = self.entries.len();
        self.entries.iter().rev().enumerate().map(|(i, m)| (n - i, m.as_str())).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The local time as Python stamps messages: `hh:mm:ss.zzz`.
pub fn stamp_now() -> String {
    chrono::Local::now().format("%H:%M:%S%.3f").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_hundred_newest_first() {
        let mut log = MessageLog::default();
        assert!(log.is_empty());
        for i in 0..105 {
            log.push("12:00:00.000", &format!("m{i}"));
        }
        let lines = log.numbered();
        assert_eq!(lines.len(), MESSAGE_LOG_LEN);
        assert_eq!(lines[0], (100, "12:00:00.000 m104"));
        assert_eq!(lines[99], (1, "12:00:00.000 m5"));
    }

    #[test]
    fn stamps_have_milliseconds() {
        let s = stamp_now();
        assert_eq!(s.len(), 12, "{s}");
        assert_eq!(&s[8..9], ".");
    }
}
