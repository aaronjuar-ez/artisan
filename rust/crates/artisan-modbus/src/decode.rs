//! Pure value conversions: register words to values and back, BCD, divider and
//! temperature scale. These mirror Artisan's Python helpers (`convert_*` in
//! `modbusport.py`, `convert_to_bcd`/`convert_from_bcd`, `processChannelData`
//! in `comm.py`, `fromCtoFstrict`/`fromFtoCstrict` in `util.py`).
//!
//! Functions that Python signals with a `-1` sentinel return `None` here.

use crate::config::{ByteOrder, ChannelMode, DataFormat, DisplayScale, Divider, Order, WordOrder};
use crate::error::Error;

/// Swaps the bytes of a register when the byte order is little-endian.
fn apply_byte_order(word: u16, byte: ByteOrder) -> u16 {
    match byte {
        ByteOrder::Big => word,
        ByteOrder::Little => word.swap_bytes(),
    }
}

/// Decodes one 16-bit unsigned value. Expects exactly one register.
#[must_use]
pub fn u16_from_registers(registers: &[u16], order: Order) -> Option<u16> {
    match registers {
        [r] => Some(apply_byte_order(*r, order.byte)),
        _ => None,
    }
}

/// Decodes one 16-bit signed value. Expects exactly one register.
#[must_use]
pub fn i16_from_registers(registers: &[u16], order: Order) -> Option<i16> {
    u16_from_registers(registers, order).map(|v| v as i16)
}

/// Decodes a 32-bit unsigned value from two registers.
#[must_use]
pub fn u32_from_registers(registers: &[u16], order: Order) -> Option<u32> {
    match *registers {
        [a, b] => {
            let (high, low) = match order.word {
                WordOrder::Big => (a, b),
                WordOrder::Little => (b, a),
            };
            let high = u32::from(apply_byte_order(high, order.byte));
            let low = u32::from(apply_byte_order(low, order.byte));
            Some((high << 16) | low)
        }
        _ => None,
    }
}

/// Decodes a 32-bit signed value from two registers.
#[must_use]
pub fn i32_from_registers(registers: &[u16], order: Order) -> Option<i32> {
    u32_from_registers(registers, order).map(|v| v as i32)
}

/// Decodes an IEEE 754 single precision float from two registers. The result is widened to `f64`.
#[must_use]
pub fn f32_from_registers(registers: &[u16], order: Order) -> Option<f64> {
    u32_from_registers(registers, order).map(|bits| f64::from(f32::from_bits(bits)))
}

/// Encodes a 16-bit unsigned value as one register.
#[must_use]
pub fn u16_to_registers(value: u16, order: Order) -> [u16; 1] {
    [apply_byte_order(value, order.byte)]
}

/// Encodes a 32-bit value (bit pattern) as two registers.
#[must_use]
pub fn u32_to_registers(value: u32, order: Order) -> [u16; 2] {
    let high = apply_byte_order((value >> 16) as u16, order.byte);
    let low = apply_byte_order(value as u16, order.byte);
    match order.word {
        WordOrder::Big => [high, low],
        WordOrder::Little => [low, high],
    }
}

/// Encodes a signed 32-bit value as two registers.
#[must_use]
pub fn i32_to_registers(value: i32, order: Order) -> [u16; 2] {
    u32_to_registers(value as u32, order)
}

/// Encodes an `f32` (rounded from `value`) as two registers.
#[must_use]
pub fn f32_to_registers(value: f64, order: Order) -> [u16; 2] {
    u32_to_registers((value as f32).to_bits(), order)
}

/// Unpacks a BCD value into its decimal value. Invalid nibbles (above 9) are
/// weighted as-is, like the Python implementation does.
#[must_use]
pub fn bcd_to_decimal(bcd: u64) -> u64 {
    let mut value = bcd;
    let mut place: u64 = 1;
    let mut decimal: u64 = 0;
    while value > 0 {
        decimal += (value & 0xf) * place;
        value >>= 4;
        place *= 10;
    }
    decimal
}

