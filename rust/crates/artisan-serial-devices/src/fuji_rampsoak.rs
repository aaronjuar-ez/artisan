//! Ramp and soak segments for the Fuji PXG4, PXR and PXF: the background `SETRS` command. Port of
//! `FujiPID.replaysetrs` in `pid_control.py`, with the segment writes of `setsegment` and the
//! switch-on of `setrampsoak(1)`.
//!
//! A command looks like `SETRS::270.0::3::0::SETRS::300.0::3::0`: one `SETRS` per segment, then SV,
//! ramp minutes and soak minutes, separated by `::`. Three steps:
//!
//! 1. [`parse`] splits the text into rows, as Python does. It does not look at the controller.
//! 2. [`plan`] compares each row with the values the controller last had (Python's `changeflag`)
//!    and builds the frames for the rows that changed. The values live in a [`RampSoakCache`],
//!    which the device keeps between commands.
//! 3. The device sends the steps (`FujiDevice::replay_setrs`).
//!
//! Python's rules, mirrored as written:
//!
//! * **Segment count (Python bug, mirrored).** The check is `not n%4 or n > 16` for PXG4 and
//!   `not n%4 or n > 8` for PXR, where `n` is the number of segments. It rejects the multiples of
//!   four, so the four-segment example in Python's comment is an error (`n = 4`). It runs on the
//!   first row with three fields. See [`RampSoakError::CountRejected`].
//! * **Padding never sent (Python bug, mirrored).** The command is padded to four segments with
//!   the last temperature, but the write loop covers only the first `n`. The padding can still
//!   raise, as in Python, so [`parse`] computes it.
//! * **Rows with other than three fields stop the command.** Python's `else` belongs to the
//!   three-field test, so the row reports `replaysetrs()` and the command returns. The rows before
//!   it were already written, and their frames stay in the plan. Ramp/soak is not switched on.
//! * **PXF rows are ignored (Python bug, mirrored).** Python has branches for controllers 0 and 1
//!   only, so a three-field PXF row writes nothing. Ramp/soak is still switched on.
//! * **Values are compared before they are written.** A segment is written only when its SV, ramp
//!   or soak differs from the cache, and then all three are written. The cache starts from Python's
//!   defaults and is updated before the write, so a write that fails is not retried.
//!
//! Differences from Python:
//!
//! * A value the controller cannot take is an error. Python raises for NaN and infinity, and loops
//!   forever on a negative value (`dec2HexRaw` never terminates). Python also sends a longer frame
//!   for values above 65535, which is not valid for a 16-bit register.
//! * Numbers convert like Rust, not like Python: surrounding whitespace is accepted, underscores
//!   (`1_000`) are not.
//! * Rows are processed one at a time, as in Python, so the frames of the rows before an error are
//!   sent. A field that converts before a later field fails is stored first, so the cache keeps it
//!   (see `a_failed_row_keeps_the_sv_it_stored`).

use std::fmt;

use crate::fuji::{message2send, PidModel};
use crate::io::py_float;

/// Python's `rampsoak` register on PXG4 and PXR (41082). Setting it to 1 runs ramp/soak.
const RAMP_SOAK_REGISTER: u32 = 41_082;

/// Python's PXF registers are the PXG4 ones plus 1000.
const PXF_OFFSET: u32 = 1_000;

/// The largest value a 16-bit register takes.
const WORD_MAX: i64 = 65_535;

/// Python's PXG4 defaults for `segmentNsv` (segments 1 to 16). Ramp is 180 and soak 0 for all.
const PXG4_SV: [f64; 16] = [
    270.0, 300.0, 350.0, 400.0, 530.0, 530.0, 540.0, 540.0, 550.0, 550.0, 560.0, 560.0, 570.0, 570.0,
    580.0, 580.0,
];

/// Python's PXR defaults: SV 100.0, ramp 3, soak 0, for segments 1 to 8.
const PXR_SV: f64 = 100.0;
const PXR_RAMP: i64 = 3;

