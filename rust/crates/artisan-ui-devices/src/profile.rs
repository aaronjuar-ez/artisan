//! The extra-device keys of an `.alog` profile, as Python reads them in `setProfile` and writes them
//! in `getProfile` (`src/artisanlib/main.py`).
//!
//! The profile holds the same lists as the settings group, under the same names, with two
//! differences that this module follows. Labels, formulas and colours are stored as
//! `unicode_escape` text (`encodeLocalStrict`), so `é` is written as `\xe9`. And a profile can carry
//! device ids that the settings reader would have changed to `+Virtual`; they are kept as they are.

use artisan_profile::Profile;
use artisan_pyliteral::Value;
use artisan_settings::{ExtraDeviceLists, ExtraDevices, DEFAULT_COLOR, VIRTUAL_ID};

/// Reads the extra devices of a profile. Missing keys give the defaults, as `setProfile` does.
pub fn from_profile(profile: &Profile) -> ExtraDevices {
    let lists = ExtraDeviceLists {
        devices: ints(profile, "extradevices"),
        names1: texts(profile, "extraname1", ""),
        names2: texts(profile, "extraname2", ""),
        exprs1: texts(profile, "extramathexpression1", ""),
        exprs2: texts(profile, "extramathexpression2", ""),
        colors1: texts(profile, "extradevicecolor1", DEFAULT_COLOR),
        colors2: texts(profile, "extradevicecolor2", DEFAULT_COLOR),
        lcd1: bools(profile, "extraLCDvisibility1"),
        lcd2: bools(profile, "extraLCDvisibility2"),
        curve1: bools(profile, "extraCurveVisibility1"),
        curve2: bools(profile, "extraCurveVisibility2"),
        delta1: bools(profile, "extraDelta1"),
        delta2: bools(profile, "extraDelta2"),
        fill1: ints(profile, "extraFill1"),
        fill2: ints(profile, "extraFill2"),
    };
    ExtraDevices::from_lists(&lists)
}

/// Writes the extra-device keys into `profile`, as `getProfile` does. The lists are `nLCDS` long for
/// the flags and one entry per device for the rest.
pub fn write_profile(devices: &ExtraDevices, profile: &mut Profile) {
    let lists = devices.to_lists();
    profile.set("extradevices", Value::List(lists.devices.iter().map(|&d| Value::Int(d)).collect()));
    profile.set("extraname1", strings(&lists.names1));
    profile.set("extraname2", strings(&lists.names2));
    profile.set("extramathexpression1", strings(&lists.exprs1));
    profile.set("extramathexpression2", strings(&lists.exprs2));
    profile.set("extradevicecolor1", strings(&lists.colors1));
    profile.set("extradevicecolor2", strings(&lists.colors2));
    profile.set("extraLCDvisibility1", bool_list(&lists.lcd1));
    profile.set("extraLCDvisibility2", bool_list(&lists.lcd2));
    profile.set("extraCurveVisibility1", bool_list(&lists.curve1));
    profile.set("extraCurveVisibility2", bool_list(&lists.curve2));
    profile.set("extraDelta1", bool_list(&lists.delta1));
    profile.set("extraDelta2", bool_list(&lists.delta2));
    profile.set("extraFill1", int_list(&lists.fill1));
    profile.set("extraFill2", int_list(&lists.fill2));
}

fn ints(profile: &Profile, key: &str) -> Vec<i64> {
    seq(profile, key).iter().map(|v| v.as_i64().unwrap_or(VIRTUAL_ID)).collect()
}

fn bools(profile: &Profile, key: &str) -> Vec<bool> {
    seq(profile, key).iter().map(|v| v.as_bool().unwrap_or(false)).collect()
}

/// Decoded text entries. A malformed entry becomes `default`, as `decodeLocalStrict` does.
fn texts(profile: &Profile, key: &str, default: &str) -> Vec<String> {
    seq(profile, key)
        .iter()
        .map(|v| v.as_str().and_then(decode_name).unwrap_or_else(|| default.to_owned()))
        .collect()
}

fn seq<'a>(profile: &'a Profile, key: &str) -> &'a [Value] {
    profile.get(key).and_then(Value::as_seq).unwrap_or(&[])
}

fn strings(values: &[String]) -> Value {
    Value::List(values.iter().map(|s| Value::Str(encode_name(s))).collect())
}

fn bool_list(values: &[bool]) -> Value {
    Value::List(values.iter().map(|&b| Value::Bool(b)).collect())
}

fn int_list(values: &[i64]) -> Value {
    Value::List(values.iter().map(|&i| Value::Int(i)).collect())
}

/// Python `encodeLocalStrict`: `codecs.unicode_escape_encode`. A backslash is doubled, tab, newline
/// and carriage return become `\t`, `\n` and `\r`, other controls and everything above ASCII become
/// `\xhh`, `\uhhhh` or `\Uhhhhhhhh`.
pub fn encode_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let code = u32::from(c);
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ if code < 0x20 || code == 0x7f => out.push_str(&format!("\\x{code:02x}")),
            _ if code < 0x7f => out.push(c),
            _ if code <= 0xff => out.push_str(&format!("\\x{code:02x}")),
            _ if code <= 0xffff => out.push_str(&format!("\\u{code:04x}")),
            _ => out.push_str(&format!("\\U{code:08x}")),
        }
    }
    out
}

