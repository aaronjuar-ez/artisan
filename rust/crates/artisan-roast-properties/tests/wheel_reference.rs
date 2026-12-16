//! Round-trips every sample `.wg` file in `src/Wheels` and compares the written text with the
//! Python `repr()` recorded by tests/reference/gen_wheel_cases.py.

use artisan_roast_properties::{Wheel, WHEEL_KEYS_PUB};

include!("generated/wheel_cases.rs");

#[test]
fn sample_wheels_round_trip_and_match_python() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/Wheels/");
    assert!(!WHEEL_REPRS.is_empty());
    for (rel, expected) in WHEEL_REPRS {
        let src = std::fs::read_to_string(format!("{root}{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let w = Wheel::parse(&src).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(w.to_repr(), *expected, "{rel}: repr differs from Python");
        // writing and reading again gives the same graph
        let again = Wheel::parse(&w.to_repr()).unwrap();
        assert_eq!(again, w, "{rel}: round trip changed the graph");
    }
    assert_eq!(WHEEL_KEYS_PUB.len(), 14);
}