/// One segment's values (Python `segmentNsv`, `segmentNramp` and `segmentNsoak`). The SV is in the
/// controller's unit, and the ramp and soak are in its time unit (minutes or minutes and seconds,
/// set on the PID).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub sv: f64,
    pub ramp: i64,
    pub soak: i64,
}

/// The segment values the device is believed to hold (Python's `PXG4`, `PXR` and `PXF`
/// dictionaries). Python updates them on each write. It also reads them back with `getsegment`,
/// which this port does not do.
#[derive(Debug, Clone, PartialEq)]
pub struct RampSoakCache {
    model: PidModel,
    segments: Vec<Segment>,
}

impl RampSoakCache {
    /// The cache at Python's defaults for `model`.
    pub fn new(model: PidModel) -> Self {
        let segments = match model {
            PidModel::Pxr => vec![Segment { sv: PXR_SV, ramp: PXR_RAMP, soak: 0 }; 8],
            PidModel::Pxg4 | PidModel::Pxf => PXG4_SV
                .iter()
                .map(|&sv| Segment { sv, ramp: 180, soak: 0 })
                .collect(),
        };
        Self { model, segments }
    }

    /// The controller model this cache belongs to.
    pub fn model(&self) -> PidModel {
        self.model
    }

    /// The cached values of segment `number` (1 to 16, or 1 to 8 on PXR).
    pub fn segment(&self, number: usize) -> Option<Segment> {
        number.checked_sub(1).and_then(|i| self.segments.get(i)).copied()
    }
}

/// One row of a SETRS command (Python `rs[i]`), after the empty parts are removed.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// Three fields: SV, ramp and soak. Python converts them in turn when it reaches the row, so
    /// each has its own result. An `Err` holds the text that did not convert.
    Triple {
        sv: Result<f64, String>,
        ramp: Result<i64, String>,
        soak: Result<i64, String>,
    },
    /// Any other number of fields. Python reports `replaysetrs()` at the row.
    Fields(usize),
    /// No fields at all, from an empty segment such as the middle one in `SETRSSETRS`. Python
    /// raises IndexError.
    Empty,
}

/// A parsed SETRS command. [`SetRs::count`] is Python's segment count `n`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetRs {
    pub rows: Vec<Row>,
}

impl SetRs {
    /// The segment count `n`.
    pub fn count(&self) -> usize {
        self.rows.len()
    }
}

/// Why a SETRS command, or one of its rows, is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RampSoakError {
    /// The command has no segment, or its last segment has no `::` (Python IndexError while
    /// padding). Nothing is written.
    Malformed,
    /// Row `segment` has no fields (Python IndexError).
    EmptyRow { segment: usize },
    /// Row `segment` does not have three fields (Python `replaysetrs()` error).
    Fields { segment: usize, count: usize },
    /// A field of row `segment` does not convert (Python ValueError). `field` is `SV`, `ramp` or
    /// `soak`.
    NotANumber { segment: usize, field: &'static str, text: String },
    /// The segment count is not allowed on this controller (Python `Exception: ... replaysetrs()`).
    CountRejected { model: PidModel, count: usize },
    /// A value the controller cannot take. `value` is the number as it was read.
    OutOfRange { segment: usize, field: &'static str, value: String },
    /// Segment `segment` does not exist on this controller.
    NoSuchSegment { segment: usize },
    /// A register the frame builder cannot address (never reached with the fixed registers).
    Register { register: u32 },
}

impl fmt::Display for RampSoakError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => write!(f, "malformed SETRS command"),
            Self::EmptyRow { segment } => write!(f, "SETRS segment {segment} is empty"),
            Self::Fields { segment, count } => write!(
                f,
                "Exception: replaysetrs() at segment {segment}: {count} fields, 3 needed"
            ),
            Self::NotANumber { segment, field, text } => {
                write!(f, "SETRS segment {segment}: {field} {text:?} is not a number")
            }
            Self::CountRejected { model, count } => {
                let name = match model {
                    PidModel::Pxg4 => "PXG4",
                    PidModel::Pxr => "PXR",
                    PidModel::Pxf => "PXF",
                };
                write!(f, "Exception: {name} replaysetrs(): {count}")
            }
            Self::OutOfRange { segment, field, value } => write!(
                f,
                "SETRS segment {segment}: {field} {value} cannot be sent to the controller"
            ),
            Self::NoSuchSegment { segment } => write!(f, "segment {segment} does not exist"),
            Self::Register { register } => write!(f, "register {register} cannot be addressed"),
        }
    }
}