/// Packs a decimal value into BCD. Negative values give 0, as in Python.
/// Returns `None` if the result would need more than 16 BCD digits.
#[must_use]
pub fn decimal_to_bcd(value: i64) -> Option<u64> {
    let mut value = value;
    let mut bcd: u64 = 0;
    let mut place: u32 = 0;
    while value > 0 {
        let nibble = (value % 10) as u64;
        bcd |= nibble.checked_shl(place)?;
        value /= 10;
        place += 4;
    }
    Some(bcd)
}

/// Decodes raw register words according to `format`.
#[must_use]
pub fn decode_registers(format: DataFormat, registers: &[u16], order: Order) -> Option<f64> {
    match format {
        DataFormat::UInt16 => u16_from_registers(registers, order).map(f64::from),
        DataFormat::Int16 => i16_from_registers(registers, order).map(f64::from),
        DataFormat::UInt32 => u32_from_registers(registers, order).map(f64::from),
        DataFormat::Int32 => i32_from_registers(registers, order).map(f64::from),
        DataFormat::Float32 => f32_from_registers(registers, order),
        DataFormat::Bcd16 => {
            u16_from_registers(registers, order).map(|v| bcd_to_decimal(u64::from(v)) as f64)
        }
        DataFormat::Bcd32 => {
            u32_from_registers(registers, order).map(|v| bcd_to_decimal(u64::from(v)) as f64)
        }
    }
}

