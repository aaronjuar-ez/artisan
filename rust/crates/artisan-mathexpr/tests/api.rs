use artisan_mathexpr::{Context, Expr, ParseError, Samples};

fn ctx() -> Context {
    let timex: Vec<f64> = (0..10).map(|i| i as f64 * 2.0).collect();
    let temp1: Vec<Option<f64>> = (0..10).map(|i| Some(100.0 + i as f64)).collect();
    let temp2: Vec<Option<f64>> = (0..10).map(|i| Some(50.0 + i as f64)).collect();
    Context {
        t: 6.0,
        timex: timex.clone(),
        sample: Samples { timex, temp1, temp2, ..Samples::default() },
        timeindex: [2, 4, 6, 0, 0, 0, 0, 0],
        ylimit: 150.0,
        ylimit_min: 50.0,
        zlimit: 50.0,
        ..Context::default()
    }
}

fn eval(src: &str) -> f64 {
    Expr::parse(src).expect("parses").eval(&ctx())
}

#[test]
fn parse_errors() {
    assert!(matches!(Expr::parse(""), Err(ParseError::Empty)));
    assert!(matches!(Expr::parse("Y1 +"), Err(ParseError::Syntax(_))));
    assert!(matches!(Expr::parse("1 2"), Err(ParseError::Syntax(_))));
    assert!(matches!(Expr::parse("B3"), Err(ParseError::Unsupported(_))));
    assert!(matches!(Expr::parse("1j"), Err(ParseError::Unsupported(_))));
    assert!(matches!(Expr::parse("a & b"), Err(ParseError::Unsupported(_))));
}

#[test]
fn python_arithmetic() {
    assert_eq!(eval("2**10"), 1024.0);
    assert_eq!(eval("-7//2"), -4.0);
    assert_eq!(eval("-7%3"), 2.0);
    assert_eq!(eval("7.5//2"), 3.0);
    assert_eq!(eval("-(2**2)"), -4.0);
    assert_eq!(eval("2**-1"), 0.5);
    assert!((eval("abs((-8)**(1/3))") - 2.0).abs() < 1e-12);
    assert_eq!(eval("(-8)**(1/3)"), -1.0);
    assert_eq!(eval("1 < 2 < 3"), 1.0);
    assert_eq!(eval("1 < 3 < 2"), 0.0);
    assert_eq!(eval("0 or 5"), 5.0);
    assert_eq!(eval("3 and 0"), 0.0);
    assert_eq!(eval("1 if 0 else 2"), 2.0);
    assert_eq!(eval("min(3,1,2)"), 1.0);
    assert_eq!(eval("bit(2,7)"), 1.0);
    assert_eq!(eval("bit(3,7)"), 0.0);
}

#[test]
fn errors_are_minus_one() {
    assert_eq!(eval("1/0"), -1.0);
    assert_eq!(eval("sqrt(-1)"), -1.0);
    assert_eq!(eval("round(2.5)"), -1.0, "round is not in Artisan's namespace");
    assert_eq!(eval("unknown_name + 1"), -1.0);
    assert_eq!(eval("x"), -1.0, "x is -1 without a realtime value");
    assert_eq!(eval("exp(1000)"), -1.0);
    assert_eq!(eval("Y1[+50]"), 109.0, "forward shifts clip to the last sample");
    assert_eq!(eval("Y1[-50]"), -1.0, "backward shifts before the first sample are errors");
    assert_eq!(eval("Y1 * (Y1{100})"), -1.0);
}

#[test]
fn parse_once_evaluate_many() {
    let expr = Expr::parse("Y1[-2] + Y2[-1]").expect("parses");
    let c = ctx();
    assert_eq!(expr.eval(&c), 101.0 + 52.0);
    let mut c2 = ctx();
    c2.t = 0.0;
    assert_eq!(expr.eval(&c2), -1.0, "t=0 gives index -1 and the value is an error");
    assert_eq!(expr.source(), "Y1[-2] + Y2[-1]");
}

#[test]
fn absolute_index_uses_event_positions() {
    assert_eq!(eval("Y1{CHARGE}"), 102.0);
    assert_eq!(eval("Y2{DRY}"), 54.0);
    assert_eq!(eval("CHARGE + DRY"), 6.0);
}