impl std::error::Error for RampSoakError {}

/// Splits a SETRS command into rows (Python `replaysetrs`, up to the write loop).
///
/// Fails only where Python's padding raises IndexError: the command has no segment, or its last
/// segment has no `::`. Row-level problems are kept in the rows, because Python reports them only
/// when it reaches the row.
pub fn parse(command: &str) -> Result<SetRs, RampSoakError> {
    // Python: split on SETRS, then drop one empty part at each end.
    let mut parts: Vec<String> = command.split("SETRS").map(str::to_owned).collect();
    if parts.first().is_some_and(String::is_empty) {
        parts.remove(0);
    }
    if parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    let n = parts.len();
    // Python pads to four parts with the last temperature. The write loop reads only the first n
    // parts, so the padding is never sent. Its errors still stop the command.
    while parts.len() < 4 {
        let last = parts.last().ok_or(RampSoakError::Malformed)?;
        let temp = last.split("::").nth(1).ok_or(RampSoakError::Malformed)?.to_owned();
        parts.push(format!("::{temp}::0::0"));
    }
    Ok(SetRs {
        rows: parts[..n].iter().map(|part| parse_row(part)).collect(),
    })
}

fn parse_row(part: &str) -> Row {
    let mut fields: Vec<&str> = part.split("::").collect();
    if fields.first().is_some_and(|f| f.is_empty()) {
        fields.remove(0);
    }
    if fields.is_empty() {
        return Row::Empty;
    }
    if fields.last().is_some_and(|f| f.is_empty()) {
        fields.pop();
    }
    match fields.as_slice() {
        [sv, ramp, soak] => Row::Triple {
            sv: py_float(sv).ok_or_else(|| (*sv).to_owned()),
            ramp: parse_int(ramp),
            soak: parse_int(soak),
        },
        _ => Row::Fields(fields.len()),
    }
}

/// Python `int(text)` for the fields this command uses.
fn parse_int(text: &str) -> Result<i64, String> {
    text.trim().parse::<i64>().map_err(|_| text.to_owned())
}

/// One write of a plan, in send order.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// A changed segment: its SV, ramp and soak frames, in that order (Python `setsegment`).
    Segment { number: usize, frames: [Vec<u8>; 3] },
    /// Ramp/soak on: the frame that writes 1 to the run register (Python `setrampsoak(1)`).
    RampSoakOn(Vec<u8>),
}

/// What a SETRS command sends, and whether it stopped early.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The writes to send, in order. After an error these are the writes Python sent before it
    /// stopped.
    pub steps: Vec<Step>,
    /// Why the command stopped. When set, the ramp/soak switch-on is not in `steps`.
    pub error: Option<RampSoakError>,
}

impl Plan {
    /// Every frame of the plan, in send order.
    pub fn frames(&self) -> Vec<Vec<u8>> {
        self.steps
            .iter()
            .flat_map(|step| match step {
                Step::Segment { frames, .. } => frames.to_vec(),
                Step::RampSoakOn(frame) => vec![frame.clone()],
            })
            .collect()
    }
}

