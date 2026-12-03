//! Artisan commands: the `;`-separated command language that event buttons, sliders and
//! alarms use to drive the recorder (`eventaction_internal`, action 20). This module only
//! parses. [`crate::live::LiveSession::run_artisan_command`] carries the operations out.
//!
//! Python reads each piece in `main.py` (action 20). Arguments that do not read are reported as
//! `Could not read ...`; Python ignores them silently, with the exception only in its log.
//! Commands this module does not list are `Op::Unsupported`. PORTING_NOTES.md says why.

use std::time::Duration;

use artisan_alarms::EventMark;

/// One parsed command.
#[derive(Debug, Clone, PartialEq)]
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
    /// `keepON(bool)`: after OFF, switch ON again (`flagKeepON`). Only `yes`, `true`, `t`, `1`
    /// (any case) enable it, as main.py checks.
    KeepOn(bool),
    /// `button(n,bool)`, and `button(<word>)` other than the event names. Python sets a button's
    /// style or the state of the last pressed button. The GUI shows no button styles and does not
    /// port `$`, so this does nothing.
    ButtonStyle,
    /// `autoCHARGE(bool)`: turns automatic CHARGE detection on or off.
    AutoCharge(bool),
    /// `autoDROP(bool)`: turns automatic DROP detection on or off.
    AutoDrop(bool),
    /// `sleep(s)`: the commands after it wait `s` seconds. The GUI does not block.
    Sleep(Duration),
    /// `message(m)` and `notify(t[,m])`: text for the message line.
    Message(String),
    /// `popup(m[,t])`: the message line, and an alert for the WebLCD clients with timeout `t`
    /// seconds (0: none), as Python's `showAlarmPopup`.
    Popup(String, i64),
    /// `PIDon`.
    PidOn,
    /// `PIDoff`.
    PidOff,
    /// `PIDtoggle`.
    PidToggle,
    /// `pidmode(n)`: 0 manual, 1 ramp/soak, 2 background. Other numbers do nothing.
    PidMode(i64),
    /// `pidSV(v)`: sets the manual SV.
    PidSv(f64),
    /// `pidSVC(v)`: sets the manual SV from a value in Celsius.
    PidSvCelsius(f64),
    /// `adjustSV(d)`: adds `d` to the manual SV. Python's `int()` truncates the value first.
    AdjustSv(i64),
    /// `p-i-d(kp,ki,kd)`: the software PID gains.
    PidGains { kp: f64, ki: f64, kd: f64 },
    /// `pidSource(n)`: the software PID's process value. Stored as in `PidSettings` (1 BT, 2 ET).
    PidSource(u32),
    /// `pidLookahead(n)`: the background follow lookahead in seconds.
    PidLookahead(u32),
    /// `pidWeights(beta,gamma)`: the setpoint weights. `None` keeps the current weight.
    PidWeights { beta: Option<f64>, gamma: Option<f64> },
    /// `pidDerivativeLimit(n)`: the derivative limit (`pidDlimit`). Python reads a whole number
    /// and clamps it to 0 or above.
    PidDerivativeLimit(f64),
    /// `pidILF(x)`: the integral limit factor (`pidIlimitFactor`), clamped to 0 to 1.
    PidIntegralLimit(f64),
    /// `pidIWP(bool)`: advanced integral windup prevention. Any word other than the true words
    /// is false, and the command never fails.
    PidIwp(bool),
    /// `pidRS(n)` or `pidRS('label')`: loads stored ramp/soak set `n` (1-based) or the first set
    /// with that label into the software PID. Holds the text between the parentheses; the rules
    /// are `PidController::pid_rs_command`'s.
    PidRs(String),
    /// `alarmset(n)` or `alarmset('label')`: makes stored alarm set `n` (clamped to 0 to 9) or the
    /// first set with that label the alarms in use. Holds the text between the parentheses.
    AlarmSet(String),
    /// `tare(n)`: sets the tare of channel `n - 1` (0 ET, 1 BT, 2 and up the extra channels).
    /// `None` when `n` is below 1, which Python does not port (see PORTING_NOTES.md).
    Tare(Option<usize>),
    /// `replayLookahead(n)`: the playback lookahead in seconds.
    ReplayLookahead(i64),
    /// `playbackmode(n)`: 0 off, 1 time, 2 BT, 3 ET, 4 time/BT, 5 time/ET.
    PlaybackMode(i64),
    /// `playbackdropmode(n)`: 0 off, 1 time, 2 BT, 3 ET. Other numbers do nothing.
    PlaybackDropMode(i64),
    /// `playback(n,bool)`: playback of event type `n` (1 to 4).
    Playback { number: i64, enabled: bool },
    /// `ramp(n,bool)`: ramp playback of event type `n` (1 to 4).
    Ramp { number: i64, enabled: bool },
    /// A well-formed command the GUI does not run. Holds the command text.
    Unsupported(String),
    /// A command whose arguments do not read. Holds the command text.
    Malformed(String),
}

