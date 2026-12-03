//! Wire format of the WebLCDs WebSocket messages.
//!
//! Mirrors `Canvas.updateWebLCDs` and `WebView.send_msg` in
//! `src/artisanlib/canvas.py` and `src/artisanlib/weblcds.py`: compact JSON
//! (`separators=(',', ':')`), keys in insertion order, non-ASCII escaped as
//! `\uXXXX` exactly like Python's `json.dumps` with its default `ensure_ascii`.

use std::fmt::Write as _;

use serde::Serialize;

/// The values pushed to the WebLCD clients in one update.
///
/// `None` fields are omitted from the message, so a partial update only
/// refreshes the readouts it carries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LcdValues {
    /// Bean temperature, already formatted for display (e.g. `"123.4"`).
    pub bt: Option<String>,
    /// Environmental temperature, already formatted for display.
    pub et: Option<String>,
    /// Elapsed roast time, already formatted (e.g. `"05:12"`).
    pub time: Option<String>,
    /// Alarm popup to show on the clients.
    pub alert: Option<Alert>,
}

/// An alarm popup. Empty titles and zero timeouts are omitted, as the Python
/// code does with its truthiness checks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Alert {
    pub text: String,
    pub title: Option<String>,
    /// Seconds. Python sends whatever int it has, so negative values pass through; zero is omitted.
    pub timeout: Option<i64>,
}

/// One WebLCD update, as `Canvas.updateWebLCDs` builds it.
///
/// `monitoring_only` is `flagon and not flagstart`. While only monitoring, a
/// reading (BT or ET) is sent without the timer, because PID RS may set the
/// timer then. A push with no reading (the timer alone, or an alert) keeps it.
#[must_use]
pub fn update_web_lcds(
    bt: Option<String>,
    et: Option<String>,
    time: Option<String>,
    monitoring_only: bool,
    alert: Option<Alert>,
) -> LcdValues {
    let reading = bt.is_some() || et.is_some();
    let time = if reading && monitoring_only { None } else { time };
    LcdValues { bt, et, time, alert }
}

#[derive(Serialize)]
struct Wire<'a> {
    data: WireData<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alert: Option<WireAlert<'a>>,
}

#[derive(Serialize)]
struct WireData<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    bt: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    et: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    time: Option<&'a str>,
}

#[derive(Serialize)]
struct WireAlert<'a> {
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout: Option<i64>,
}

impl LcdValues {
    /// Serialises the update to the exact text the Python server would send.
    #[must_use]
    pub fn to_json(&self) -> String {
        let alert = self.alert.as_ref().map(|a| WireAlert {
            text: &a.text,
            title: a.title.as_deref().filter(|t| !t.is_empty()),
            timeout: a.timeout.filter(|t| *t != 0),
        });
        let wire = Wire {
            data: WireData {
                bt: self.bt.as_deref(),
                et: self.et.as_deref(),
                time: self.time.as_deref(),
            },
            alert,
        };
        // Plain structs of strings and integers cannot fail to serialise.
        let json = serde_json::to_string(&wire).unwrap_or_else(|_| String::from("{\"data\":{}}"));
        ascii_escape(&json)
    }
}

/// Escapes every character outside printable ASCII as `\uXXXX` (UTF-16 code
/// units), matching Python's `json.dumps(ensure_ascii=True)`. Control
/// characters are already escaped by `serde_json`.
fn ascii_escape(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if (c as u32) < 0x7f {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units).iter() {
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected strings were produced by weblcds.py / canvas.py's
    // updateWebLCDs serialisation under python3 (json.dumps, compact).

    #[test]
    fn full_update_matches_python() {
        let v = LcdValues {
            bt: Some("123.4".into()),
            et: Some("150.2".into()),
            time: Some("05:12".into()),
            alert: None,
        };
        assert_eq!(v.to_json(), r#"{"data":{"bt":"123.4","et":"150.2","time":"05:12"}}"#);
    }

    #[test]
    fn partial_update_omits_missing_fields() {
        let v = LcdValues { et: Some("-.-".into()), ..Default::default() };
        assert_eq!(v.to_json(), r#"{"data":{"et":"-.-"}}"#);
    }

    #[test]
    fn empty_update_has_empty_data_object() {
        assert_eq!(LcdValues::default().to_json(), r#"{"data":{}}"#);
    }

    #[test]
    fn padded_values_are_sent_verbatim() {
        let v = LcdValues { bt: Some("  9".into()), time: Some("00:00".into()), ..Default::default() };
        assert_eq!(v.to_json(), r#"{"data":{"bt":"  9","time":"00:00"}}"#);
    }

    #[test]
    fn alert_with_title_and_timeout_matches_python() {
        let v = LcdValues {
            alert: Some(Alert {
                text: "Ambient 23°C – “ready”\t\\ \"q\"".into(),
                title: Some("Alarm".into()),
                timeout: Some(10),
            }),
            ..Default::default()
        };
        assert_eq!(
            v.to_json(),
            r#"{"data":{},"alert":{"text":"Ambient 23\u00b0C \u2013 \u201cready\u201d\t\\ \"q\"","title":"Alarm","timeout":10}}"#
        );
    }

    #[test]
    fn alert_drops_empty_title_and_zero_timeout() {
        let v = LcdValues {
            alert: Some(Alert { text: "Roast done".into(), title: Some(String::new()), timeout: Some(0) }),
            ..Default::default()
        };
        assert_eq!(v.to_json(), r#"{"data":{},"alert":{"text":"Roast done"}}"#);
    }

    #[test]
    fn update_drops_the_timer_only_for_readings_while_monitoring() {
        let t = || Some("05:12".to_owned());
        let reading = update_web_lcds(Some("1.0".into()), None, t(), true, None);
        assert_eq!(reading.time, None);
        let recording = update_web_lcds(Some("1.0".into()), None, t(), false, None);
        assert_eq!(recording.time.as_deref(), Some("05:12"));
        let timer_only = update_web_lcds(None, None, t(), true, None);
        assert_eq!(timer_only.time.as_deref(), Some("05:12"));
    }

    #[test]
    fn negative_timeout_is_sent_as_python_does() {
        let v = LcdValues {
            alert: Some(Alert { text: "x".into(), title: None, timeout: Some(-5) }),
            ..Default::default()
        };
        assert_eq!(v.to_json(), r#"{"data":{},"alert":{"text":"x","timeout":-5}}"#);
    }

    #[test]
    fn astral_characters_use_surrogate_pairs() {
        let v = LcdValues {
            alert: Some(Alert { text: "🔥".into(), title: None, timeout: None }),
            ..Default::default()
        };
        assert_eq!(v.to_json(), r#"{"data":{},"alert":{"text":"\ud83d\udd25"}}"#);
    }
}