/// Plans the writes for `command` on the controller at `station` (Python `replaysetrs`). Updates
/// `cache` as Python updates its dictionaries.
pub fn plan(cache: &mut RampSoakCache, station: u8, command: &SetRs) -> Plan {
    let mut steps = Vec::new();
    let error = match write_rows(cache, station, command, &mut steps) {
        Ok(()) => match ramp_soak_on(cache.model, station) {
            Ok(frame) => {
                steps.push(Step::RampSoakOn(frame));
                None
            }
            Err(e) => Some(e),
        },
        Err(e) => Some(e),
    };
    Plan { steps, error }
}

fn write_rows(
    cache: &mut RampSoakCache,
    station: u8,
    command: &SetRs,
    steps: &mut Vec<Step>,
) -> Result<(), RampSoakError> {
    let model = cache.model;
    let count = command.count();
    for (index, row) in command.rows.iter().enumerate() {
        let number = index + 1;
        let Row::Triple { sv, ramp, soak } = row else {
            return Err(match row {
                Row::Fields(found) => RampSoakError::Fields { segment: number, count: *found },
                _ => RampSoakError::EmptyRow { segment: number },
            });
        };
        // Python has no branch for PXF, so the row is ignored.
        if model == PidModel::Pxf {
            continue;
        }
        check_count(model, count)?;
        let Some(cached) = cache.segments.get_mut(index) else {
            return Err(RampSoakError::NoSuchSegment { segment: number });
        };
        let mut changed = false;
        // Python converts each field where it compares it, and stores a changed value at once.
        let sv = sv.clone().map_err(|text| not_a_number(number, "SV", text))?;
        if cached.sv != sv {
            cached.sv = sv;
            changed = true;
        }
        let ramp = ramp.clone().map_err(|text| not_a_number(number, "ramp", text))?;
        if cached.ramp != ramp {
            cached.ramp = ramp;
            changed = true;
        }
        let soak = soak.clone().map_err(|text| not_a_number(number, "soak", text))?;
        if cached.soak != soak {
            cached.soak = soak;
            changed = true;
        }
        if changed {
            let frames = segment_frames(model, station, number, *cached)?;
            steps.push(Step::Segment { number, frames });
        }
    }
    Ok(())
}

fn not_a_number(segment: usize, field: &'static str, text: String) -> RampSoakError {
    RampSoakError::NotANumber { segment, field, text }
}

/// Python `if n % 4 == 0 or n > 16` (PXG4) and `n > 8` (PXR), written as the source has it.
fn check_count(model: PidModel, count: usize) -> Result<(), RampSoakError> {
    let rejected = match model {
        PidModel::Pxg4 => count % 4 == 0 || count > 16,
        PidModel::Pxr => count % 4 == 0 || count > 8,
        PidModel::Pxf => false,
    };
    if rejected {
        Err(RampSoakError::CountRejected { model, count })
    } else {
        Ok(())
    }
}

/// Registers of segment `number` (1-based) as (SV, ramp, soak). Python keys them `segmentNsv`,
/// `segmentNramp` and `segmentNsoak`.
fn segment_registers(model: PidModel, number: usize) -> Option<[u32; 3]> {
    let k = u32::try_from(number.checked_sub(1)?).ok()?;
    match model {
        PidModel::Pxg4 | PidModel::Pxf => {
            if number > 16 {
                return None;
            }
            let offset = if model == PidModel::Pxf { PXF_OFFSET } else { 0 };
            let sv = 41_581 + 3 * k + offset;
            Some([sv, sv + 1, sv + 2])
        }
        PidModel::Pxr => {
            if number > 8 {
                return None;
            }
            Some([41_057 + k, 41_065 + 2 * k, 41_066 + 2 * k])
        }
    }
}

