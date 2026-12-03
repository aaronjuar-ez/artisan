//! Event actions: what a button or slider does besides recording an event.
//!
//! Only the data and the argument formatting are here. Nothing is sent to a
//! device. Code numbers match the `eventaction_internal` dispatch in `main.py`.
//!
//! Extra buttons store the code directly. Sliders store an index into the
//! slider's action list (`sliderActionTypes` in `events.py`), which
//! [`EventAction::from_slider_index`] maps to the code.

use artisan_pyliteral::float_repr;

/// An action code, as dispatched by `eventaction_internal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EventAction {
    /// 0: no action.
    None = 0,
    /// 1: serial command.
    SerialCommand = 1,
    /// 2: call a program with arguments (button).
    CallProgram = 2,
    /// 3: multiple events, separated by commas.
    MultipleEvent = 3,
    /// 4: Modbus command sequence.
    ModbusCommand = 4,
    /// 5: DTA command, `address:value`.
    DtaCommand = 5,
    /// 6: IO command (Phidgets/Yocto digital IO).
    IoCommand = 6,
    /// 7: call a program with the slider value as argument (slider).
    CallProgramWithArgument = 7,
    /// 8: Hottop heater, the value is forwarded.
    HottopHeater = 8,
    /// 9: Hottop main fan, the value is forwarded.
    HottopFan = 9,
    /// 10: Hottop command sequence.
    HottopCommand = 10,
    /// 11: PID parameters `p;i;d`.
    PidCommand = 11,
    /// 12: Fuji command, `write(unit,register,value)`.
    FujiCommand = 12,
    /// 13: PWM command (Phidget/Yocto).
    PwmCommand = 13,
    /// 14: VOUT command (Phidget/Yocto).
    VoutCommand = 14,
    /// 15: S7 PLC command.
    S7Command = 15,
    /// 16: Aillio R1 heater, the value is forwarded and divided by ten.
    AillioHeater = 16,
    /// 17: Aillio R1 fan, the value is forwarded and divided by ten.
    AillioFan = 17,
    /// 18: Aillio R1 drum, the value is forwarded and divided by ten.
    AillioDrum = 18,
    /// 19: Aillio R1 general command.
    AillioCommand = 19,
    /// 20: Artisan command, such as `alarm(n,True)`.
    ArtisanCommand = 20,
    /// 21: RC command (Phidget/Yocto servo and relay modules).
    RcCommand = 21,
    /// 22: WebSocket command, a JSON message with `{BT}`-style substitutions.
    WebSocketCommand = 22,
    /// 23: stepper command (Phidget stepper modules).
    StepperCommand = 23,
}

/// Slider action list, in the order of the slider's action combo box (`sliderActionTypes`).
///
/// Index 0 is "no action". Entries after index 0 map to codes through
/// [`EventAction::from_slider_index`].
pub const SLIDER_ACTION_LIST: [EventAction; 20] = [
    EventAction::None,
    EventAction::SerialCommand,
    EventAction::ModbusCommand,
    EventAction::DtaCommand,
    EventAction::CallProgramWithArgument,
    EventAction::HottopHeater,
    EventAction::HottopFan,
    EventAction::HottopCommand,
    EventAction::FujiCommand,
    EventAction::PwmCommand,
    EventAction::VoutCommand,
    EventAction::IoCommand,
    EventAction::S7Command,
    EventAction::AillioHeater,
    EventAction::AillioFan,
    EventAction::AillioDrum,
    EventAction::ArtisanCommand,
    EventAction::RcCommand,
    EventAction::WebSocketCommand,
    EventAction::StepperCommand,
];

/// How the argument string of an action is split and read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgumentSyntax {
    /// The whole string is one command (serial, program call, Aillio command).
    Raw,
    /// `<cmd>;<cmd>;...`, see [`split_sequence`].
    Semicolon,
    /// `<event>,<event>,...` (Multiple Event).
    Comma,
    /// `<address>:<value>` (DTA), see [`split_dta`].
    ColonPair,
    /// `<p>;<i>;<d>` floats (PID), see [`split_pid`].
    PidTriple,
    /// A plain integer (Hottop heater and fan), see [`parse_integer`].
    Integer,
    /// A plain integer divided by ten (Aillio heater, fan, drum), see [`parse_tenths`].
    TenthsInteger,
    /// A WebSocket JSON message, see [`substitute_websocket`].
    Json,
}