/// Decodes a single coil or discrete input. Expects exactly one bit.
#[must_use]
pub fn decode_bit(bits: &[bool]) -> Option<f64> {
    match bits {
        [b] => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Rounds half to even (Python `round`) and converts to an integer.
///
/// Errors on non-finite input or values outside the `i64` range.
pub fn round_to_integer(value: f64) -> Result<i64, Error> {
    if !value.is_finite() {
        return Err(Error::NonFiniteValue);
    }
    let rounded = value.round_ties_even();
    // 2^63 is exactly representable as f64 and is the exclusive upper bound of i64.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if (-LIMIT..LIMIT).contains(&rounded) {
        Ok(rounded as i64)
    } else {
        Err(Error::OutOfRange { value })
    }
}

/// Converts a MODBUS address as shown in Artisan's UI (for example 40001 or 30001) into a
/// zero-based register number (Python `address2register`). Functions 3 and 6 use the
/// 4xxxx range; all others use the 3xxxx range. The address is truncated to an integer.
#[must_use]
pub fn address_to_register(address: f64, function_code: u8) -> i64 {
    let base = if matches!(function_code, 3 | 6) {
        40001
    } else {
        30001
    };
    address.trunc() as i64 - base
}

/// Converts a register-sized integer (0..=65535) from a rounded value.
pub fn to_u16(value: i64) -> Result<u16, Error> {
    u16::try_from(value).map_err(|_| Error::OutOfRange {
        value: value as f64,
    })
}

/// Celsius to Fahrenheit, passing the `-1` sentinel through unchanged (Python `fromCtoFstrict`).
#[must_use]
pub fn celsius_to_fahrenheit(c: f64) -> f64 {
    if c == -1.0 {
        return c;
    }
    (c * 9.0 / 5.0) + 32.0
}

/// Fahrenheit to Celsius, passing the `-1` sentinel through unchanged (Python `fromFtoCstrict`).
#[must_use]
pub fn fahrenheit_to_celsius(f: f64) -> f64 {
    if f == -1.0 {
        return f;
    }
    (f - 32.0) * (5.0 / 9.0)
}

/// Applies the channel divider and temperature scale to a raw reading (Python `processChannelData`).
///
/// A raw value of exactly `-1` is Artisan's "no reading" sentinel and yields `None`, as
/// does a result that is `-1` after processing.
#[must_use]
pub fn process_reading(
    raw: Option<f64>,
    divider: Divider,
    mode: ChannelMode,
    display: DisplayScale,
) -> Option<f64> {
    let raw = raw?;
    if raw == -1.0 {
        return None;
    }
    let value = raw / divider.divisor();
    let value = match (mode, display) {
        (ChannelMode::Celsius, DisplayScale::Fahrenheit) => celsius_to_fahrenheit(value),
        (ChannelMode::Fahrenheit, DisplayScale::Celsius) => fahrenheit_to_celsius(value),
        _ => value,
    };
    if value == -1.0 {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ByteOrder, WordOrder};

    fn little() -> Order {
        Order {
            word: WordOrder::Little,
            byte: ByteOrder::Big,
        }
    }

    fn big() -> Order {
        Order {
            word: WordOrder::Big,
            byte: ByteOrder::Big,
        }
    }

    #[test]
    fn bcd_to_decimal_matches_python_cases() {
        for (bcd, decimal) in [
            (0, 0),
            (1, 1),
            (9, 9),
            (16, 10),
            (21, 15),
            (153, 99),
            (291, 123),
            (39321, 9999),
        ] {
            assert_eq!(bcd_to_decimal(bcd), decimal, "bcd {bcd:#x}");
        }
    }

    #[test]
    fn decimal_to_bcd_matches_python_cases() {
        for (decimal, bcd) in [
            (0, 0),
            (1, 1),
            (9, 9),
            (10, 16),
            (15, 21),
            (99, 153),
            (123, 291),
            (9999, 39321),
        ] {
            assert_eq!(decimal_to_bcd(decimal), Some(bcd), "decimal {decimal}");
        }
    }

    #[test]
    fn bcd_round_trip() {
        for v in [0_i64, 1, 9, 10, 15, 99, 123, 456, 9999, 12_345_678] {
            let bcd = decimal_to_bcd(v).unwrap();
            assert_eq!(bcd_to_decimal(bcd), v as u64);
        }
    }

    #[test]
    fn bcd_negative_packs_to_zero() {
        assert_eq!(decimal_to_bcd(-5), Some(0));
    }

    #[test]
    fn bcd_too_many_digits_is_none() {
        assert_eq!(decimal_to_bcd(10_000_000_000_000_000), None); // 17 digits
        assert!(decimal_to_bcd(9_999_999_999_999_999).is_some()); // 16 digits
    }

    #[test]
    fn invalid_bcd_nibbles_are_weighted_mathematically() {
        // 0xAB: 0xB * 1 + 0xA * 10 = 111, as the Python implementation computes it
        assert_eq!(bcd_to_decimal(0xAB), 0xB + 0xA * 10);
    }

    #[test]
    fn float_to_registers_word_order() {
        assert_eq!(f32_to_registers(12.2, little()), [13107, 16707]);
        assert_eq!(f32_to_registers(12.2, big()), [16707, 13107]);
        assert_eq!(f32_to_registers(0.0, little()), [0, 0]);
        assert_eq!(f32_to_registers(-1.5, little()), [0, 49088]);
        assert_eq!(f32_to_registers(-1.5, big()), [49088, 0]);
    }

    #[test]
    fn float_from_registers_word_order() {
        assert!((f32_from_registers(&[13107, 16707], little()).unwrap() - 12.2).abs() < 0.01);
        assert!((f32_from_registers(&[16707, 13107], big()).unwrap() - 12.2).abs() < 0.01);
        assert_eq!(f32_from_registers(&[0, 0], little()), Some(0.0));
        assert_eq!(f32_from_registers(&[0, 0], big()), Some(0.0));
    }

    #[test]
    fn u16_round_trip_and_wrong_length() {
        assert_eq!(u16_from_registers(&[3451], little()), Some(3451));
        assert_eq!(u16_from_registers(&[65535], little()), Some(65535));
        assert_eq!(u16_from_registers(&[], little()), None);
        assert_eq!(u16_from_registers(&[1, 2], little()), None);
        assert_eq!(u16_to_registers(3451, little()), [3451]);
    }

    #[test]
    fn i16_sign_handling() {
        assert_eq!(i16_from_registers(&[13107], little()), Some(13107));
        assert_eq!(i16_from_registers(&[32768], little()), Some(-32768));
        assert_eq!(i16_from_registers(&[65535], little()), Some(-1));
    }

    #[test]
    fn u32_from_registers_word_order() {
        assert_eq!(
            u32_from_registers(&[321, 12100], little()),
            Some(792_985_921)
        );
        assert_eq!(u32_from_registers(&[12100, 321], big()), Some(792_985_921));
        assert_eq!(u32_from_registers(&[0, 0], little()), Some(0));
        assert_eq!(
            u32_from_registers(&[65535, 65535], little()),
            Some(4_294_967_295)
        );
        assert_eq!(
            u32_from_registers(&[65535, 65535], big()),
            Some(4_294_967_295)
        );
        assert_eq!(u32_from_registers(&[123], little()), None);
    }

    #[test]
    fn i32_from_registers_word_order() {
        assert_eq!(i32_from_registers(&[13107, 12], little()), Some(799_539));
        assert_eq!(i32_from_registers(&[62085, 65535], little()), Some(-3451));
        assert_eq!(i32_from_registers(&[65535, 62085], big()), Some(-3451));
        assert_eq!(i32_from_registers(&[65535, 65535], little()), Some(-1));
    }

    #[test]
    fn i32_to_registers_word_order() {
        assert_eq!(i32_to_registers(74510, little()), [8974, 1]);
        assert_eq!(i32_to_registers(74510, big()), [1, 8974]);
        assert_eq!(i32_to_registers(-3451, little()), [62085, 65535]);
        assert_eq!(i32_to_registers(-3451, big()), [65535, 62085]);
        assert_eq!(i32_to_registers(-1, little()), [65535, 65535]);
        assert_eq!(i32_to_registers(0, big()), [0, 0]);
    }

    #[test]
    fn byte_order_little_swaps_bytes_within_each_register() {
        let order = Order {
            word: WordOrder::Big,
            byte: ByteOrder::Little,
        };
        // 0x1234 stored as little-endian bytes arrives as 0x3412
        assert_eq!(u16_from_registers(&[0x3412], order), Some(0x1234));
        assert_eq!(u16_to_registers(0x1234, order), [0x3412]);
        // value 0x12345678 with byte swapping: high register 0x3412, low 0x7856
        assert_eq!(u32_to_registers(0x1234_5678, order), [0x3412, 0x7856]);
        assert_eq!(
            u32_from_registers(&[0x3412, 0x7856], order),
            Some(0x1234_5678)
        );
    }

    #[test]
    fn byte_and_word_order_round_trip() {
        for word in [WordOrder::Big, WordOrder::Little] {
            for byte in [ByteOrder::Big, ByteOrder::Little] {
                let order = Order { word, byte };
                for v in [0_u32, 1, 0xdead_beef, 0x8000_0000, u32::MAX] {
                    let regs = u32_to_registers(v, order);
                    assert_eq!(u32_from_registers(&regs, order), Some(v));
                }
                let regs = f32_to_registers(-273.15, order);
                let back = f32_from_registers(&regs, order).unwrap();
                assert!((back - (-273.15)).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn decode_registers_dispatches_by_format() {
        assert_eq!(
            decode_registers(DataFormat::UInt16, &[65535], little()),
            Some(65535.0)
        );
        assert_eq!(
            decode_registers(DataFormat::Int16, &[65535], little()),
            Some(-1.0)
        );
        assert_eq!(
            decode_registers(DataFormat::Int32, &[62085, 65535], little()),
            Some(-3451.0)
        );
        assert_eq!(
            decode_registers(DataFormat::UInt32, &[321, 12100], little()),
            Some(792_985_921.0)
        );
        assert_eq!(
            decode_registers(DataFormat::Bcd16, &[0x0234], little()),
            Some(234.0)
        );
        assert_eq!(
            decode_registers(DataFormat::Bcd32, &[0x5678, 0x1234], little()),
            Some(12_345_678.0)
        );
        assert_eq!(
            decode_registers(DataFormat::Bcd32, &[0x5678], little()),
            None
        );
    }

    #[test]
    fn decode_bit_requires_exactly_one_bit() {
        assert_eq!(decode_bit(&[true]), Some(1.0));
        assert_eq!(decode_bit(&[false]), Some(0.0));
        assert_eq!(decode_bit(&[true, false]), None);
        assert_eq!(decode_bit(&[]), None);
    }

    #[test]
    fn round_to_integer_is_half_to_even_like_python() {
        assert_eq!(round_to_integer(2.5).unwrap(), 2);
        assert_eq!(round_to_integer(3.5).unwrap(), 4);
        assert_eq!(round_to_integer(-2.5).unwrap(), -2);
        assert_eq!(round_to_integer(2.4).unwrap(), 2);
        assert_eq!(round_to_integer(-0.4).unwrap(), 0);
        assert!(matches!(
            round_to_integer(f64::NAN),
            Err(Error::NonFiniteValue)
        ));
        assert!(matches!(
            round_to_integer(f64::INFINITY),
            Err(Error::NonFiniteValue)
        ));
        assert!(matches!(
            round_to_integer(1e30),
            Err(Error::OutOfRange { .. })
        ));
    }

    #[test]
    fn address_to_register_matches_python_cases() {
        let cases: [(f64, u8, i64); 12] = [
            (40001.0, 3, 0),
            (40002.0, 3, 1),
            (40100.0, 3, 99),
            (40001.0, 6, 0),
            (30001.0, 4, 0),
            (30002.0, 4, 1),
            (30100.0, 4, 99),
            (30001.0, 1, 0),
            (30001.0, 2, 0),
            (30001.0, 5, 0),
            (40001.5, 3, 0),
            (49999.0, 3, 9998),
        ];
        for (address, code, expected) in cases {
            assert_eq!(
                address_to_register(address, code),
                expected,
                "address {address} code {code}"
            );
        }
        assert_eq!(address_to_register(39999.0, 4), 9998);
    }

    #[test]
    fn to_u16_range() {
        assert_eq!(to_u16(0).unwrap(), 0);
        assert_eq!(to_u16(65535).unwrap(), 65535);
        assert!(matches!(to_u16(65536), Err(Error::OutOfRange { value }) if value == 65536.0));
        assert!(matches!(to_u16(-1), Err(Error::OutOfRange { value }) if value == -1.0));
    }

    #[test]
    fn celsius_fahrenheit_conversion() {
        assert!((celsius_to_fahrenheit(100.0) - 212.0).abs() < 1e-9);
        assert!((celsius_to_fahrenheit(0.0) - 32.0).abs() < 1e-9);
        assert!((fahrenheit_to_celsius(212.0) - 100.0).abs() < 1e-9);
        assert!((fahrenheit_to_celsius(32.0)).abs() < 1e-9);
        assert_eq!(celsius_to_fahrenheit(-1.0), -1.0);
        assert_eq!(fahrenheit_to_celsius(-1.0), -1.0);
    }

    #[test]
    fn process_reading_applies_divider_then_scale() {
        // 2000 / 10 = 200 C, displayed in F
        assert_eq!(
            process_reading(
                Some(2000.0),
                Divider::Tenth,
                ChannelMode::Celsius,
                DisplayScale::Fahrenheit
            ),
            Some(392.0)
        );
        // 3212 / 100 = 32.12 F, displayed in C
        let c = process_reading(
            Some(3212.0),
            Divider::Hundredth,
            ChannelMode::Fahrenheit,
            DisplayScale::Celsius,
        )
        .unwrap();
        assert!((c - (32.12 - 32.0) * 5.0 / 9.0).abs() < 1e-9);
        // unset mode: no conversion
        assert_eq!(
            process_reading(
                Some(50.0),
                Divider::NoDivider,
                ChannelMode::Unset,
                DisplayScale::Fahrenheit
            ),
            Some(50.0)
        );
        // same scale: no conversion
        assert_eq!(
            process_reading(
                Some(50.0),
                Divider::NoDivider,
                ChannelMode::Celsius,
                DisplayScale::Celsius
            ),
            Some(50.0)
        );
    }

    #[test]
    fn process_reading_sentinels() {
        assert_eq!(
            process_reading(
                None,
                Divider::NoDivider,
                ChannelMode::Celsius,
                DisplayScale::Celsius
            ),
            None
        );
        // raw -1 is "no reading"
        assert_eq!(
            process_reading(
                Some(-1.0),
                Divider::NoDivider,
                ChannelMode::Celsius,
                DisplayScale::Celsius
            ),
            None
        );
        // -10 / 10 == -1 is also a "no reading"
        assert_eq!(
            process_reading(
                Some(-10.0),
                Divider::Tenth,
                ChannelMode::Celsius,
                DisplayScale::Celsius
            ),
            None
        );
        // negative temperatures other than -1 pass through
        assert_eq!(
            process_reading(
                Some(-5.0),
                Divider::NoDivider,
                ChannelMode::Celsius,
                DisplayScale::Celsius
            ),
            Some(-5.0)
        );
    }
}
