//! Big-endian value codecs and value post-processing.
//!
//! Mirrors python-snap7's `snap7.util.getters` / `snap7.util.setters` (get_int, set_int,
//! get_dint, set_dint, get_real, set_real, get_bool, set_bool) and artisan's
//! `processChannelData` / `fromCtoFstrict` / `fromFtoCstrict` helpers.

use crate::error::S7Error;

/// Reads `N` bytes at `index`, failing when the buffer is too short.
fn bytes_at<const N: usize>(buf: &[u8], index: usize) -> Result<[u8; N], S7Error> {
    buf.get(index..index + N)
        .and_then(|s| <[u8; N]>::try_from(s).ok())
        .ok_or(S7Error::ShortRead { expected: index + N, got: buf.len() })
}

fn write_bytes<const N: usize>(buf: &mut [u8], index: usize, value: [u8; N]) -> Result<(), S7Error> {
    let len = buf.len();
    let dst = buf
        .get_mut(index..index + N)
        .ok_or(S7Error::ShortRead { expected: index + N, got: len })?;
    dst.copy_from_slice(&value);
    Ok(())
}

/// Signed 16-bit big-endian integer (snap7 `get_int`).
pub fn get_int(buf: &[u8], index: usize) -> Result<i16, S7Error> {
    Ok(i16::from_be_bytes(bytes_at::<2>(buf, index)?))
}

/// Writes the low 16 bits of `value` big-endian (snap7 `set_int` wraps two's complement).
pub fn set_int(buf: &mut [u8], index: usize, value: i64) -> Result<(), S7Error> {
    write_bytes(buf, index, ((value & 0xFFFF) as u16).to_be_bytes())
}

/// Signed 32-bit big-endian integer (snap7 `get_dint`).
pub fn get_dint(buf: &[u8], index: usize) -> Result<i32, S7Error> {
    Ok(i32::from_be_bytes(bytes_at::<4>(buf, index)?))
}

/// Writes the low 32 bits of `value` big-endian (snap7 `set_dint`).
pub fn set_dint(buf: &mut [u8], index: usize, value: i64) -> Result<(), S7Error> {
    write_bytes(buf, index, ((value & 0xFFFF_FFFF) as u32).to_be_bytes())
}

/// IEEE-754 single precision big-endian, widened to f64 (snap7 `get_real`).
pub fn get_real(buf: &[u8], index: usize) -> Result<f64, S7Error> {
    Ok(f64::from(f32::from_be_bytes(bytes_at::<4>(buf, index)?)))
}

/// Encodes `value` as big-endian f32 (snap7 `set_real`, which uses struct '>f').
/// Finite values beyond the f32 range are rejected, as Python's struct.pack does.
pub fn set_real(buf: &mut [u8], index: usize, value: f64) -> Result<(), S7Error> {
    if value.is_finite() && value.abs() > f64::from(f32::MAX) {
        return Err(S7Error::InvalidArgument(format!("{value} too large for a 32 bit real")));
    }
    write_bytes(buf, index, (value as f32).to_be_bytes())
}

/// Reads bit `bit_index` (0..=7) of the byte at `index` (snap7 `get_bool`).
pub fn get_bool(buf: &[u8], index: usize, bit_index: u8) -> Result<bool, S7Error> {
    check_bit(bit_index)?;
    Ok(bytes_at::<1>(buf, index)?[0] & (1 << bit_index) != 0)
}

/// Sets or clears bit `bit_index` (0..=7) of the byte at `index` (snap7 `set_bool`).
pub fn set_bool(buf: &mut [u8], index: usize, bit_index: u8, value: bool) -> Result<(), S7Error> {
    check_bit(bit_index)?;
    let mut byte = bytes_at::<1>(buf, index)?[0];
    if value {
        byte |= 1 << bit_index;
    } else {
        byte &= !(1 << bit_index);
    }
    write_bytes(buf, index, [byte])
}

