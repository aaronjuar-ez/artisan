//! Replays the Python reference fixtures (`tests/fixtures/reference.json`) through the Rust code.
//!
//! The fixture is produced by `tests/fixtures/gen_reference.py`, which runs the
//! real `main.py`/`canvas.py` methods with Qt stubbed, using numpy. Every
//! comparison here is exact.

use artisan_events::cluster::cluster_events;
use artisan_events::cluster::cluster_events_type;
use artisan_events::escape::{decode_local, encode_local};
use artisan_events::quantifier::{
    quantifier_grid, quantize, QuantifierConfig, QuantifierSetup, QuantifierState,
    QuantifierThresholds,
};
use artisan_events::slider::{EventSlider, SliderError, SliderRange};
use artisan_events::{EventList, SpecialEvent};
use artisan_units::float2float;
use serde_json::Value as J;

const REFERENCE: &str = include_str!("fixtures/reference.json");

fn reference() -> J {
    serde_json::from_str(REFERENCE).expect("reference.json parses")
}

fn int(v: &J) -> i64 {
    v.as_i64()
        .unwrap_or_else(|| panic!("expected integer, got {v}"))
}

fn num(v: &J) -> f64 {
    v.as_f64()
        .unwrap_or_else(|| panic!("expected number, got {v}"))
}

fn opt_num(v: &J) -> Option<f64> {
    if v.is_null() {
        None
    } else {
        Some(num(v))
    }
}

fn arr(v: &J) -> &Vec<J> {
    v.as_array()
        .unwrap_or_else(|| panic!("expected array, got {v}"))
}

#[test]
fn linspace_grid_matches_numpy() {
    let r = reference();
    let cases = arr(&r["linspace"]);
    assert!(!cases.is_empty());
    for case in cases {
        let range = SliderRange {
            min: int(&case["slider_min"]),
            max: int(&case["slider_max"]),
            coarse: int(&case["coarse"]),
        };
        let cfg = QuantifierConfig {
            min: int(&case["q_min"]),
            max: int(&case["q_max"]),
            coarse: int(&case["coarse"]),
            ..QuantifierConfig::default()
        };
        let got = quantifier_grid(&range, &cfg);
        match &case["linspace"] {
            J::Array(expected) => {
                let expected: Vec<f64> = expected.iter().map(num).collect();
                assert_eq!(got.unwrap(), expected, "case {case}");
            }
            other => assert!(
                other.is_object() && got.is_err(),
                "case {case}: python error {other}, rust {got:?}"
            ),
        }
    }
}

#[test]
fn digitize_matches_python() {
    let r = reference();
    let mut checked = 0;
    for case in arr(&r["digitize"]) {
        let range = SliderRange {
            min: int(&case["slider_min"]),
            max: int(&case["slider_max"]),
            coarse: int(&case["coarse"]),
        };
        let coarse = int(&case["coarse"]);
        let cfg = QuantifierConfig {
            min: int(&case["q_min"]),
            max: int(&case["q_max"]),
            coarse,
            ..QuantifierConfig::default()
        };
        let grid = quantifier_grid(&range, &cfg).expect("grid");
        for pair in arr(&case["pairs"]) {
            let p = num(&pair[0]);
            let expected = num(&pair[1]);
            assert_eq!(
                quantize(p, &grid, &range, coarse),
                expected,
                "p={p} case={case}"
            );
            checked += 1;
        }
    }
    assert!(checked > 1000, "checked {checked} probes");
}

/// One sample of both channels, in the order `process_active_quantifiers` visits them.
fn run_quantifier_case(case: &J) -> (Vec<(usize, usize, f64)>, EventList, [QuantifierState; 2]) {
    let channels = arr(&case["channels"]);
    let temp1: Vec<f64> = arr(&case["temp1"]).iter().map(num).collect();
    let temp2: Vec<f64> = arr(&case["temp2"]).iter().map(num).collect();
    let mut setups = Vec::new();
    let mut states = [QuantifierState::default(), QuantifierState::default()];
    for (ch, c) in channels.iter().enumerate() {
        let config = QuantifierConfig {
            active: true,
            source: int(&c["source"]),
            sv_mode: int(&c["sv"]) != 0,
            min: int(&c["qmin"]),
            max: int(&c["qmax"]),
            coarse: int(&c["coarse"]),
            action: false,
        };
        let range = SliderRange {
            min: int(&c["smin"]),
            max: int(&c["smax"]),
            coarse: 0,
        };
        setups.push(
            QuantifierSetup::new(config, range, QuantifierThresholds::default()).expect("setup"),
        );
        states[ch].block_ticks = int(&c["block"]);
    }

    let mut events = EventList::new();
    let mut emitted = Vec::new();
    for k in 0..temp1.len() {
        for ch in 0..2 {
            let curve = match setups[ch].config.source {
                0 => Some(temp1[k]),
                1 => Some(temp2[k]),
                _ => None,
            };
            let q = states[ch]
                .sample(ch, &setups[ch], curve, &events)
                .expect("sample");
            if let Some(q) = q {
                emitted.push((k, q.event_type, q.value));
                // establishQuantifiedEventSlot records the event with the recorded value
                events.add_event(
                    k as i64,
                    q.event_type as i64,
                    "Q",
                    artisan_events::quantifier::recorded_event_value(q.value),
                );
            }
        }
    }
    (emitted, events, states)
}