impl EventAction {
    /// All action codes in order.
    pub const ALL: [EventAction; 24] = [
        EventAction::None,
        EventAction::SerialCommand,
        EventAction::CallProgram,
        EventAction::MultipleEvent,
        EventAction::ModbusCommand,
        EventAction::DtaCommand,
        EventAction::IoCommand,
        EventAction::CallProgramWithArgument,
        EventAction::HottopHeater,
        EventAction::HottopFan,
        EventAction::HottopCommand,
        EventAction::PidCommand,
        EventAction::FujiCommand,
        EventAction::PwmCommand,
        EventAction::VoutCommand,
        EventAction::S7Command,
        EventAction::AillioHeater,
        EventAction::AillioFan,
        EventAction::AillioDrum,
        EventAction::AillioCommand,
        EventAction::ArtisanCommand,
        EventAction::RcCommand,
        EventAction::WebSocketCommand,
        EventAction::StepperCommand,
    ];

    /// The action for a stored code, `None` for unknown codes.
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(code as usize).copied()
    }

    /// The stored code.
    pub fn code(self) -> u8 {
        self as u8
    }

    /// The action for an index into the slider action list, `None` if out of range.
    ///
    /// Index 19 (`Stepper Command`) is the last entry. This is the mapping
    /// `fireslideraction_internal` applies in Python.
    pub fn from_slider_index(index: i64) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| SLIDER_ACTION_LIST.get(i).copied())
    }

    /// The label shown in the UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::SerialCommand => "Serial Command",
            Self::CallProgram | Self::CallProgramWithArgument => "Call Program",
            Self::MultipleEvent => "Multiple Event",
            Self::ModbusCommand => "Modbus Command",
            Self::DtaCommand => "DTA Command",
            Self::IoCommand => "IO Command",
            Self::HottopHeater => "Hottop Heater",
            Self::HottopFan => "Hottop Fan",
            Self::HottopCommand => "Hottop Command",
            Self::PidCommand => "p-i-d",
            Self::FujiCommand => "Fuji Command",
            Self::PwmCommand => "PWM Command",
            Self::VoutCommand => "VOUT Command",
            Self::S7Command => "S7 Command",
            Self::AillioHeater => "Aillio R1 Heater",
            Self::AillioFan => "Aillio R1 Fan",
            Self::AillioDrum => "Aillio R1 Drum",
            Self::AillioCommand => "Aillio R1 Command",
            Self::ArtisanCommand => "Artisan Command",
            Self::RcCommand => "RC Command",
            Self::WebSocketCommand => "WebSocket Command",
            Self::StepperCommand => "Stepper Command",
        }
    }

    /// True if the argument stays a float instead of being rounded to an integer.
    pub fn keeps_float_argument(self) -> bool {
        matches!(
            self,
            Self::ModbusCommand
                | Self::IoCommand
                | Self::PwmCommand
                | Self::VoutCommand
                | Self::S7Command
                | Self::ArtisanCommand
                | Self::RcCommand
                | Self::WebSocketCommand
        )
    }

    /// True if the (rounded) value is sent as the whole argument, ignoring the command template.
    pub fn forwards_value(self) -> bool {
        matches!(
            self,
            Self::HottopHeater
                | Self::HottopFan
                | Self::AillioHeater
                | Self::AillioFan
                | Self::AillioDrum
        )
    }

    /// True if `{BT}`, `{ET}`, `{t}`, `{BTB}`, `{ETB}` and `{WEIGHTin}` are substituted in the argument.
    pub fn substitutes_curve_fields(self) -> bool {
        matches!(
            self,
            Self::SerialCommand
                | Self::CallProgram
                | Self::ModbusCommand
                | Self::CallProgramWithArgument
                | Self::S7Command
                | Self::ArtisanCommand
                | Self::WebSocketCommand
        )
    }

    /// The placeholders replaced inside the argument (`_` last read value, `$` button state).
    pub fn placeholders(self) -> &'static [&'static str] {
        match self {
            Self::ModbusCommand | Self::ArtisanCommand => &["_", "$"],
            Self::FujiCommand => &["_"],
            _ => &[],
        }
    }

    /// How the argument string is split and read.
    pub fn argument_syntax(self) -> ArgumentSyntax {
        match self {
            Self::None
            | Self::SerialCommand
            | Self::CallProgram
            | Self::CallProgramWithArgument
            | Self::AillioCommand => ArgumentSyntax::Raw,
            Self::MultipleEvent => ArgumentSyntax::Comma,
            Self::DtaCommand => ArgumentSyntax::ColonPair,
            Self::PidCommand => ArgumentSyntax::PidTriple,
            Self::HottopHeater | Self::HottopFan => ArgumentSyntax::Integer,
            Self::AillioHeater | Self::AillioFan | Self::AillioDrum => {
                ArgumentSyntax::TenthsInteger
            }
            Self::WebSocketCommand => ArgumentSyntax::Json,
            Self::ModbusCommand
            | Self::IoCommand
            | Self::HottopCommand
            | Self::FujiCommand
            | Self::PwmCommand
            | Self::VoutCommand
            | Self::S7Command
            | Self::ArtisanCommand
            | Self::RcCommand
            | Self::StepperCommand => ArgumentSyntax::Semicolon,
        }
    }
}