/// Splits a command string into its pieces. Commands are separated by `;`. Empty pieces do nothing.
pub fn pieces(text: &str) -> Vec<&str> {
    text.split(';').map(str::trim).filter(|cs| !cs.is_empty()).collect()
}

/// Parses one piece, after the `_` substitution of the caller.
pub fn parse_one(cs: &str) -> Op {
    let bad = || Op::Malformed(cs.to_owned());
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
            _ => Op::ButtonStyle,
        };
    }
    if let Some(arg) = call(cs, "alarm") {
        let parts: Vec<&str> = arg.split(',').collect();
        return match parts.as_slice() {
            [number, enabled] => match int(number) {
                Some(number) => Op::AlarmEnabled { number, enabled: bool_eval(enabled) },
                None => bad(),
            },
            _ => bad(),
        };
    }
    if let Some(arg) = call(cs, "keepON") {
        return Op::KeepOn(matches!(arg.to_lowercase().as_str(), "yes" | "true" | "t" | "1"));
    }
    if let Some(arg) = call(cs, "alarms") {
        return Op::AlarmsEnabled(to_bool(arg));
    }
    if let Some(arg) = call(cs, "autoCHARGE") {
        return Op::AutoCharge(to_bool(arg));
    }
    if let Some(arg) = call(cs, "autoDROP") {
        return Op::AutoDrop(to_bool(arg));
    }
    if let Some(arg) = call(cs, "sleep") {
        return match number(arg).and_then(|s| Duration::try_from_secs_f64(s).ok()) {
            Some(duration) => Op::Sleep(duration),
            None => bad(),
        };
    }
    if let Some(arg) = call(cs, "message") {
        return Op::Message(text_arg(arg));
    }
    if let Some(arg) = call(cs, "popup") {
        let parts: Vec<&str> = arg.split(',').collect();
        // Python shows nothing when the timeout does not read as a number.
        let timeout = match parts.get(1) {
            None => 0,
            Some(t) => match number(t) {
                None => return bad(),
                // A quoted message evals, so the timeout is `int(round(float(t)))`; an unquoted one
                // fails eval and the fallback takes `int(t)` (main.py:10063-10076).
                Some(v) if is_quoted(parts[0]) => round_half_even(v) as i64,
                Some(v) => v.trunc() as i64,
            },
        };
        return Op::Popup(text_arg(parts[0]), timeout);
    }
    if let Some(arg) = call(cs, "notify") {
        let parts: Vec<&str> = arg.split(',').collect();
        let title = text_arg(parts[0]);
        let message = parts.get(1).map(|m| text_arg(m)).unwrap_or_default();
        return Op::Message(if message.is_empty() { title } else { format!("{title}: {message}") });
    }
    match cs {
        "PIDon" => return Op::PidOn,
        "PIDoff" => return Op::PidOff,
        "PIDtoggle" => return Op::PidToggle,
        _ => {}
    }
    if let Some(arg) = call(cs, "pidmode") {
        return int(arg).map_or_else(bad, Op::PidMode);
    }
    if let Some(arg) = call(cs, "pidSVC") {
        return number(arg).map_or_else(bad, Op::PidSvCelsius);
    }
    if let Some(arg) = call(cs, "pidSV") {
        return number(arg).map_or_else(bad, Op::PidSv);
    }
    if let Some(arg) = call(cs, "adjustSV") {
        // Python evaluates the argument and then takes `int()`, which truncates toward zero.
        return number(arg).map_or_else(bad, |d| Op::AdjustSv(d.trunc() as i64));
    }
    if let Some(arg) = call(cs, "p-i-d") {
        let parts: Vec<&str> = arg.split(',').collect();
        return match parts.as_slice() {
            [kp, ki, kd] => match (number(kp), number(ki), number(kd)) {
                (Some(kp), Some(ki), Some(kd)) => Op::PidGains { kp, ki, kd },
                _ => bad(),
            },
            _ => bad(),
        };
    }
    if let Some(arg) = call(cs, "pidSource") {
        // Python counts sources from 0 (BT is 0); the PID settings count from 1.
        return int(arg)
            .and_then(|n| u32::try_from(n).ok())
            .and_then(|n| n.checked_add(1))
            .map_or_else(bad, Op::PidSource);
    }
    if let Some(arg) = call(cs, "pidLookahead") {
        return number(arg)
            .map(f64::round_ties_even)
            .filter(|r| (0.0..=f64::from(u32::MAX)).contains(r))
            .map_or_else(bad, |r| Op::PidLookahead(r as u32));
    }
    if let Some(arg) = call(cs, "pidWeights") {
        let parts: Vec<&str> = arg.split(',').collect();
        return match parts.as_slice() {
            [beta, gamma] => Op::PidWeights { beta: number(beta), gamma: number(gamma) },
            _ => bad(),
        };
    }
    if let Some(arg) = call(cs, "replayLookahead") {
        return number(arg)
            .map(|v| v.round_ties_even() as i64)
            .map_or_else(bad, Op::ReplayLookahead);
    }
    if let Some(arg) = call(cs, "playbackmode") {
        return int(arg).map_or_else(bad, Op::PlaybackMode);
    }
    if let Some(arg) = call(cs, "playbackdropmode") {
        return int(arg).map_or_else(bad, Op::PlaybackDropMode);
    }
    if let Some(arg) = call(cs, "pidDerivativeLimit") {
        return big_int(arg).map_or_else(bad, Op::PidDerivativeLimit);
    }
    if let Some(arg) = call(cs, "pidILF") {
        return float_literal(arg).map_or_else(bad, Op::PidIntegralLimit);
    }
    if let Some(arg) = call(cs, "pidIWP") {
        return Op::PidIwp(to_bool(arg));
    }
    if let Some(arg) = call(cs, "pidRS") {
        return Op::PidRs(arg.to_owned());
    }
    if let Some(arg) = call(cs, "alarmset") {
        return Op::AlarmSet(arg.to_owned());
    }
    if let Some(arg) = call(cs, "tare") {
        // Python passes `int(n) - 1` to setTare, so `tare(1.9)` is channel 0 (ET).
        return match number(arg) {
            Some(n) => Op::Tare((n.trunc() as i64).checked_sub(1).and_then(|c| usize::try_from(c).ok())),
            None => bad(),
        };
    }
    if let Some(arg) = call(cs, "playback") {
        return match arg.split(',').collect::<Vec<&str>>().as_slice() {
            [number_arg, enabled] => match int(number_arg) {
                Some(number) => Op::Playback { number, enabled: bool_eval(enabled) },
                None => bad(),
            },
            _ => bad(),
        };
    }
    if let Some(arg) = call(cs, "ramp") {
        return match arg.split(',').collect::<Vec<&str>>().as_slice() {
            [number_arg, enabled] => match int(number_arg) {
                Some(number) => Op::Ramp { number, enabled: bool_eval(enabled) },
                None => bad(),
            },
            _ => bad(),
        };
    }
    Op::Unsupported(cs.to_owned())
}

