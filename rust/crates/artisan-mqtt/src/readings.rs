//! Maps an incoming MQTT message onto the channel readings, as
//! `mqttport.update_data` does.

use serde_json::Value;

use crate::jmespath::{compile, Expression};
use crate::pyjson::py_float;
use crate::settings::{MqttSettings, TempMode, CHANNELS};
use crate::topic::topic_matches_sub;

/// Converts Celsius to Fahrenheit (`util.fromCtoFstrict`). -1 is kept as the "no value" marker.
pub fn from_c_to_f_strict(c: f64) -> f64 {
    if c == -1.0 {
        return c;
    }
    (c * 9.0 / 5.0) + 32.0
}

/// Converts Fahrenheit to Celsius (`util.fromFtoCstrict`). -1 is kept as the "no value" marker.
pub fn from_f_to_c_strict(f: f64) -> f64 {
    if f == -1.0 {
        return f;
    }
    (f - 32.0) * (5.0 / 9.0)
}

/// Python's `float(value)` applied to a decoded JSON value.
/// Returns `None` where Python would raise (lists, objects, null, bad strings).
pub fn to_float(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => py_float(s),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

#[derive(Debug)]
struct Binding {
    topic: String,
    expression: Option<Expression>,
    mode: TempMode,
}

/// Compiled per-channel bindings. Built when the port starts.
#[derive(Debug)]
pub struct ChannelMapper {
    main_topic: String,
    bindings: Vec<Binding>,
}

impl ChannelMapper {
    /// Compiles the channel selectors. A selector that fails to compile is
    /// stored as `None`, matching `compile_node_expressions`.
    pub fn new(settings: &MqttSettings) -> Self {
        let bindings = settings
            .channels
            .iter()
            .map(|c| Binding {
                topic: c.topic.clone(),
                expression: if c.node.is_empty() { None } else { compile(&c.node).ok() },
                mode: c.mode,
            })
            .collect();
        ChannelMapper { main_topic: settings.topic.clone(), bindings }
    }

    /// Applies one decoded message. `readings` must have `CHANNELS` entries;
    /// channels with no result keep their previous value (as in Python).
    /// `app_mode` is the application's current temperature scale (`qmc.mode`).
    pub fn apply(&self, readings: &mut [Option<f64>], payload: &Value, topic: &str, app_mode: TempMode) {
        for (i, binding) in self.bindings.iter().enumerate().take(CHANNELS) {
            let value: Option<f64> = match &binding.expression {
                Some(expr) => {
                    let matches = topic_matches_sub(&binding.topic, topic)
                        || (topic_matches_sub(&self.main_topic, topic) && binding.topic.is_empty());
                    if matches {
                        expr.search(payload).as_ref().and_then(to_float)
                    } else {
                        None
                    }
                }
                None => {
                    if topic_matches_sub(&binding.topic, topic) {
                        to_float(payload)
                    } else {
                        None
                    }
                }
            };
            if let Some(val) = value {
                let converted = match (binding.mode, app_mode) {
                    (TempMode::C, TempMode::F) => from_c_to_f_strict(val),
                    (TempMode::F, TempMode::C) => from_f_to_c_strict(val),
                    _ => val,
                };
                readings[i] = Some(converted);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ChannelSettings;
    use serde_json::json;

    fn settings_with(channels: &[(&str, &str, TempMode)]) -> MqttSettings {
        let mut s = MqttSettings { topic: "#".to_string(), ..MqttSettings::default() };
        for (i, (topic, node, mode)) in channels.iter().enumerate() {
            s.channels[i] = ChannelSettings { topic: topic.to_string(), node: node.to_string(), mode: *mode };
        }
        s
    }

    fn run(s: &MqttSettings, payload: Value, topic: &str, app: TempMode) -> Vec<Option<f64>> {
        let mapper = ChannelMapper::new(s);
        let mut readings = vec![None; CHANNELS];
        mapper.apply(&mut readings, &payload, topic, app);
        readings
    }

    #[test]
    fn selector_on_main_topic_fills_channel() {
        let s = settings_with(&[("", "bt", TempMode::C)]);
        let r = run(&s, json!({"bt": 180.5}), "roaster/data", TempMode::C);
        assert_eq!(r[0], Some(180.5));
        assert_eq!(r[1], None);
    }

    #[test]
    fn selector_on_channel_topic_only_for_matching_topic() {
        let s = settings_with(&[("roaster/bt", "temp", TempMode::C)]);
        assert_eq!(run(&s, json!({"temp": 1.0}), "roaster/bt", TempMode::C)[0], Some(1.0));
        assert_eq!(run(&s, json!({"temp": 1.0}), "roaster/other", TempMode::C)[0], None);
    }

    #[test]
    fn channel_topic_with_wildcard() {
        let s = settings_with(&[("roaster/+", "v", TempMode::C)]);
        assert_eq!(run(&s, json!({"v": 2}), "roaster/et", TempMode::C)[0], Some(2.0));
    }

    #[test]
    fn main_topic_does_not_feed_channel_with_its_own_topic() {
        // A channel with its own topic ignores messages that only match the main topic.
        let s = settings_with(&[("roaster/bt", "v", TempMode::C)]);
        assert_eq!(run(&s, json!({"v": 2}), "roaster/data", TempMode::C)[0], None);
    }

    #[test]
    fn bare_number_payload_without_selector() {
        let s = settings_with(&[("sensors/bt", "", TempMode::C)]);
        assert_eq!(run(&s, json!(42), "sensors/bt", TempMode::C)[0], Some(42.0));
        assert_eq!(run(&s, json!("23.5"), "sensors/bt", TempMode::C)[0], Some(23.5));
        assert_eq!(run(&s, json!(true), "sensors/bt", TempMode::C)[0], Some(1.0));
    }

    #[test]
    fn bare_payload_that_is_not_a_number_is_ignored() {
        let s = settings_with(&[("sensors/bt", "", TempMode::C)]);
        assert_eq!(run(&s, json!({"a": 1}), "sensors/bt", TempMode::C)[0], None);
        assert_eq!(run(&s, json!("hot"), "sensors/bt", TempMode::C)[0], None);
    }

    #[test]
    fn empty_channel_topic_and_no_selector_is_never_read() {
        let s = settings_with(&[("", "", TempMode::C)]);
        assert_eq!(run(&s, json!(5), "any/topic", TempMode::C)[0], None);
    }

    #[test]
    fn missing_or_null_selector_result_is_ignored() {
        let s = settings_with(&[("", "bt", TempMode::C)]);
        assert_eq!(run(&s, json!({"x": 1}), "t", TempMode::C)[0], None);
        assert_eq!(run(&s, json!({"bt": null}), "t", TempMode::C)[0], None);
    }

    #[test]
    fn non_numeric_selector_result_is_ignored() {
        let s = settings_with(&[("", "bt", TempMode::C)]);
        assert_eq!(run(&s, json!({"bt": [1, 2]}), "t", TempMode::C)[0], None);
        assert_eq!(run(&s, json!({"bt": "warm"}), "t", TempMode::C)[0], None);
    }

    #[test]
    fn selector_with_index_and_string_number() {
        let s = settings_with(&[("", "temps[-1]", TempMode::C)]);
        assert_eq!(run(&s, json!({"temps": [1, "2.5"]}), "t", TempMode::C)[0], Some(2.5));
    }

    #[test]
    fn invalid_selector_behaves_as_no_selector() {
        // Python: compile fails -> expression None -> bare-number branch on the channel topic.
        let s = settings_with(&[("sensors/bt", "a | b", TempMode::C)]);
        assert_eq!(run(&s, json!(7), "sensors/bt", TempMode::C)[0], Some(7.0));
        assert_eq!(run(&s, json!({"a": 7}), "sensors/bt", TempMode::C)[0], None);
    }

    #[test]
    fn converts_celsius_channel_to_fahrenheit_app() {
        let s = settings_with(&[("", "bt", TempMode::C)]);
        let r = run(&s, json!({"bt": 100.0}), "t", TempMode::F);
        assert_eq!(r[0], Some(212.0));
    }

    #[test]
    fn converts_fahrenheit_channel_to_celsius_app() {
        let s = settings_with(&[("", "bt", TempMode::F)]);
        let r = run(&s, json!({"bt": 212.0}), "t", TempMode::C);
        assert_eq!(r[0], Some(100.0));
    }

    #[test]
    fn no_conversion_when_scales_match_or_unset() {
        let s = settings_with(&[("", "bt", TempMode::C)]);
        assert_eq!(run(&s, json!({"bt": 100.0}), "t", TempMode::C)[0], Some(100.0));
        let s2 = settings_with(&[("", "bt", TempMode::Unset)]);
        assert_eq!(run(&s2, json!({"bt": 100.0}), "t", TempMode::F)[0], Some(100.0));
    }

    #[test]
    fn sentinel_minus_one_is_not_converted() {
        let s = settings_with(&[("", "bt", TempMode::C)]);
        assert_eq!(run(&s, json!({"bt": -1.0}), "t", TempMode::F)[0], Some(-1.0));
        assert_eq!(from_f_to_c_strict(-1.0), -1.0);
    }

    #[test]
    fn conversion_formulas_match_util() {
        assert_eq!(from_c_to_f_strict(0.0), 32.0);
        assert_eq!(from_c_to_f_strict(-40.0), -40.0);
        assert!((from_f_to_c_strict(98.6) - 37.0).abs() < 1e-9);
    }

    #[test]
    fn unmatched_channels_keep_previous_values() {
        let s = settings_with(&[("", "bt", TempMode::C), ("", "et", TempMode::C)]);
        let mapper = ChannelMapper::new(&s);
        let mut readings = vec![None; CHANNELS];
        mapper.apply(&mut readings, &json!({"bt": 1.0, "et": 2.0}), "t", TempMode::C);
        mapper.apply(&mut readings, &json!({"bt": 3.0}), "t", TempMode::C);
        assert_eq!(readings[0], Some(3.0));
        assert_eq!(readings[1], Some(2.0));
    }

    #[test]
    fn channels_beyond_twelve_do_not_exist() {
        let s = MqttSettings::default();
        assert_eq!(s.channels.len(), CHANNELS);
    }
}