/// A slider or quantifier argument before it is formatted into a command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActionArgument {
    /// Integer argument, for actions that round.
    Int(i64),
    /// Float argument, for actions that keep precision.
    Float(f64),
}

impl ActionArgument {
    /// The argument for `action`: a float if the action keeps floats, else `round_ties_even(value)`.
    pub fn for_action(action: EventAction, value: f64) -> Self {
        if action.keeps_float_argument() {
            Self::Float(value)
        } else {
            Self::Int(value.round_ties_even() as i64)
        }
    }

    /// The argument as an integer, rounded (`int(round(value))`).
    pub fn rounded_int(self) -> i64 {
        match self {
            Self::Int(i) => i,
            Self::Float(f) => f.round_ties_even() as i64,
        }
    }

    /// The argument as Python would print it with `str()` or `format()`.
    pub fn to_python_str(self) -> String {
        match self {
            Self::Int(i) => i.to_string(),
            Self::Float(f) => float_repr(f),
        }
    }
}

/// Errors from formatting a command template.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    /// A `}` that does not close a field or start `}}`.
    #[error("single '}}' encountered in format string")]
    SingleClosingBrace,
    /// A `{` without a closing `}`.
    #[error("expected '}}' before end of format string")]
    Unterminated,
    /// A named field that is not known.
    #[error("unknown replacement field '{0}'")]
    UnknownField(String),
    /// A `{}` field when no positional argument is available.
    #[error("replacement field without a positional argument")]
    MissingPositional,
}

/// Strips a `#` comment from an action string.
///
/// `#` starts a comment except inside parentheses, as in
/// `re.split(r'\#(?![^\(]*\))', cmd)[0].strip()` in Python: a `#` followed by
/// a `)` before any `(` is kept. The result is trimmed.
///
/// ```
/// use artisan_events::action::strip_comment;
/// assert_eq!(strip_comment("out(1,2) # fan on"), "out(1,2)");
/// assert_eq!(strip_comment("alarm(#1)"), "alarm(#1)");
/// ```
pub fn strip_comment(cmd: &str) -> &str {
    for (i, c) in cmd.char_indices() {
        if c == '#' && !hash_is_protected(&cmd[i + 1..]) {
            return cmd[..i].trim();
        }
    }
    cmd.trim()
}

/// True if a `#` followed by `rest` is inside parentheses: the first paren character after it is `)`.
fn hash_is_protected(rest: &str) -> bool {
    for c in rest.chars() {
        match c {
            '(' => return false,
            ')' => return true,
            _ => {}
        }
    }
    false
}

/// Formats a template where each `{}` is replaced by `arg` (`cmd.format(*args)`).
///
/// `{{` and `}}` are literal braces. Any other field is an error, as in Python
/// where `{BT}` with no keyword argument raises `KeyError`.
///
/// ```
/// use artisan_events::action::format_positional;
/// assert_eq!(format_positional("set({}) {{}}", "5").unwrap(), "set(5) {}");
/// ```
pub fn format_positional(template: &str, arg: &str) -> Result<String, FormatError> {
    format_fields(template, |field| match field {
        "" => Ok(arg.to_owned()),
        other => Err(FormatError::UnknownField(other.to_owned())),
    })
}

/// Formats a template with named fields only (`cmd.format(NAME=value, ...)`).
///
/// A `{}` field is an error (no positional argument). Unknown names are errors.
pub fn format_named(template: &str, fields: &[(&str, String)]) -> Result<String, FormatError> {
    format_fields(template, |field| {
        if field.is_empty() {
            return Err(FormatError::MissingPositional);
        }
        fields
            .iter()
            .find(|(name, _)| *name == field)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| FormatError::UnknownField(field.to_owned()))
    })
}

