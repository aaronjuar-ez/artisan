//! Artisan commands: the `;`-separated command language that event buttons, sliders and
//! alarms use to drive the recorder (`eventaction_internal`, action 20). This module only
//! parses. [`crate::live::LiveSession::run_artisan_command`] carries the operations out.

use artisan_alarms::EventMark;

/// One parsed command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `button(ON)`: starts monitoring if it is off.
    On,
    /// `button(START)`: starts recording if it is off.
    Start,
    /// `button(OFF)`: stops monitoring, and with it any recording.
    Off,
    /// `button(CHARGE)` and the other event names: marks the event if the recorder's guard allows.
    Mark(EventMark),
    /// `alarm(n,bool)`: arms or disarms alarm `n` (one-based).
    AlarmEnabled { number: i64, enabled: bool },
    /// `alarms(bool)`: `false` silences alarm actions. Alarms still fire and show their message.
    AlarmsEnabled(bool),
    /// A well-formed command the GUI does not run yet. Holds the command text.
    Unsupported(String),
    /// A command whose arguments do not parse. Holds the command text.
    Malformed(String),
}

/// Parses a full command string. Commands are separated by `;`. Empty pieces do nothing.
pub fn parse(text: &str) -> Vec<Op> {
    text.split(';')
        .map(str::trim)
        .filter(|cs| !cs.is_empty())
        .map(parse_one)
        .collect()
}

fn parse_one(cs: &str) -> Op {
    if let Some(arg) = call(cs, "button") {
        return match arg.trim() {
            "ON" => Op::On,
            "START" => Op::Start,
            "OFF" => Op::Off,
            "CHARGE" => Op::Mark(EventMark::Charge),
            "DRY" => Op::Mark(EventMark::Dry),
            "FCs" => Op::Mark(EventMark::FcStart),
            "FCe" => Op::Mark(EventMark::FcEnd),
            "SCs" => Op::Mark(EventMark::ScStart),
            "SCe" => Op::Mark(EventMark::ScEnd),
            "DROP" => Op::Mark(EventMark::Drop),
            "COOL" => Op::Mark(EventMark::Cool),
            // Includes `button(n,bool)`, which sets a button's style. The GUI does not show styles.
            _ => Op::Unsupported(cs.to_owned()),
        };
    }
    if let Some(arg) = call(cs, "alarm") {
        let parts: Vec<&str> = arg.split(',').collect();
        return match parts.as_slice() {
            [number, enabled] => match number.trim().parse::<i64>() {
                Ok(number) => Op::AlarmEnabled {
                    number,
                    enabled: to_bool(enabled),
                },
                Err(_) => Op::Malformed(cs.to_owned()),
            },
            _ => Op::Malformed(cs.to_owned()),
        };
    }
    if let Some(arg) = call(cs, "alarms") {
        return Op::AlarmsEnabled(to_bool(arg));
    }
    Op::Unsupported(cs.to_owned())
}

/// The argument of `name(...)`, or `None` if `cs` is another command.
fn call<'a>(cs: &'a str, name: &str) -> Option<&'a str> {
    cs.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')')
}

/// Artisan's boolean words, case-insensitive.
pub fn to_bool(text: &str) -> bool {
    matches!(text.trim().to_ascii_lowercase().as_str(), "yes" | "true" | "t" | "1")
}

/// Splits a program command line into the program and its arguments. Whitespace separates
/// words, and double quotes group words that contain spaces. The command is not run by a shell.
pub fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                in_word = true;
            }
            c if c.is_whitespace() && !quoted => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            c => {
                current.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(current);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_names_map_to_recorder_operations() {
        assert_eq!(parse("button(ON)"), vec![Op::On]);
        assert_eq!(parse("button(START)"), vec![Op::Start]);
        assert_eq!(parse("button(OFF)"), vec![Op::Off]);
        assert_eq!(parse("button(CHARGE)"), vec![Op::Mark(EventMark::Charge)]);
        assert_eq!(parse("button(FCs)"), vec![Op::Mark(EventMark::FcStart)]);
        assert_eq!(parse("button(COOL)"), vec![Op::Mark(EventMark::Cool)]);
    }

    #[test]
    fn sequences_split_on_semicolons_and_skip_empty_pieces() {
        assert_eq!(
            parse(" button(DRY) ; ;button(DROP);"),
            vec![Op::Mark(EventMark::Dry), Op::Mark(EventMark::Drop)]
        );
        assert!(parse(" ; ").is_empty());
    }

    #[test]
    fn alarm_commands_read_number_and_boolean() {
        assert_eq!(parse("alarm(3,True)"), vec![Op::AlarmEnabled { number: 3, enabled: true }]);
        assert_eq!(parse("alarm( 2 , no )"), vec![Op::AlarmEnabled { number: 2, enabled: false }]);
        assert_eq!(parse("alarm(x,true)"), vec![Op::Malformed("alarm(x,true)".into())]);
        assert_eq!(parse("alarm(1)"), vec![Op::Malformed("alarm(1)".into())]);
    }

    #[test]
    fn alarms_command_reads_the_boolean() {
        assert_eq!(parse("alarms(false)"), vec![Op::AlarmsEnabled(false)]);
        assert_eq!(parse("alarms(1)"), vec![Op::AlarmsEnabled(true)]);
    }

    #[test]
    fn other_commands_are_unsupported_with_their_text() {
        assert_eq!(parse("pidSV(55)"), vec![Op::Unsupported("pidSV(55)".into())]);
        assert_eq!(parse("button(2,true)"), vec![Op::Unsupported("button(2,true)".into())]);
        assert_eq!(parse("resetCanvasColor"), vec![Op::Unsupported("resetCanvasColor".into())]);
    }

    #[test]
    fn to_bool_accepts_artisan_words() {
        for yes in ["yes", "TRUE", "t", "1", " True "] {
            assert!(to_bool(yes), "{yes}");
        }
        for no in ["no", "false", "0", "", "2"] {
            assert!(!to_bool(no), "{no}");
        }
    }

    #[test]
    fn split_words_groups_quoted_arguments() {
        assert_eq!(split_words("  notify  -t 'x' "), vec!["notify", "-t", "'x'"]);
        assert_eq!(split_words(r#"say "hello world" now"#), vec!["say", "hello world", "now"]);
        assert_eq!(split_words(r#""" a"#), vec!["", "a"]);
        assert!(split_words("   ").is_empty());
    }
}
