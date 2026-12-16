//! RoastLog and RoastPATH: the text-level parsers, compared with the Python output.

mod common;

use artisan_importers::{roastlog, roastpath};
use common::{assert_matches_python, read_fixture};

#[test]
fn roastlog_data_url_comes_from_the_source_script() {
    let page = read_fixture("roastlog/roast_page.html");
    assert_eq!(
        roastlog::data_url(&page).as_deref(),
        Some("https://roastlog.com/roasts/profiles/?rid=4242")
    );
}

#[test]
fn roastlog_page_without_rid_has_no_data_url() {
    let page = "<html><body><script id=\"source\">var x = \"rid=abc\";</script></body></html>";
    assert_eq!(roastlog::data_url(page), None);
}

#[test]
fn roastlog_matches_python_celsius() {
    let page = read_fixture("roastlog/roast_page.html");
    let json = read_fixture("roastlog/data.json");
    let p = roastlog::parse(&page, Some(&json));
    assert_matches_python(&p, "roastlog/roast_page.expected.json", &["roastepoch", "roasttzoffset"]);
}

#[test]
fn roastlog_matches_python_fahrenheit_and_kg() {
    let page = read_fixture("roastlog/roast_page_f.html");
    let json = read_fixture("roastlog/data_f.json");
    let p = roastlog::parse(&page, Some(&json));
    assert_matches_python(&p, "roastlog/roast_page_f.expected.json", &["roastepoch", "roasttzoffset"]);
}

#[test]
fn roastlog_without_json_returns_header_only() {
    let page = read_fixture("roastlog/roast_page.html");
    let p = roastlog::parse(&page, None);
    assert_eq!(p["title"].as_str(), Some("Diablo FTO Bulk"));
    assert_eq!(p["roastertype"].as_str(), Some("Diedrich CR-70"));
    assert!(!p.contains_key("timex"));
    assert!(!p.contains_key("mode"));
}

#[test]
fn roastlog_bad_mass_stops_the_import_like_python() {
    // "140.00  lb" has two spaces, so split(' ') yields three fields and Python aborts
    let page = r#"<html><body>
        <h2 id="page-title-main">Kept?</h2>
        <table><tr><td class="text-rt">Starting mass:</td><td>140.00  lb</td></tr>
        <tr><td class="text-rt">Roaster:</td><td>Probat</td></tr></table></body></html>"#;
    let p = roastlog::parse(page, None);
    assert!(!p.contains_key("weight"));
    assert!(!p.contains_key("roastertype"));
    assert!(!p.contains_key("title"));
}

#[test]
fn roastpath_matches_python_with_roast_header() {
    let page = read_fixture("roastpath/roast_page.html");
    let p = roastpath::parse(&page);
    assert_matches_python(&p, "roastpath/roast_page.expected.json", &["roastepoch", "roasttzoffset"]);
}

#[test]
fn roastpath_coffee_name_becomes_title_when_header_is_generic() {
    let page = read_fixture("roastpath/roast_page_roast_title.html");
    let p = roastpath::parse(&page);
    assert_matches_python(&p, "roastpath/roast_page_roast_title.expected.json", &["roastepoch", "roasttzoffset"]);
    assert_eq!(p["title"].as_str(), Some("Yirgacheffe Guji"));
}

#[test]
fn roastpath_note_data_produces_no_special_events() {
    // noteData/fuelData/fanData/drumData are appended whole in Python, so the
    // per-note loop never matches and no events are written. The port keeps that.
    let page = read_fixture("roastpath/roast_page.html");
    let p = roastpath::parse(&page);
    assert!(!p.contains_key("specialevents"));
}

#[test]
fn roastpath_event_names_set_timeindex() {
    let page = read_fixture("roastpath/roast_page.html");
    let p = roastpath::parse(&page);
    // Charge at 0 s, Green > Yellow at 30 s, First Crack at 120 s, Drop at 180 s
    assert_eq!(p["timeindex"].as_i64_vec().unwrap(), vec![0, 1, 4, 0, 0, 0, 6, 0]);
}

#[test]
fn roastpath_malformed_json_keeps_the_header() {
    let page = r#"<html><body>
        <div class="roast-top"><div class="h"><h5>Kenya - 2020-02-02 10:30</h5></div></div>
        <script>var btData = JSON.parse('[{broken');</script></body></html>"#;
    let p = roastpath::parse(page);
    assert_eq!(p["roastisodate"].as_str(), Some("2020-02-02"));
    assert_eq!(p["title"].as_str(), Some("Kenya"));
    assert!(!p.contains_key("timex"));
}

#[test]
fn roastpath_missing_header_gives_empty_profile() {
    let p = roastpath::parse("<html><body>nothing here</body></html>");
    assert!(p.is_empty());
}
