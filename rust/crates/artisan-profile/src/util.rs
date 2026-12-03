//! Private helpers mirroring `artisanlib/util.py` and CPython numeric behaviour.
//! Nothing in this module is public API.

/// Python 3 `round(x)` on a float: rounds half to even.
pub(crate) fn round_even(x: f64) -> f64 {
    x.round_ties_even()
}

/// `util.float2float(f, n)`: `f` rounded to `n` decimal places; NaN gives 0.
pub(crate) fn float2float(f: f64, n: usize) -> f64 {
    if n == 0 {
        return if f.is_nan() { 0.0 } else { round_even(f) };
    }
    let r: f64 = format!("{f:.n$}").parse().unwrap_or(f);
    if r.is_nan() {
        0.0
    } else {
        r
    }
}

/// Python list indexing `v[i]`, negative indices included. `None` when out of range.
pub(crate) fn at(v: &[f64], i: i64) -> Option<f64> {
    let n = v.len() as i64;
    let idx = if i < 0 { i + n } else { i };
    if (0..n).contains(&idx) {
        Some(v[idx as usize])
    } else {
        None
    }
}

/// `is_proper_temp`: keeps `x` only if it is a finite, non-zero, non-(-1) temperature.
pub(crate) fn proper_temp(x: Option<f64>) -> Option<f64> {
    x.filter(|v| v.is_finite() && *v != 0.0 && *v != -1.0)
}

/// `convertTemp(t, mode, 'C')`: Fahrenheit to Celsius, -1 is a sentinel and passes through.
pub(crate) fn to_celsius(t: f64, mode: char) -> f64 {
    if mode == 'F' && t != -1.0 {
        (t - 32.0) * (5.0 / 9.0)
    } else {
        t
    }
}

fn py_int(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok()
}

/// `util.stringtoseconds`: accepts `mm:ss`, `-mm:ss`, `hhhmm` and `-hhhmm`.
/// `None` where the Python version raises.
pub(crate) fn stringtoseconds(s: &str) -> Option<i64> {
    let mut parts: Vec<&str> = s.split(':').collect();
    let mut hours = false;
    if parts.len() != 2 {
        parts = s.split('h').collect();
        if parts.len() != 2 {
            return None;
        }
        hours = true;
    }
    let negative = parts[0].chars().next()? == '-';
    let seconds = if negative {
        py_int(parts[0])? * 60 - py_int(parts[1])?
    } else {
        py_int(parts[1])? + py_int(parts[0])? * 60
    };
    Some(if hours { seconds * 60 } else { seconds })
}

/// `util.timearray2index(timearray, time, nearest=True)`.
/// Returns -1 when `time` is before the first entry (as the Python code does).
pub(crate) fn timearray2index(arr: &[f64], time: f64) -> i64 {
    let i = arr.partition_point(|x| *x <= time); // bisect_right
    if i == 0 {
        return -1;
    }
    let prev_is_nearer = i == arr.len() || (time - arr[i]).abs() > (time - arr[i - 1]).abs();
    if prev_is_nearer {
        (i - 1) as i64
    } else {
        i as i64
    }
}

/// `util.eventtime2string`: `mm:ss` of a time in seconds, empty for 0.
pub(crate) fn eventtime2string(time: f64) -> String {
    if time == 0.0 {
        return String::new();
    }
    let mo = time % 60.0;
    let di = ((time - mo) / 60.0).round() as i64;
    format!("{:02}:{:0>2}", di, format!("{:.0}", mo))
}

/// `divmod(math.floor(x + offset), 60)` formatted as `mm:ss` with at least two digits each.
pub(crate) fn minutes_seconds(x: f64, offset: f64) -> String {
    let v = (x + offset).floor() as i64;
    format!("{:02}:{:02}", v.div_euclid(60), v.rem_euclid(60))
}

/// `util.weight_units`: index of a weight unit name.
pub(crate) fn weight_unit_index(unit: &str) -> Option<usize> {
    ["g", "Kg", "lb", "oz"].iter().position(|u| *u == unit)
}

/// `util.volume_units`: index of a volume unit name.
pub(crate) fn volume_unit_index(unit: &str) -> Option<usize> {
    ["l", "gal", "qt", "pt", "cup", "ml"]
        .iter()
        .position(|u| *u == unit)
}

/// `util.convertWeight(v, i, 0)`: converts to grams.
pub(crate) fn weight_to_grams(v: f64, unit: usize) -> f64 {
    let lb_per_kg = 2.20462262185;
    let factor = match unit {
        0 => 1.0,
        1 => 1000.0,
        2 => 1.0 / (lb_per_kg / 1000.0),
        _ => 1000.0 / (lb_per_kg * 16.0),
    };
    v * factor
}

/// `util.convertVolume(v, i, 0)`: converts to litres.
pub(crate) fn volume_to_litres(v: f64, unit: usize) -> f64 {
    let factor = match unit {
        0 => 1.0,
        1 => 3.78541181,
        2 => 0.94635294,
        3 => 0.47317647,
        4 => 0.23658823,
        _ => 0.001,
    };
    v * factor
}

/// `main.py` `weight_loss`: loss from `green` to `roasted`, as a percentage.
pub(crate) fn weight_loss(green: f64, roasted: f64) -> f64 {
    if green == 0.0 || green < roasted {
        0.0
    } else {
        100.0 * ((green - roasted) / green)
    }
}

/// `main.py` `volume_increase`, as a percentage.
pub(crate) fn volume_increase(green: f64, roasted: f64) -> f64 {
    if green == 0.0 || green > roasted {
        0.0
    } else {
        100.0 * ((roasted - green) / green)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stringtoseconds_matches_python() {
        assert_eq!(stringtoseconds("13:54"), Some(834));
        assert_eq!(stringtoseconds("-00:05"), Some(-5));
        assert_eq!(stringtoseconds("1h02"), Some(3720));
        assert_eq!(stringtoseconds(""), None);
        assert_eq!(stringtoseconds("ab:cd"), None);
    }

    #[test]
    fn timearray2index_matches_python() {
        let t = [0.0, 1.0, 2.0];
        assert_eq!(timearray2index(&t, 1.4), 1);
        assert_eq!(timearray2index(&t, 1.6), 2);
        assert_eq!(timearray2index(&t, 9.0), 2);
        assert_eq!(timearray2index(&t, -1.0), -1);
    }

    #[test]
    fn rounding_is_half_even_like_python() {
        assert_eq!(float2float(0.25, 1), 0.2);
        assert_eq!(float2float(0.35, 1), 0.3);
        assert_eq!(float2float(14.05, 1), 14.1);
        assert_eq!(round_even(2.5), 2.0);
        assert_eq!(round_even(3.5), 4.0);
    }

    #[test]
    fn eventtime_string_matches_python_format() {
        assert_eq!(eventtime2string(0.0), "");
        assert_eq!(eventtime2string(834.0), "13:54");
        // Python: divmod(179.9999, 60) gives (2.0, 59.9999), formatted '%02.0f' as "60".
        assert_eq!(eventtime2string(179.9999), "02:60");
    }
}
