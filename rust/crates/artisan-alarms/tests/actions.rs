//! Parsing of alarm action codes and their arguments (`processAlarm` in canvas.py).

use artisan_alarms::{parse_action, AlarmAction, ButtonRef, EventMark};

#[test]
fn every_code_maps_to_its_processalarm_branch() {
    use AlarmAction as A;
    let cases: Vec<(i64, A)> = vec![
        (-1, A::None),
        (0, A::PopUp),
        (
            1,
            A::CallProgram {
                command: "say.sh".into(),
            },
        ),
        (
            3,
            A::Slider {
                slider: 0,
                value: 0,
            },
        ),
        (
            4,
            A::Slider {
                slider: 1,
                value: 0,
            },
        ),
        (
            5,
            A::Slider {
                slider: 2,
                value: 0,
            },
        ),
        (
            6,
            A::Slider {
                slider: 3,
                value: 0,
            },
        ),
        (7, A::Start),
        (8, A::Mark(EventMark::Dry)),
        (9, A::Mark(EventMark::FcStart)),
        (10, A::Mark(EventMark::FcEnd)),
        (11, A::Mark(EventMark::ScStart)),
        (12, A::Mark(EventMark::ScEnd)),
        (13, A::Mark(EventMark::Drop)),
        (14, A::Mark(EventMark::Cool)),
        (15, A::Off),
        (16, A::Mark(EventMark::Charge)),
        (17, A::RampSoakOn),
        (18, A::RampSoakOff),
        (19, A::PidOn),
        (20, A::PidOff),
        (21, A::Sv(Some(0.0))),
        (22, A::PlaybackOn),
        (23, A::PlaybackOff),
        (24, A::SetCanvasColor(None)),
        (25, A::ResetCanvasColor),
        (26, A::Unknown(26)),
        (-2, A::Unknown(-2)),
    ];
    for (code, expected) in cases {
        let text = match code {
            1 => "say.sh",
            _ => "0",
        };
        let got = parse_action(code, text);
        let matches = match (&got, &expected) {
            (A::Slider { slider: a, .. }, A::Slider { slider: b, .. }) => a == b,
            (A::Sv(_), A::Sv(_)) | (A::SetCanvasColor(_), A::SetCanvasColor(_)) => true,
            _ => got == expected,
        };
        assert!(matches, "code {code}: got {got:?}, want {expected:?}");
    }
}

#[test]
fn popup_keeps_the_full_text_for_the_caller() {
    // The pop-up shows the whole string, comment included (showAlarmPopupSignal(string, ...)).
    assert_eq!(parse_action(0, "Fan on#note"), AlarmAction::PopUp);
}

#[test]
fn call_program_takes_the_text_before_the_hash_unstripped() {
    assert_eq!(
        parse_action(1, "  prog.sh arg  #comment"),
        AlarmAction::CallProgram {
            command: "  prog.sh arg  ".into()
        }
    );
}

#[test]
fn event_buttons_parse_one_based_numbers_and_overwrite_values() {
    // Python: "1, 3>5 ,x,4#c" -> buttons 0, 2 (overwrite 5), an error, and 3.
    let got = parse_action(2, "1, 3>5 ,x,4#c");
    assert_eq!(
        got,
        AlarmAction::EventButtons(vec![
            Some(ButtonRef {
                button: 0,
                overwrite: None
            }),
            Some(ButtonRef {
                button: 2,
                overwrite: Some(5)
            }),
            None,
            Some(ButtonRef {
                button: 3,
                overwrite: None
            }),
        ])
    );
}

#[test]
fn event_button_zero_and_bad_overwrite_are_handled_like_python() {
    // "0" gives button -1, which the caller must reject as out of range.
    assert_eq!(
        parse_action(2, "0"),
        AlarmAction::EventButtons(vec![Some(ButtonRef {
            button: -1,
            overwrite: None
        })])
    );
    // "3>" has an empty overwrite, which Python's int('') rejects.
    assert_eq!(parse_action(2, "3>"), AlarmAction::EventButtons(vec![None]));
    // Empty text is one bad spec.
    assert_eq!(parse_action(2, ""), AlarmAction::EventButtons(vec![None]));
}

#[test]
fn slider_value_is_python_toint_of_the_text() {
    // util.toInt: int(round(float(x))), with round() ties to even and 0 for bad input.
    let value = |text: &str| match parse_action(4, text) {
        AlarmAction::Slider { value, .. } => value,
        other => panic!("not a slider: {other:?}"),
    };
    assert_eq!(value("  70  "), 70);
    assert_eq!(value("42.5"), 42, "round(42.5) is 42 in Python");
    assert_eq!(value("43.5"), 44);
    assert_eq!(value("-5"), -5);
    assert_eq!(value("abc"), 0);
    assert_eq!(value("inf"), 0);
    assert_eq!(value(""), 0);
    assert_eq!(value("250 # note"), 250, "argument stops at the hash");
}

#[test]
fn slider_codes_select_sliders_zero_to_three() {
    for (code, slider) in [(3, 0), (4, 1), (5, 2), (6, 3)] {
        assert_eq!(
            parse_action(code, "10"),
            AlarmAction::Slider { slider, value: 10 }
        );
    }
}

#[test]
fn sv_parses_a_float_or_reports_none() {
    assert_eq!(parse_action(21, " 12.5 #x"), AlarmAction::Sv(Some(12.5)));
    assert_eq!(parse_action(21, "1e2"), AlarmAction::Sv(Some(100.0)));
    assert_eq!(parse_action(21, "abc"), AlarmAction::Sv(None));
    assert_eq!(parse_action(21, ""), AlarmAction::Sv(None));
}

#[test]
fn canvas_color_matches_python_pattern() {
    let color = |text: &str| match parse_action(24, text) {
        AlarmAction::SetCanvasColor(c) => c,
        other => panic!("not a colour: {other:?}"),
    };
    assert_eq!(color("#ff00aa"), Some("#ff00aa".into()));
    assert_eq!(color("  #FF00AA comment"), Some("#FF00AA".into()));
    assert_eq!(color("#ff00a"), None, "too short");
    assert_eq!(color("#gg0000"), None, "not hex");
    assert_eq!(color("ff00aa"), None, "no hash");
    // Python's [0-9,a-f,A-F] also admits commas, so this matches too.
    assert_eq!(color("#,,,,,,"), Some("#,,,,,,".into()));
}

#[test]
fn event_marks_check_their_timeindex_guards() {
    let mut ti = [-1_i64, 0, 0, 0, 0, 0, 0, 0];
    assert!(EventMark::Charge.should_run(&ti, 5));
    ti[0] = 0;
    assert!(
        !EventMark::Charge.should_run(&ti, 5),
        "CHARGE recorded at index 0 blocks it"
    );
    assert!(EventMark::Dry.should_run(&ti, 5));
    ti[1] = 4;
    assert!(!EventMark::Dry.should_run(&ti, 5));
    assert!(!EventMark::Drop.should_run(&ti, 0), "DROP needs timex");
    assert!(EventMark::Drop.should_run(&ti, 1));
    assert!(EventMark::Cool.should_run(&ti, 0));
    ti[7] = 9;
    assert!(!EventMark::Cool.should_run(&ti, 0));
}