fn check_bit(bit_index: u8) -> Result<(), S7Error> {
    if bit_index > 7 {
        return Err(S7Error::InvalidArgument(format!("bit index {bit_index} out of range 0..=7")));
    }
    Ok(())
}

/// Python 3 `round()` semantics (round half to even), returned as an integer.
/// Non-finite values are rejected as Python's `int(round(nan))` raises.
pub fn py_round(value: f64) -> Result<i64, S7Error> {
    if !value.is_finite() {
        return Err(S7Error::InvalidArgument(format!("cannot round {value}")));
    }
    Ok(value.round_ties_even() as i64)
}

/// Channel divider (artisan `div` setting): 0 none, 1 divide by 10, 2 divide by 100.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Divider {
    #[default]
    None,
    Tenth,
    Hundredth,
}

impl Divider {
    /// Maps the settings code; unknown codes apply no divider, as in Python.
    pub fn from_code(code: i32) -> Self {
        match code {
            1 => Divider::Tenth,
            2 => Divider::Hundredth,
            _ => Divider::None,
        }
    }
}

/// Temperature unit of a channel or of the display (artisan `mode`: 1 C, 2 F).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TempUnit {
    #[default]
    None,
    Celsius,
    Fahrenheit,
}

impl TempUnit {
    /// Maps the settings code; unknown codes mean "no unit", as in Python.
    pub fn from_code(code: i32) -> Self {
        match code {
            1 => TempUnit::Celsius,
            2 => TempUnit::Fahrenheit,
            _ => TempUnit::None,
        }
    }
}

/// Celsius to Fahrenheit, same operation order as artisan `fromCtoFstrict`. -1 passes through.
pub fn c_to_f_strict(c: f64) -> f64 {
    if c == -1.0 {
        return c;
    }
    (c * 9.0 / 5.0) + 32.0
}

/// Fahrenheit to Celsius, same operation order as artisan `fromFtoCstrict`. -1 passes through.
pub fn f_to_c_strict(f: f64) -> f64 {
    if f == -1.0 {
        return f;
    }
    (f - 32.0) * (5.0 / 9.0)
}