#[test]
fn quantifier_sequences_match_python() {
    let r = reference();
    let runs = arr(&r["quantifier_runs"]);
    assert_eq!(runs.len(), 5);
    for case in runs {
        let name = case["name"].as_str().unwrap();
        let (emitted, events, states) = run_quantifier_case(case);

        let expected: Vec<(usize, usize, f64)> = arr(&case["emitted"])
            .iter()
            .map(|e| (int(&e[0]) as usize, int(&e[1]) as usize, num(&e[2])))
            .collect();
        assert_eq!(emitted, expected, "emitted events of {name}");

        let expected_final: Vec<(i64, i64, f64)> = arr(&case["final_events"])
            .iter()
            .map(|e| (int(&e[0]), int(&e[1]), num(&e[2])))
            .collect();
        let got_final: Vec<(i64, i64, f64)> = events
            .iter()
            .map(|e| (e.index_into_timex, e.etype, e.value))
            .collect();
        assert_eq!(got_final, expected_final, "final events of {name}");

        for ch in 0..2 {
            assert_eq!(
                states[ch].last_digitized_value,
                opt_num(&case["last_digitized_value"][ch]),
                "{name} ch{ch} last digitized"
            );
            assert_eq!(
                states[ch].last_digitized_temp,
                opt_num(&case["last_digitized_temp"][ch]),
                "{name} ch{ch} last temp"
            );
            let action = case["last_action_value"][ch].as_i64();
            assert_eq!(
                states[ch].last_action_value, action,
                "{name} ch{ch} last action value"
            );
        }
    }
}

#[test]
fn clustering_matches_python() {
    let r = reference();
    let cases = arr(&r["cluster"]);
    assert!(cases.len() >= 16);
    for case in cases {
        let events: Vec<SpecialEvent> = arr(&case["events"])
            .iter()
            .map(|e| SpecialEvent::new(int(&e[0]), int(&e[1]), num(&e[2]), e[3].as_str().unwrap()))
            .collect();
        let delay = int(&case["delay"]);
        let tp = int(&case["tp"]);

        let mut single = EventList::from_events(events.clone());
        cluster_events_type(&mut single, tp, delay);
        assert_eq!(
            dump(&single),
            dump_json(&case["after_type"]),
            "single type, case {case}"
        );

        let mut all = EventList::from_events(events);
        cluster_events(&mut all, delay, &[0, 1, 2, 3]);
        assert_eq!(
            dump(&all),
            dump_json(&case["after_all"]),
            "all types, case {case}"
        );
    }
}

fn dump(ev: &EventList) -> Vec<(i64, i64, f64, String)> {
    ev.iter()
        .map(|e| (e.index_into_timex, e.etype, e.value, e.description.clone()))
        .collect()
}

fn dump_json(v: &J) -> Vec<(i64, i64, f64, String)> {
    arr(v)
        .iter()
        .map(|e| {
            (
                int(&e[0]),
                int(&e[1]),
                num(&e[2]),
                e[3].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn calc_event_value_matches_python() {
    let r = reference();
    for case in arr(&r["calc_event_value"]) {
        let slider = EventSlider {
            factor: num(&case["factor"]),
            offset: num(&case["offset"]),
            bernoulli: int(&case["bernoulli"]) != 0,
            range: SliderRange {
                min: int(&case["min"]),
                max: int(&case["max"]),
                coarse: 0,
            },
            ..EventSlider::default()
        };
        let got = slider.event_value(num(&case["value"]));
        match &case["result"] {
            J::Object(_) => assert_eq!(got, Err(SliderError::ZeroRange), "case {case}"),
            expected => assert_eq!(got, Ok(num(expected)), "case {case}"),
        }
    }
}

#[test]
fn escapes_match_python() {
    let r = reference();
    for pair in arr(&r["escape_encode"]) {
        let text = pair[0].as_str().unwrap();
        assert_eq!(
            encode_local(text),
            pair[1].as_str().unwrap(),
            "encode {text:?}"
        );
    }
    for pair in arr(&r["escape_decode"]) {
        let text = pair[0].as_str().unwrap();
        assert_eq!(
            decode_local(text).unwrap(),
            pair[1].as_str().unwrap(),
            "decode {text:?}"
        );
    }
}

#[test]
fn float2float_matches_python() {
    let r = reference();
    for row in arr(&r["float2float"]) {
        let f = num(&row[0]);
        let n = int(&row[1]);
        assert_eq!(float2float(f, n), num(&row[2]), "float2float({f}, {n})");
    }
}