/// The SV, ramp and soak frames of a segment (Python `setsegment`). The SV is sent as `int(sv*10)`
/// and the ramp and soak as they are. A value that Python would raise on, or send out of range,
/// is an error here.
fn segment_frames(
    model: PidModel,
    station: u8,
    number: usize,
    segment: Segment,
) -> Result<[Vec<u8>; 3], RampSoakError> {
    let [sv_register, ramp_register, soak_register] =
        segment_registers(model, number).ok_or(RampSoakError::NoSuchSegment { segment: number })?;
    let sv = encode_word(number, "SV", segment.sv * 10.0, segment.sv)?;
    let ramp = encode_word(number, "ramp", segment.ramp as f64, segment.ramp as f64)?;
    let soak = encode_word(number, "soak", segment.soak as f64, segment.soak as f64)?;
    Ok([
        frame(station, sv_register, sv)?,
        frame(station, ramp_register, ramp)?,
        frame(station, soak_register, soak)?,
    ])
}

/// Truncates `scaled` (Python `int()`, which drops the fraction towards zero) and checks that the
/// result fits a 16-bit register. `shown` is the value as the user wrote it, for the message.
fn encode_word(segment: usize, field: &'static str, scaled: f64, shown: impl fmt::Display) -> Result<u32, RampSoakError> {
    let value = scaled.trunc();
    // NaN and infinity fail the range test too.
    if !(0.0..=WORD_MAX as f64).contains(&value) {
        return Err(RampSoakError::OutOfRange {
            segment,
            field,
            value: shown.to_string(),
        });
    }
    Ok(value as u32)
}

fn frame(station: u8, register: u32, count: u32) -> Result<Vec<u8>, RampSoakError> {
    message2send(station, 6, register, count).ok_or(RampSoakError::Register { register })
}