/// Applies divider and unit conversion to a raw channel value (artisan `processChannelData`).
/// `channel_unit` is the unit the device reports in, `display_unit` the unit artisan shows.
pub fn process_channel_value(
    raw: f64,
    divider: Divider,
    channel_unit: TempUnit,
    display_unit: TempUnit,
) -> f64 {
    if raw == -1.0 {
        return -1.0;
    }
    let res = match divider {
        Divider::Tenth => raw / 10.0,
        Divider::Hundredth => raw / 100.0,
        Divider::None => raw,
    };
    match (channel_unit, display_unit) {
        (TempUnit::Celsius, TempUnit::Fahrenheit) => c_to_f_strict(res),
        (TempUnit::Fahrenheit, TempUnit::Celsius) => f_to_c_strict(res),
        _ => res,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_big_endian_vectors_from_python_tests() {
        // test_s7port: cached bytes 0x16,0x2E decode to 5678
        assert_eq!(get_int(&[0x16, 0x2E], 0).unwrap(), 5678);
        assert_eq!(get_int(&[0xFF, 0xFE], 0).unwrap(), -2);
        assert_eq!(get_int(&[0x26, 0x94], 0).unwrap(), 9876);
        assert_eq!(get_int(&[0x80, 0x00], 0).unwrap(), i16::MIN);
    }

    #[test]
    fn int_set_wraps_to_16_bits() {
        let mut b = [0u8; 2];
        set_int(&mut b, 0, 1234).unwrap();
        assert_eq!(b, [0x04, 0xD2]);
        set_int(&mut b, 0, -1).unwrap();
        assert_eq!(b, [0xFF, 0xFF]);
        set_int(&mut b, 0, 0x1_0005).unwrap();
        assert_eq!(b, [0x00, 0x05]);
    }

    #[test]
    fn dint_roundtrip() {
        let mut b = [0u8; 4];
        set_dint(&mut b, 0, -100_000).unwrap();
        assert_eq!(get_dint(&b, 0).unwrap(), -100_000);
        assert_eq!(b, (-100_000i32).to_be_bytes());
    }

    #[test]
    fn real_vectors_from_python_tests() {
        // test_s7port: 0x44297333 and 0x43E4C7AE as IEEE single precision
        assert_eq!(get_real(&[0x44, 0x29, 0x73, 0x33], 0).unwrap(), f64::from(f32::from_bits(0x4429_7333)));
        assert_eq!(get_real(&[0x43, 0xE4, 0xC7, 0xAE], 0).unwrap(), f64::from(f32::from_bits(0x43E4_C7AE)));
        let mut b = [0u8; 4];
        set_real(&mut b, 0, 123.45).unwrap();
        assert_eq!(b, 123.45f32.to_be_bytes());
    }

    #[test]
    fn real_set_rejects_out_of_range() {
        let mut b = [0u8; 4];
        assert!(set_real(&mut b, 0, 1e300).is_err());
        assert!(set_real(&mut b, 0, f64::INFINITY).is_ok(), "infinity is representable in f32");
    }

    #[test]
    fn bool_get_and_set() {
        let buf = [0b0000_0101u8];
        assert!(get_bool(&buf, 0, 0).unwrap());
        assert!(!get_bool(&buf, 0, 1).unwrap());
        assert!(get_bool(&buf, 0, 2).unwrap());
        let mut b = [0u8];
        set_bool(&mut b, 0, 7, true).unwrap();
        assert_eq!(b, [0x80]);
        set_bool(&mut b, 0, 7, false).unwrap();
        assert_eq!(b, [0x00]);
        assert!(get_bool(&buf, 0, 8).is_err());
        assert!(set_bool(&mut b, 0, 8, true).is_err());
    }

    #[test]
    fn short_buffers_are_errors() {
        assert!(get_int(&[0x01], 0).is_err());
        assert!(get_real(&[0x01, 0x02, 0x03], 0).is_err());
        assert!(get_bool(&[], 0, 0).is_err());
    }

    #[test]
    fn python_round_is_half_to_even() {
        assert_eq!(py_round(2.5).unwrap(), 2);
        assert_eq!(py_round(3.5).unwrap(), 4);
        assert_eq!(py_round(-2.5).unwrap(), -2);
        assert_eq!(py_round(2.4).unwrap(), 2);
        assert_eq!(py_round(-2.6).unwrap(), -3);
        assert!(py_round(f64::NAN).is_err());
    }

    #[test]
    fn dividers_and_codes() {
        assert_eq!(Divider::from_code(0), Divider::None);
        assert_eq!(Divider::from_code(1), Divider::Tenth);
        assert_eq!(Divider::from_code(2), Divider::Hundredth);
        assert_eq!(Divider::from_code(7), Divider::None);
        assert_eq!(process_channel_value(1234.0, Divider::Tenth, TempUnit::None, TempUnit::None), 123.4);
        assert_eq!(process_channel_value(1234.0, Divider::Hundredth, TempUnit::None, TempUnit::None), 12.34);
        assert_eq!(process_channel_value(-1.0, Divider::Tenth, TempUnit::Celsius, TempUnit::Fahrenheit), -1.0);
    }

    #[test]
    fn temperature_conversion_matches_python_formulas() {
        assert_eq!(c_to_f_strict(0.0), 32.0);
        assert_eq!(c_to_f_strict(100.0), 212.0);
        assert_eq!(c_to_f_strict(-1.0), -1.0);
        assert!((f_to_c_strict(212.0) - 100.0).abs() < 1e-12);
        assert_eq!(f_to_c_strict(32.0), 0.0);
        assert_eq!(process_channel_value(100.0, Divider::None, TempUnit::Celsius, TempUnit::Fahrenheit), 212.0);
        assert_eq!(process_channel_value(100.0, Divider::None, TempUnit::Celsius, TempUnit::Celsius), 100.0);
        assert_eq!(process_channel_value(100.0, Divider::None, TempUnit::None, TempUnit::Fahrenheit), 100.0);
    }
}