/// The argument of `name(...)`, or `None` if `cs` is another command.
fn call<'a>(cs: &'a str, name: &str) -> Option<&'a str> {
    cs.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')')
}

/// A whole number, as Python's `int()` reads one.
fn int(text: &str) -> Option<i64> {
    text.trim().parse().ok()
}

/// A plain finite number, as Python's `float()` or `eval()` reads one. Expressions such as
/// `1+1` are not evaluated, so they do not read.
fn number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A whole number as Python's `int()` reads one, kept as a float so that values past `i64`
/// still read.
fn big_int(text: &str) -> Option<f64> {
    let t = text.trim();
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

/// A decimal literal as Python's `float(eval(...))` reads one: digits, a point, an exponent and
/// signs. Words such as `inf` and `nan` do not read, as Python's `eval` fails on them. A literal
/// too large for a float reads as infinity, as in Python.
fn float_literal(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')) {
        return None;
    }
    t.parse().ok()
}

/// A quoted string (single or double quotes) without its quotes. Other text is used as typed.
fn is_quoted(raw: &str) -> bool {
    let t = raw.trim();
    t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
}

/// Python 3 `round()`: halves go to the even neighbour.
fn round_half_even(v: f64) -> f64 {
    let r = v.round();
    if (v - v.trunc()).abs() == 0.5 && r % 2.0 != 0.0 {
        r - v.signum()
    } else {
        r
    }
}