/// Shared scanner for [`format_positional`] and [`format_named`].
fn format_fields(
    template: &str,
    mut resolve: impl FnMut(&str) -> Result<String, FormatError>,
) -> Result<String, FormatError> {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                if chars.peek() == Some(&'{') {
                    chars.next();
                    out.push('{');
                    continue;
                }
                let mut field = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(f) => field.push(f),
                        None => return Err(FormatError::Unterminated),
                    }
                }
                out.push_str(&resolve(&field)?);
            }
            '}' => {
                if chars.peek() == Some(&'}') {
                    chars.next();
                    out.push('}');
                } else {
                    return Err(FormatError::SingleClosingBrace);
                }
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

/// Values substituted into command templates at run time.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveSubstitutions {
    /// `{BT}`: current bean temperature, or `-1` when unavailable.
    pub bt: f64,
    /// `{ET}`: current environmental temperature, or `-1` when unavailable.
    pub et: f64,
    /// `{t}`: seconds since charge.
    pub t: f64,
    /// `{BTB}`: background BT at `t`, or `-1`.
    pub btb: f64,
    /// `{ETB}`: background ET at `t`, or `-1`.
    pub etb: f64,
    /// `{WEIGHTin}`: green coffee weight in grams.
    pub weight_in: i64,
}

impl Default for CurveSubstitutions {
    fn default() -> Self {
        Self {
            bt: -1.0,
            et: -1.0,
            t: 0.0,
            btb: -1.0,
            etb: -1.0,
            weight_in: 0,
        }
    }
}