/// The ramp/soak switch-on frame (Python `setrampsoak(1)`). PXF is 1000 higher.
fn ramp_soak_on(model: PidModel, station: u8) -> Result<Vec<u8>, RampSoakError> {
    let register = match model {
        PidModel::Pxf => RAMP_SOAK_REGISTER + PXF_OFFSET,
        PidModel::Pxg4 | PidModel::Pxr => RAMP_SOAK_REGISTER,
    };
    frame(station, register, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(command: &str) -> Vec<Row> {
        parse(command).expect("parses").rows
    }

    fn triple(sv: &str, ramp: &str, soak: &str) -> Row {
        Row::Triple {
            sv: py_float(sv).ok_or_else(|| sv.to_owned()),
            ramp: parse_int(ramp),
            soak: parse_int(soak),
        }
    }

    #[test]
    fn splits_one_row_per_segment() {
        assert_eq!(
            rows("SETRS::270.0::3::0::SETRS::300.0::4::1"),
            vec![triple("270.0", "3", "0"), triple("300.0", "4", "1")]
        );
    }

    #[test]
    fn a_trailing_separator_is_removed() {
        assert_eq!(rows("SETRS::270.0::3::0::"), vec![triple("270.0", "3", "0")]);
    }

    #[test]
    fn text_before_the_first_setrs_is_a_segment() {
        // Python keeps the first part when it is not empty.
        assert_eq!(
            rows("300::3::0SETRS::310::3::0"),
            vec![triple("300", "3", "0"), triple("310", "3", "0")]
        );
    }

    #[test]
    fn padding_to_four_parts_is_computed_but_not_counted() {
        let command = parse("SETRS::300::3::0").expect("parses");
        assert_eq!(command.count(), 1, "the padding is not a segment");
    }

    #[test]
    fn a_short_last_segment_is_not_a_triple() {
        // "SETRS::300": the temperature exists, so padding works, but the row has one field.
        assert_eq!(rows("SETRS::300"), vec![Row::Fields(1)]);
    }

    #[test]
    fn a_last_segment_without_separator_fails_padding() {
        assert_eq!(parse("SETRS300"), Err(RampSoakError::Malformed));
    }

    #[test]
    fn an_empty_command_fails_padding() {
        assert_eq!(parse(""), Err(RampSoakError::Malformed));
        assert_eq!(parse("SETRS"), Err(RampSoakError::Malformed));
    }

    #[test]
    fn an_empty_middle_segment_is_a_row_error_not_a_parse_error() {
        assert_eq!(rows("SETRSSETRS::300::3::0"), vec![Row::Empty, triple("300", "3", "0")]);
    }

    #[test]
    fn two_separators_make_a_row_with_no_fields() {
        // "::" splits to ["", ""]. Python drops both empty parts and is left with no fields.
        assert_eq!(rows("SETRS::"), vec![Row::Fields(0)]);
    }

    #[test]
    fn bad_numbers_are_kept_per_field() {
        assert_eq!(
            rows("SETRS::abc::3.0::x"),
            vec![Row::Triple {
                sv: Err("abc".to_owned()),
                ramp: Err("3.0".to_owned()),
                soak: Err("x".to_owned()),
            }]
        );
    }

    #[test]
    fn python_whitespace_and_signs_are_accepted() {
        assert_eq!(
            rows("SETRS:: 280.5 ::+3::-0"),
            vec![Row::Triple { sv: Ok(280.5), ramp: Ok(3), soak: Ok(0) }]
        );
    }

    #[test]
    fn nan_and_infinity_parse_as_python_floats() {
        // Python float("nan") and float("inf") are valid. The range check happens when writing.
        assert!(matches!(rows("SETRS::nan::3::0")[0], Row::Triple { sv: Ok(v), .. } if v.is_nan()));
        assert!(matches!(rows("SETRS::inf::3::0")[0], Row::Triple { sv: Ok(v), .. } if v.is_infinite()));
    }

    #[test]
    fn underscores_are_rejected_unlike_python() {
        // Python float("1_000") and int("1_0") are valid. This port documents the difference and
        // rejects them.
        assert!(matches!(rows("SETRS::1_000::3::0")[0], Row::Triple { sv: Err(_), .. }));
        assert!(matches!(rows("SETRS::300::1_0::0")[0], Row::Triple { ramp: Err(_), .. }));
    }

    #[test]
    fn count_check_matches_the_python_expression() {
        // `not n%4 or n > 16`: multiples of four and anything above 16.
        for n in 1..=20 {
            let expected_rejected = n % 4 == 0 || n > 16;
            assert_eq!(check_count(PidModel::Pxg4, n).is_err(), expected_rejected, "PXG4 n={n}");
        }
        // `not n%4 or n > 8`.
        for n in 1..=12 {
            let expected_rejected = n % 4 == 0 || n > 8;
            assert_eq!(check_count(PidModel::Pxr, n).is_err(), expected_rejected, "PXR n={n}");
        }
        assert!(check_count(PidModel::Pxf, 4).is_ok());
    }

    #[test]
    fn the_four_segment_example_in_python_is_rejected() {
        let command = parse("SETRS::270.0::3::0::SETRS::300.0::3::0::SETRS::350.0::3::0::SETRS::400.0::3::0")
            .expect("parses");
        let plan = plan(&mut RampSoakCache::new(PidModel::Pxg4), 1, &command);
        assert_eq!(plan.error, Some(RampSoakError::CountRejected { model: PidModel::Pxg4, count: 4 }));
        assert!(plan.steps.is_empty());
    }

    #[test]
    fn registers_match_the_python_dictionaries() {
        assert_eq!(segment_registers(PidModel::Pxg4, 1), Some([41_581, 41_582, 41_583]));
        assert_eq!(segment_registers(PidModel::Pxg4, 16), Some([41_626, 41_627, 41_628]));
        assert_eq!(segment_registers(PidModel::Pxf, 2), Some([42_584, 42_585, 42_586]));
        assert_eq!(segment_registers(PidModel::Pxr, 1), Some([41_057, 41_065, 41_066]));
        assert_eq!(segment_registers(PidModel::Pxr, 8), Some([41_064, 41_079, 41_080]));
        assert_eq!(segment_registers(PidModel::Pxr, 9), None);
        assert_eq!(segment_registers(PidModel::Pxg4, 17), None);
    }

    #[test]
    fn defaults_match_python() {
        let g = RampSoakCache::new(PidModel::Pxg4);
        assert_eq!(g.segment(1), Some(Segment { sv: 270.0, ramp: 180, soak: 0 }));
        assert_eq!(g.segment(16), Some(Segment { sv: 580.0, ramp: 180, soak: 0 }));
        assert_eq!(g.segment(17), None);
        let r = RampSoakCache::new(PidModel::Pxr);
        assert_eq!(r.segment(8), Some(Segment { sv: 100.0, ramp: 3, soak: 0 }));
        assert_eq!(r.segment(9), None);
        assert_eq!(RampSoakCache::new(PidModel::Pxf).segment(3), g.segment(3));
    }

    #[test]
    fn a_word_is_truncated_and_range_checked() {
        assert_eq!(encode_word(1, "SV", 2703.9999, 270.4), Ok(2703));
        assert_eq!(encode_word(1, "SV", 0.0, 0.0), Ok(0));
        assert_eq!(encode_word(1, "SV", 65_535.0, 6553.5), Ok(65_535));
        assert!(matches!(encode_word(1, "SV", 65_536.0, 6553.6), Err(RampSoakError::OutOfRange { .. })));
        assert!(matches!(encode_word(1, "SV", -1.0, -0.1), Err(RampSoakError::OutOfRange { .. })));
        assert!(matches!(encode_word(1, "SV", f64::NAN, f64::NAN), Err(RampSoakError::OutOfRange { .. })));
        assert!(matches!(encode_word(1, "SV", f64::INFINITY, f64::INFINITY), Err(RampSoakError::OutOfRange { .. })));
    }

    #[test]
    fn a_negative_fraction_truncates_to_zero_like_python() {
        // Python int(-0.1) is 0, so -0.01 degrees is a valid SV of 0.
        assert_eq!(encode_word(1, "SV", -0.1, -0.01), Ok(0));
    }

    #[test]
    fn a_failing_row_keeps_the_frames_before_it() {
        let command = parse("SETRS::280.0::3::0::SETRS::300::3").expect("parses");
        let plan = plan(&mut RampSoakCache::new(PidModel::Pxg4), 1, &command);
        assert_eq!(plan.error, Some(RampSoakError::Fields { segment: 2, count: 2 }));
        assert_eq!(plan.frames().len(), 3, "segment 1 is written, segment 2 stops, no switch-on");
    }

    #[test]
    fn pxf_three_field_rows_do_nothing_but_still_switch_on() {
        let command = parse("SETRS::abc::x::y").expect("parses");
        let mut cache = RampSoakCache::new(PidModel::Pxf);
        let plan = plan(&mut cache, 3, &command);
        assert_eq!(plan.error, None);
        assert_eq!(plan.frames(), vec![frame(3, 42_082, 1).unwrap()]);
        assert_eq!(cache, RampSoakCache::new(PidModel::Pxf), "PXF rows do not touch the cache");
    }

    #[test]
    fn an_unchanged_segment_is_not_written() {
        let command = parse("SETRS::270.0::180::0").expect("parses");
        let plan = plan(&mut RampSoakCache::new(PidModel::Pxg4), 1, &command);
        assert_eq!(plan.frames(), vec![frame(1, 41_082, 1).unwrap()]);
    }

    #[test]
    fn a_failed_row_keeps_the_sv_it_stored() {
        // Python stores the SV before it converts the ramp. The stored SV stays after the error.
        let command = parse("SETRS::300::abc::0").expect("parses");
        let mut cache = RampSoakCache::new(PidModel::Pxg4);
        let plan = plan(&mut cache, 1, &command);
        assert!(matches!(plan.error, Some(RampSoakError::NotANumber { field: "ramp", .. })));
        assert_eq!(cache.segment(1).map(|s| s.sv), Some(300.0));
        assert_eq!(cache.segment(1).map(|s| s.ramp), Some(180));
    }
}