fn text_arg(raw: &str) -> String {
    let t = raw.trim();
    if is_quoted(t) {
        t[1..t.len() - 1].to_owned()
    } else {
        t.to_owned()
    }
}

/// Artisan's boolean words, case-insensitive.
pub fn to_bool(text: &str) -> bool {
    matches!(text.trim().to_ascii_lowercase().as_str(), "yes" | "true" | "t" | "1")
}

/// Python's `toBool(eval(...))` for the commands that evaluate their boolean: a number is true
/// unless it is zero, and otherwise the words of [`to_bool`] apply.
fn bool_eval(text: &str) -> bool {
    number(text).map_or_else(|| to_bool(text), |v| v != 0.0)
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

    fn parse(text: &str) -> Vec<Op> {
        pieces(text).into_iter().map(parse_one).collect()
    }

    fn malformed(text: &str) -> Vec<Op> {
        vec![Op::Malformed(text.into())]
    }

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
    fn button_styles_and_unknown_words_do_nothing() {
        assert_eq!(parse("button(2,true)"), vec![Op::ButtonStyle]);
        assert_eq!(parse("button(1)"), vec![Op::ButtonStyle]);
        assert_eq!(parse("button(STRAT)"), vec![Op::ButtonStyle]);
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
        assert_eq!(parse("alarm(1,2)"), vec![Op::AlarmEnabled { number: 1, enabled: true }]);
        assert_eq!(parse("alarm(x,true)"), malformed("alarm(x,true)"));
        assert_eq!(parse("alarm(1)"), malformed("alarm(1)"));
    }

    #[test]
    fn alarms_command_reads_the_boolean() {
        assert_eq!(parse("keepON(True)"), vec![Op::KeepOn(true)]);
        assert_eq!(parse("keepON(1)"), vec![Op::KeepOn(true)]);
        // main.py compares the raw text: " true" (with a space) and "2" disable.
        assert_eq!(parse("keepON( true)"), vec![Op::KeepOn(false)]);
        assert_eq!(parse("keepON(2)"), vec![Op::KeepOn(false)]);
        assert_eq!(parse("alarms(false)"), vec![Op::AlarmsEnabled(false)]);
        assert_eq!(parse("alarms(1)"), vec![Op::AlarmsEnabled(true)]);
    }

    #[test]
    fn auto_charge_and_drop_read_the_plain_words() {
        assert_eq!(parse("autoCHARGE(yes)"), vec![Op::AutoCharge(true)]);
        assert_eq!(parse("autoCHARGE(0)"), vec![Op::AutoCharge(false)]);
        assert_eq!(parse("autoCHARGE()"), vec![Op::AutoCharge(false)]);
        assert_eq!(parse("autoDROP(True)"), vec![Op::AutoDrop(true)]);
        assert_eq!(parse("autoDROP(off)"), vec![Op::AutoDrop(false)]);
    }

    #[test]
    fn sleep_reads_seconds() {
        assert_eq!(parse("sleep(1.5)"), vec![Op::Sleep(Duration::from_millis(1500))]);
        assert_eq!(parse("sleep(0)"), vec![Op::Sleep(Duration::ZERO)]);
        assert_eq!(parse("sleep(-1)"), malformed("sleep(-1)"));
        assert_eq!(parse("sleep(soon)"), malformed("sleep(soon)"));
        assert_eq!(parse("sleep(1e400)"), malformed("sleep(1e400)"));
    }

    #[test]
    fn message_takes_quoted_or_plain_text() {
        assert_eq!(parse("message(hello)"), vec![Op::Message("hello".into())]);
        assert_eq!(parse(r#"message("hi there")"#), vec![Op::Message("hi there".into())]);
        assert_eq!(parse("message('a,b')"), vec![Op::Message("a,b".into())]);
        assert_eq!(parse("message(a,b)"), vec![Op::Message("a,b".into())]);
        assert_eq!(parse("message()"), vec![Op::Message(String::new())]);
    }

    #[test]
    fn popup_needs_a_numeric_timeout_when_it_has_one() {
        assert_eq!(parse(r#"popup("Hi")"#), vec![Op::Popup("Hi".into(), 0)]);
        assert_eq!(parse("popup(Hi, 5)"), vec![Op::Popup("Hi".into(), 5)]);
        assert_eq!(parse("popup(Hi,2.5)"), vec![Op::Popup("Hi".into(), 2)]);
        assert_eq!(parse("popup(Hi,3.7)"), vec![Op::Popup("Hi".into(), 3)]);
        assert_eq!(parse(r#"popup("Hi",2.5)"#), vec![Op::Popup("Hi".into(), 2)]);
        assert_eq!(parse(r#"popup("Hi",3.5)"#), vec![Op::Popup("Hi".into(), 4)]);
        assert_eq!(parse(r#"popup("Hi",3.7)"#), vec![Op::Popup("Hi".into(), 4)]);
        assert_eq!(parse("popup(Hi, x)"), malformed("popup(Hi, x)"));
        assert_eq!(parse("popup(hello, world)"), malformed("popup(hello, world)"));
    }

    #[test]
    fn notify_joins_title_and_message() {
        assert_eq!(parse("notify(Title)"), vec![Op::Message("Title".into())]);
        assert_eq!(parse(r#"notify("A", "B")"#), vec![Op::Message("A: B".into())]);
        assert_eq!(parse("notify(A,)"), vec![Op::Message("A".into())]);
    }

    #[test]
    fn pid_switches_are_exact_names() {
        assert_eq!(parse("PIDon"), vec![Op::PidOn]);
        assert_eq!(parse("PIDoff"), vec![Op::PidOff]);
        assert_eq!(parse("PIDtoggle"), vec![Op::PidToggle]);
        assert_eq!(parse("pidon"), vec![Op::Unsupported("pidon".into())]);
        assert_eq!(parse("PIDon()"), vec![Op::Unsupported("PIDon()".into())]);
    }

    #[test]
    fn pidmode_reads_an_integer() {
        assert_eq!(parse("pidmode(2)"), vec![Op::PidMode(2)]);
        assert_eq!(parse("pidmode( 1 )"), vec![Op::PidMode(1)]);
        assert_eq!(parse("pidmode(7)"), vec![Op::PidMode(7)]);
        assert_eq!(parse("pidmode(1.0)"), malformed("pidmode(1.0)"));
        assert_eq!(parse("pidmode(rs)"), malformed("pidmode(rs)"));
    }

    #[test]
    fn pid_sv_reads_a_number_and_not_an_expression() {
        assert_eq!(parse("pidSV(150)"), vec![Op::PidSv(150.0)]);
        assert_eq!(parse("pidSV(-5.5)"), vec![Op::PidSv(-5.5)]);
        assert_eq!(parse("pidSV(x)"), malformed("pidSV(x)"));
        assert_eq!(parse("pidSV(1+1)"), malformed("pidSV(1+1)"));
        assert_eq!(parse("pidSVC(100)"), vec![Op::PidSvCelsius(100.0)]);
        assert_eq!(parse("pidSVC()"), malformed("pidSVC()"));
    }

    #[test]
    fn adjust_sv_truncates_like_python_int() {
        assert_eq!(parse("adjustSV(-5)"), vec![Op::AdjustSv(-5)]);
        assert_eq!(parse("adjustSV(1.9)"), vec![Op::AdjustSv(1)]);
        assert_eq!(parse("adjustSV(-1.9)"), vec![Op::AdjustSv(-1)]);
        assert_eq!(parse("adjustSV(up)"), malformed("adjustSV(up)"));
    }

    #[test]
    fn p_i_d_needs_three_numbers() {
        assert_eq!(parse("p-i-d(1,0.5,3)"), vec![Op::PidGains { kp: 1.0, ki: 0.5, kd: 3.0 }]);
        assert_eq!(parse("p-i-d(1,2)"), malformed("p-i-d(1,2)"));
        assert_eq!(parse("p-i-d(1,x,3)"), malformed("p-i-d(1,x,3)"));
    }

    #[test]
    fn pid_source_is_counted_from_zero_and_stored_from_one() {
        assert_eq!(parse("pidSource(0)"), vec![Op::PidSource(1)]);
        assert_eq!(parse("pidSource(1)"), vec![Op::PidSource(2)]);
        assert_eq!(parse("pidSource(-1)"), malformed("pidSource(-1)"));
        assert_eq!(parse("pidSource(1.0)"), malformed("pidSource(1.0)"));
    }

    #[test]
    fn pid_lookahead_rounds_half_to_even_like_python() {
        assert_eq!(parse("pidLookahead(5)"), vec![Op::PidLookahead(5)]);
        assert_eq!(parse("pidLookahead(2.5)"), vec![Op::PidLookahead(2)]);
        assert_eq!(parse("pidLookahead(3.5)"), vec![Op::PidLookahead(4)]);
        assert_eq!(parse("pidLookahead(-1)"), malformed("pidLookahead(-1)"));
        assert_eq!(parse("pidLookahead(x)"), malformed("pidLookahead(x)"));
    }

    #[test]
    fn pid_weights_read_two_optional_numbers() {
        assert_eq!(
            parse("pidWeights(1.5,0.5)"),
            vec![Op::PidWeights { beta: Some(1.5), gamma: Some(0.5) }]
        );
        assert_eq!(
            parse("pidWeights(,0.5)"),
            vec![Op::PidWeights { beta: None, gamma: Some(0.5) }]
        );
        assert_eq!(
            parse("pidWeights(inf,1)"),
            vec![Op::PidWeights { beta: None, gamma: Some(1.0) }]
        );
        assert_eq!(parse("pidWeights(1,2,3)"), malformed("pidWeights(1,2,3)"));
    }

    #[test]
    fn replay_lookahead_and_playback_mode_read_integers() {
        assert_eq!(parse("replayLookahead(4)"), vec![Op::ReplayLookahead(4)]);
        assert_eq!(parse("replayLookahead(2.5)"), vec![Op::ReplayLookahead(2)]);
        assert_eq!(parse("replayLookahead(x)"), malformed("replayLookahead(x)"));
        assert_eq!(parse("playbackmode(3)"), vec![Op::PlaybackMode(3)]);
        assert_eq!(parse("playbackmode(x)"), malformed("playbackmode(x)"));
    }

    #[test]
    fn playback_and_ramp_read_event_type_and_boolean() {
        assert_eq!(parse("playback(2,yes)"), vec![Op::Playback { number: 2, enabled: true }]);
        assert_eq!(parse("playback(2,0)"), vec![Op::Playback { number: 2, enabled: false }]);
        assert_eq!(parse("playback(1,2)"), vec![Op::Playback { number: 1, enabled: true }]);
        assert_eq!(parse("playback(x,1)"), malformed("playback(x,1)"));
        assert_eq!(parse("playback(1)"), malformed("playback(1)"));
        assert_eq!(parse("ramp(1,true)"), vec![Op::Ramp { number: 1, enabled: true }]);
        assert_eq!(parse("ramp(1.0,true)"), malformed("ramp(1.0,true)"));
    }

    #[test]
    fn pid_integral_limit_and_windup_prevention_read_their_arguments() {
        assert_eq!(parse("pidILF(0.5)"), vec![Op::PidIntegralLimit(0.5)]);
        assert_eq!(parse("pidILF( 1e-2 )"), vec![Op::PidIntegralLimit(0.01)]);
        // Python clamps to 0..1 in the runner; the parser keeps the number.
        assert_eq!(parse("pidILF(2)"), vec![Op::PidIntegralLimit(2.0)]);
        assert_eq!(parse("pidILF(1e400)"), vec![Op::PidIntegralLimit(f64::INFINITY)]);
        assert_eq!(parse("pidILF(x)"), malformed("pidILF(x)"));
        assert_eq!(parse("pidILF(inf)"), malformed("pidILF(inf)"));
        assert_eq!(parse("pidILF(nan)"), malformed("pidILF(nan)"));
        assert_eq!(parse("pidILF(1/2)"), malformed("pidILF(1/2)"));
        assert_eq!(parse("pidILF()"), malformed("pidILF()"));
        assert_eq!(parse("pidIWP(True)"), vec![Op::PidIwp(true)]);
        assert_eq!(parse("pidIWP( yes )"), vec![Op::PidIwp(true)]);
        assert_eq!(parse("pidIWP(1)"), vec![Op::PidIwp(true)]);
        assert_eq!(parse("pidIWP(no)"), vec![Op::PidIwp(false)]);
        assert_eq!(parse("pidIWP(2)"), vec![Op::PidIwp(false)]);
        assert_eq!(parse("pidIWP()"), vec![Op::PidIwp(false)]);
    }

    #[test]
    fn pid_derivative_limit_reads_a_whole_number() {
        assert_eq!(parse("pidDerivativeLimit(5)"), vec![Op::PidDerivativeLimit(5.0)]);
        assert_eq!(parse("pidDerivativeLimit( +7 )"), vec![Op::PidDerivativeLimit(7.0)]);
        assert_eq!(parse("pidDerivativeLimit(-3)"), vec![Op::PidDerivativeLimit(-3.0)]);
        assert_eq!(
            parse("pidDerivativeLimit(99999999999999999999)"),
            vec![Op::PidDerivativeLimit(1e20)]
        );
        // Python's int() rejects a fraction, an exponent and an expression.
        assert_eq!(parse("pidDerivativeLimit(5.5)"), malformed("pidDerivativeLimit(5.5)"));
        assert_eq!(parse("pidDerivativeLimit(1e3)"), malformed("pidDerivativeLimit(1e3)"));
        assert_eq!(parse("pidDerivativeLimit(2+3)"), malformed("pidDerivativeLimit(2+3)"));
        assert_eq!(parse("pidDerivativeLimit(x)"), malformed("pidDerivativeLimit(x)"));
    }

    #[test]
    fn tare_takes_the_channel_one_less_than_its_number() {
        assert_eq!(parse("tare(1)"), vec![Op::Tare(Some(0))]);
        assert_eq!(parse("tare(2)"), vec![Op::Tare(Some(1))]);
        assert_eq!(parse("tare(3)"), vec![Op::Tare(Some(2))]);
        assert_eq!(parse("tare(22)"), vec![Op::Tare(Some(21))]);
        // int() truncates the number first, so 1.9 is channel 0.
        assert_eq!(parse("tare(1.9)"), vec![Op::Tare(Some(0))]);
        assert_eq!(parse("tare(0)"), vec![Op::Tare(None)]);
        assert_eq!(parse("tare(-2)"), vec![Op::Tare(None)]);
        assert_eq!(parse("tare(0.5)"), vec![Op::Tare(None)]);
        assert_eq!(parse("tare(x)"), malformed("tare(x)"));
        assert_eq!(parse("tare()"), malformed("tare()"));
        assert_eq!(parse("tare(1e400)"), malformed("tare(1e400)"));
    }

    #[test]
    fn playback_drop_mode_reads_an_integer() {
        assert_eq!(parse("playbackdropmode(0)"), vec![Op::PlaybackDropMode(0)]);
        assert_eq!(parse("playbackdropmode( 3 )"), vec![Op::PlaybackDropMode(3)]);
        assert_eq!(parse("playbackdropmode(9)"), vec![Op::PlaybackDropMode(9)]);
        assert_eq!(parse("playbackdropmode(1.0)"), malformed("playbackdropmode(1.0)"));
        assert_eq!(parse("playbackdropmode(x)"), malformed("playbackdropmode(x)"));
    }

    #[test]
    fn other_commands_are_unsupported_with_their_text() {
        assert_eq!(parse("pidRS(2)"), vec![Op::PidRs("2".into())]);
        assert_eq!(parse("pidRS('Light')"), vec![Op::PidRs("'Light'".into())]);
        assert_eq!(parse("alarmset(3)"), vec![Op::AlarmSet("3".into())]);
        for text in ["slider(1,true)", "resetCanvasColor", "zoom(1)"] {
            assert_eq!(parse(text), vec![Op::Unsupported(text.into())], "{text}");
        }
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