impl CurveSubstitutions {
    fn fields(&self) -> [(&'static str, String); 6] {
        [
            ("BT", float_repr(self.bt)),
            ("ET", float_repr(self.et)),
            ("t", float_repr(self.t)),
            ("BTB", float_repr(self.btb)),
            ("ETB", float_repr(self.etb)),
            ("WEIGHTin", self.weight_in.to_string()),
        ]
    }
}

/// Substitutes the curve fields with Python `str.format(BT=..., ...)` semantics.
pub fn substitute_curve_fields(
    cmd: &str,
    subs: &CurveSubstitutions,
) -> Result<String, FormatError> {
    format_named(cmd, &subs.fields())
}

/// Substitutes the curve fields in a WebSocket message by plain string replacement, as Python does for action 22.
///
/// Unknown tokens are left as they are.
pub fn substitute_websocket(cmd: &str, subs: &CurveSubstitutions) -> String {
    subs.fields()
        .iter()
        .fold(cmd.to_owned(), |acc, (name, value)| {
            acc.replace(&format!("{{{name}}}"), value)
        })
}

/// Splits a `;` sequence: empty pieces are dropped and the rest trimmed (`filter(None, split(';'))`).
pub fn split_sequence(cmd: &str) -> Vec<String> {
    cmd.split(';')
        .filter(|p| !p.is_empty())
        .map(|p| p.trim().to_owned())
        .collect()
}

/// Splits a DTA command `address:value` into `(address, value)`. Extra colons are ignored, as in Python.
///
/// Returns `None` if there is no colon.
pub fn split_dta(cmd: &str) -> Option<(String, String)> {
    let mut parts = cmd.split(':');
    let address = parts.next()?;
    let value = parts.next()?;
    Some((address.to_owned(), value.to_owned()))
}

/// Parses a PID argument `p;i;d`. Returns `None` unless there are exactly three numbers.
pub fn split_pid(cmd: &str) -> Option<[f64; 3]> {
    let parts: Vec<String> = cmd
        .split(';')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    if parts.len() != 3 {
        return None;
    }
    let mut out = [0.0; 3];
    for (slot, part) in out.iter_mut().zip(parts.iter()) {
        *slot = part.trim().parse::<f64>().ok()?;
    }
    Some(out)
}

/// Parses an integer argument the way Python's `int(s)` does: surrounding whitespace is allowed, a decimal point is not.
pub fn parse_integer(cmd: &str) -> Option<i64> {
    cmd.trim().parse::<i64>().ok()
}

/// Parses an Aillio argument: `int(cmd) / 10`.
pub fn parse_tenths(cmd: &str) -> Option<f64> {
    parse_integer(cmd).map(|i| i as f64 / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip_and_labels_exist() {
        for (i, action) in EventAction::ALL.iter().enumerate() {
            assert_eq!(action.code() as usize, i);
            assert_eq!(EventAction::from_code(i as u8), Some(*action));
        }
        assert_eq!(EventAction::from_code(24), None);
        assert_eq!(EventAction::AillioHeater.label(), "Aillio R1 Heater");
    }

    #[test]
    fn slider_indices_match_the_python_chain() {
        // Python: a = index; if a > 1: a += 2; if a > 5: a += 1; if 10 < a < 15: a += 1 (skip p-i-d);
        // if a == 15: a = 6 (IO); if a > 18: a += 1 (skip Aillio PRS). Stepper therefore lands on 23.
        fn python_chain(index: i64) -> i64 {
            let mut a = if index > 1 { index + 2 } else { index };
            if a > 5 {
                a += 1;
                if 15 > a && a > 10 {
                    a += 1;
                    if a == 15 {
                        a = 6;
                    }
                }
                if a > 18 {
                    a += 1;
                }
            }
            a
        }
        for index in 0..20 {
            let expected = python_chain(index);
            let got = EventAction::from_slider_index(index).unwrap().code() as i64;
            assert_eq!(got, expected, "slider index {index}");
        }
        assert_eq!(EventAction::from_slider_index(20), None);
        assert_eq!(EventAction::from_slider_index(-1), None);
    }

    #[test]
    fn rounding_and_float_rules() {
        assert_eq!(
            ActionArgument::for_action(EventAction::HottopHeater, 37.5),
            ActionArgument::Int(38)
        );
        assert_eq!(
            ActionArgument::for_action(EventAction::HottopHeater, 36.5),
            ActionArgument::Int(36)
        );
        assert_eq!(
            ActionArgument::for_action(EventAction::ModbusCommand, 2.5),
            ActionArgument::Float(2.5)
        );
        assert_eq!(ActionArgument::Float(2.5).to_python_str(), "2.5");
        assert_eq!(ActionArgument::Int(-3).to_python_str(), "-3");
    }

    #[test]
    fn strip_comment_respects_parentheses() {
        assert_eq!(strip_comment("  cmd  # note "), "cmd");
        assert_eq!(strip_comment("f(#x)"), "f(#x)");
        assert_eq!(strip_comment("f(1) # g(2)"), "f(1)");
        assert_eq!(strip_comment("#only"), "");
    }

    #[test]
    fn positional_and_named_formatting() {
        assert_eq!(format_positional("{}-{}", "7").unwrap(), "7-7");
        assert_eq!(format_positional("{{x}}", "7").unwrap(), "{x}");
        assert_eq!(
            format_positional("{BT}", "7"),
            Err(FormatError::UnknownField("BT".into()))
        );
        assert_eq!(
            format_positional("}", "7"),
            Err(FormatError::SingleClosingBrace)
        );
        assert_eq!(format_positional("{", "7"), Err(FormatError::Unterminated));
        assert_eq!(format_named("{}", &[]), Err(FormatError::MissingPositional));
    }

    #[test]
    fn curve_substitution() {
        let subs = CurveSubstitutions {
            bt: 201.5,
            et: 240.0,
            t: 65.0,
            btb: -1.0,
            etb: -1.0,
            weight_in: 250,
        };
        assert_eq!(
            substitute_curve_fields("bt={BT} t={t} w={WEIGHTin} b={BTB}", &subs).unwrap(),
            "bt=201.5 t=65.0 w=250 b=-1.0"
        );
        assert_eq!(
            substitute_websocket("{\"v\": {ET}, \"x\": {nope}}", &subs),
            "{\"v\": 240.0, \"x\": {nope}}"
        );
    }

    #[test]
    fn argument_parsers() {
        assert_eq!(split_sequence("a;;b ; c"), vec!["a", "b", "c"]);
        assert_eq!(split_dta("0x10:55"), Some(("0x10".into(), "55".into())));
        assert_eq!(split_dta("nocolon"), None);
        assert_eq!(split_pid("1.5;0.2;4"), Some([1.5, 0.2, 4.0]));
        assert_eq!(split_pid("1;2"), None);
        assert_eq!(parse_integer(" 42 "), Some(42));
        assert_eq!(parse_integer("4.2"), None);
        assert_eq!(parse_tenths("125"), Some(12.5));
    }

    #[test]
    fn syntax_table_covers_all_codes() {
        assert_eq!(
            EventAction::MultipleEvent.argument_syntax(),
            ArgumentSyntax::Comma
        );
        assert_eq!(
            EventAction::AillioFan.argument_syntax(),
            ArgumentSyntax::TenthsInteger
        );
        assert_eq!(EventAction::ModbusCommand.placeholders(), &["_", "$"]);
        assert!(EventAction::VoutCommand.keeps_float_argument());
        assert!(!EventAction::HottopFan.keeps_float_argument());
    }
}