/// Python `decodeLocalStrict`: `codecs.unicode_escape_decode`. Returns `None` where Python raises
/// (a trailing backslash, a short `\x`, `\u` or `\U`, or a code point past U+10FFFF), and the
/// caller uses its default. `\N{...}` names are not supported and give `None`. An unknown escape
/// such as `\q` keeps both characters, as Python does.
pub fn decode_name(raw: &str) -> Option<String> {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = *chars.get(i)?;
        i += 1;
        let simple = match e {
            '\\' => Some('\\'),
            '\'' => Some('\''),
            '"' => Some('"'),
            'a' => Some('\u{07}'),
            'b' => Some('\u{08}'),
            'f' => Some('\u{0c}'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            'v' => Some('\u{0b}'),
            _ => None,
        };
        if let Some(ch) = simple {
            out.push(ch);
            continue;
        }
        match e {
            '\n' => {}
            '0'..='7' => {
                let mut value = e.to_digit(8)?;
                for _ in 0..2 {
                    match chars.get(i).and_then(|d| d.to_digit(8)) {
                        Some(d) => {
                            value = value * 8 + d;
                            i += 1;
                        }
                        None => break,
                    }
                }
                out.push(char::from_u32(value)?);
            }
            'x' | 'u' | 'U' => {
                let width = match e {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let digits = chars.get(i..i + width)?;
                if !digits.iter().all(char::is_ascii_hexdigit) {
                    return None;
                }
                let text: String = digits.iter().collect();
                let value = u32::from_str_radix(&text, 16).ok()?;
                out.push(char::from_u32(value)?);
                i += width;
            }
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_settings::{ExtraDeviceLists, N_LCDS};

    fn profile1() -> Profile {
        Profile::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog")).unwrap()
    }

    #[test]
    fn names_escape_like_unicode_escape() {
        assert_eq!(encode_name("plain Name"), "plain Name");
        assert_eq!(encode_name("a\\b"), "a\\\\b");
        assert_eq!(encode_name("tab\there\n"), "tab\\there\\n");
        assert_eq!(encode_name("\u{1}"), "\\x01");
        assert_eq!(encode_name("é"), "\\xe9");
        assert_eq!(encode_name("°C"), "\\xb0C");
        assert_eq!(encode_name("€"), "\\u20ac");
        assert_eq!(encode_name("𝄞"), "\\U0001d11e");
    }

    #[test]
    fn names_decode_like_unicode_escape() {
        assert_eq!(decode_name("\\xe9t\\xe9").as_deref(), Some("été"));
        assert_eq!(decode_name("\\u20ac\\U0001d11e").as_deref(), Some("€𝄞"));
        assert_eq!(decode_name("a\\\\b\\tc").as_deref(), Some("a\\b\tc"));
        assert_eq!(decode_name("\\101\\0").as_deref(), Some("A\0"));
        assert_eq!(decode_name("\\q").as_deref(), Some("\\q"));
        assert_eq!(decode_name("trailing\\"), None);
        assert_eq!(decode_name("\\xz1"), None);
        assert_eq!(decode_name("\\x4"), None);
        assert_eq!(decode_name("\\U00110000"), None);
    }

    #[test]
    fn any_name_round_trips_through_the_escape() {
        for s in ["", "BT2", "t{FCS}", "a\\b", "°C ✓", "line\nbreak\ttab", "\u{7f}"] {
            assert_eq!(decode_name(&encode_name(s)).as_deref(), Some(s), "{s:?}");
        }
    }

    #[test]
    fn profile1_reads_its_six_devices() {
        let d = from_profile(&profile1());
        let ids: Vec<i64> = d.devices.iter().map(|r| r.device).collect();
        assert_eq!(ids, [58, 25, 29, 114, 59, 22]);
        assert_eq!(d.devices[0].name1, "DRUM");
        assert_eq!(d.devices[0].name2, "COOL");
        assert_eq!(d.devices[1].expr1, "Y12 - Y2");
        assert_eq!(d.devices[1].expr2, "0.5365*Y5 - 3.101");
        assert_eq!(d.devices[4].color1, "#ff5d00");
        assert_eq!(d.devices[5].color1, "black");
        assert!(d.devices[1].delta2);
        assert!(d.devices[0].lcd1 && d.devices[0].lcd2 && d.devices[0].curve1);
        assert!(d.devices[5].lcd1 && d.devices[5].lcd2 && d.devices[5].curve2 && !d.devices[5].curve1);
        assert_eq!(d.len(), 6);
    }

    #[test]
    fn profile1_keys_are_written_back_unchanged() {
        let original = profile1();
        let mut written = original.clone();
        write_profile(&from_profile(&original), &mut written);
        for key in [
            "extradevices", "extraname1", "extraname2", "extramathexpression1", "extramathexpression2",
            "extradevicecolor1", "extradevicecolor2", "extraLCDvisibility1", "extraLCDvisibility2",
            "extraCurveVisibility1", "extraCurveVisibility2", "extraDelta1", "extraDelta2", "extraFill1",
            "extraFill2",
        ] {
            assert_eq!(original.get(key), written.get(key), "{key}");
        }
    }

    #[test]
    fn a_profile_without_the_keys_has_no_devices() {
        let mut p = profile1();
        for key in ["extradevices", "extraname1", "extraLCDvisibility1"] {
            p.remove(key);
        }
        let d = from_profile(&p);
        assert!(d.is_empty());
        assert_eq!(d.to_lists().lcd1.len(), N_LCDS);
    }

    #[test]
    fn written_names_are_escaped_and_read_back() {
        let mut d = ExtraDevices::default();
        d.add();
        d.devices[0].name1 = "°C ✓".into();
        d.devices[0].expr1 = "x*2".into();
        let mut p = profile1();
        write_profile(&d, &mut p);
        assert_eq!(p.get("extraname1").unwrap(), &Value::List(vec![Value::Str("\\xb0C \\u2713".into())]));
        assert_eq!(from_profile(&p).devices[0].name1, "°C ✓");
        // The list form matches the lists, so no other row was touched.
        let lists: ExtraDeviceLists = d.to_lists();
        assert_eq!(lists.devices, [VIRTUAL_ID]);
    }
}
