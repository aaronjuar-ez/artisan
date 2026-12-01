//! Alarm action codes and the argument parsing `processAlarm` does on `alarmstrings`.
//!
//! The engine never runs an action. [`parse_action`] turns the raw code and the alarm text into
//! an [`AlarmAction`], and the caller performs it. The caller must also respect the guards that
//! `processAlarm` checks at execution time, which [`EventMark::should_run`] and the notes on each
//! variant describe.

use artisan_units::to_int;

/// What an alarm does when it fires, with its arguments already parsed from the alarm text.
#[derive(Debug, Clone, PartialEq)]
pub enum AlarmAction {
    /// No action (`alarmaction` -1). The alarm still fires and its message is still shown.
    None,
    /// Code `0`: show a pop-up with the full alarm text, including any `#comment`.
    PopUp,
    /// Code `1`: call an external program. `command` is the text before the first `#`, unmodified.
    CallProgram {
        /// Program path and arguments.
        command: String,
    },
    /// Code `2`: press event buttons. One entry per comma-separated spec. `None` marks a spec
    /// that did not parse as a number (Python reports it and skips it). The caller must skip
    /// entries whose button is out of range.
    EventButtons(Vec<Option<ButtonRef>>),
    /// Codes `3`..=`6`: move slider `slider` (0..=3) to `value`. `value` is `toInt` of the text,
    /// so unparseable text gives `0`. It is not clamped here; the caller clamps it to the
    /// slider's min and max.
    Slider {
        /// Zero-based slider number.
        slider: u8,
        /// Requested slider value, before clamping.
        value: i64,
    },
    /// Code `7`: START, if the START button is enabled.
    Start,
    /// Codes `8`..=`14` and `16`: record an event. See [`EventMark::should_run`] for the guard.
    Mark(EventMark),
    /// Code `15`: OFF, if the monitor button is enabled.
    Off,
    /// Code `17`: RampSoak ON. Only with the control button enabled.
    RampSoakOn,
    /// Code `18`: RampSoak OFF. Only with the control button enabled.
    RampSoakOff,
    /// Code `19`: PID ON. Only with the control button enabled.
    PidOn,
    /// Code `20`: PID OFF. Only with the control button enabled.
    PidOff,
    /// Code `21`: set the PID setpoint. `None` when the text is not a float (Python reports it).
    Sv(Option<f64>),
    /// Code `22`: playback ON.
    PlaybackOn,
    /// Code `23`: playback OFF.
    PlaybackOff,
    /// Code `24`: set the canvas colour. `Some("#rrggbb")` when the text starts with `#` and six
    /// characters from `[0-9,a-fA-F]`. Python's pattern also admits commas, and so does this port.
    /// `None` when it does not match, in which case nothing happens.
    SetCanvasColor(Option<String>),
    /// Code `25`: reset the canvas colour.
    ResetCanvasColor,
    /// Any other code. Python does nothing for these.
    Unknown(i64),
}

/// A button press requested by [`AlarmAction::EventButtons`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonRef {
    /// Zero-based button index (the text uses one-based numbers). Valid only when
    /// `0 <= button < number_of_buttons`.
    pub button: i64,
    /// Value to record with the event instead of the button's own value (`n>value` syntax).
    pub overwrite: Option<i64>,
}

/// An event `processAlarm` can mark. Each has a guard that stops it running twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventMark {
    /// Code `16`: CHARGE.
    Charge,
    /// Code `8`: DRY END.
    Dry,
    /// Code `9`: FC START.
    FcStart,
    /// Code `10`: FC END.
    FcEnd,
    /// Code `11`: SC START.
    ScStart,
    /// Code `12`: SC END.
    ScEnd,
    /// Code `13`: DROP.
    Drop,
    /// Code `14`: COOL END.
    Cool,
}

impl EventMark {
    /// Whether `processAlarm` runs this mark, given the current `timeindex` and the length of
    /// `timex`.
    ///
    /// CHARGE runs only while `timeindex[0] < 0` (not yet recorded). The other events run only
    /// while their slot is exactly `0`. DROP also needs a non-empty `timex`.
    pub fn should_run(self, timeindex: &[i64; 8], timex_len: usize) -> bool {
        match self {
            Self::Charge => timeindex[0] < 0,
            Self::Dry => timeindex[1] == 0,
            Self::FcStart => timeindex[2] == 0,
            Self::FcEnd => timeindex[3] == 0,
            Self::ScStart => timeindex[4] == 0,
            Self::ScEnd => timeindex[5] == 0,
            Self::Drop => timeindex[6] == 0 && timex_len > 0,
            Self::Cool => timeindex[7] == 0,
        }
    }
}

/// Parses the action code and alarm text into an [`AlarmAction`].
///
/// `text` is the full `alarmstrings` entry. Its part before the first `#` is the argument
/// (`alarm_description[0]` in `processAlarm`), and the part between the first and second `#` is
/// the comment.
pub fn parse_action(code: i64, text: &str) -> AlarmAction {
    let argument = text.split('#').next().unwrap_or("");
    match code {
        -1 => AlarmAction::None,
        0 => AlarmAction::PopUp,
        1 => AlarmAction::CallProgram {
            command: argument.to_owned(),
        },
        2 => AlarmAction::EventButtons(argument.split(',').map(parse_button_spec).collect()),
        3..=6 => AlarmAction::Slider {
            slider: u8::try_from(code - 3).unwrap_or(0),
            value: to_int(argument.trim()),
        },
        7 => AlarmAction::Start,
        8 => AlarmAction::Mark(EventMark::Dry),
        9 => AlarmAction::Mark(EventMark::FcStart),
        10 => AlarmAction::Mark(EventMark::FcEnd),
        11 => AlarmAction::Mark(EventMark::ScStart),
        12 => AlarmAction::Mark(EventMark::ScEnd),
        13 => AlarmAction::Mark(EventMark::Drop),
        14 => AlarmAction::Mark(EventMark::Cool),
        15 => AlarmAction::Off,
        16 => AlarmAction::Mark(EventMark::Charge),
        17 => AlarmAction::RampSoakOn,
        18 => AlarmAction::RampSoakOff,
        19 => AlarmAction::PidOn,
        20 => AlarmAction::PidOff,
        21 => AlarmAction::Sv(argument.trim().parse::<f64>().ok()),
        22 => AlarmAction::PlaybackOn,
        23 => AlarmAction::PlaybackOff,
        24 => AlarmAction::SetCanvasColor(canvas_color(text)),
        25 => AlarmAction::ResetCanvasColor,
        other => AlarmAction::Unknown(other),
    }
}

/// Parses one `n` or `n>value` spec. `n` is one-based on the wire.
fn parse_button_spec(spec: &str) -> Option<ButtonRef> {
    let parts: Vec<&str> = spec.trim().split('>').collect();
    let overwrite = match parts.get(1) {
        Some(value) => Some(parse_py_int(value)?),
        None => None,
    };
    let button = parse_py_int(parts[0])?.saturating_sub(1);
    Some(ButtonRef { button, overwrite })
}

/// Python `int(s.strip())`. Accepts an optional sign and surrounding whitespace only.
fn parse_py_int(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok()
}

/// `re.match('#[0-9,a-f,A-F]{6}', text.strip())`, returning the matched `#rrggbb` text.
fn canvas_color(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix('#')?;
    let hex = rest.get(..6)?;
    if hex.chars().all(|c| c.is_ascii_hexdigit() || c == ',') {
        Some(format!("#{hex}"))
    } else {
        None
    }
}
